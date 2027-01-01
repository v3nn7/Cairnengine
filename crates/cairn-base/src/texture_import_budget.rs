//! Deterministic import-time texture sizing shared by GLB preflight and renderer.
//! No decoded pixels, filesystem operations, or GPU state.
use anyhow::{Result, ensure};

pub const MAX_EDGE: u32 = 8192;
pub const MAX_IMAGES: usize = 16_384;
pub const MODEL_BUDGET: u64 = 512 << 20;
pub const DECODE_BUDGET: u64 = 256 << 20;

#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub width: u32,
    pub height: u32,
    /// Number of GPU color-space representations (one or two).
    pub variants: u8,
}

#[derive(Debug)]
pub struct Plan {
    /// Number of halving operations per original source (preserves aspect ratio
    /// up to +/- one texel, and permits existing mip filtering to be reused).
    pub shifts: Vec<u8>,
    pub rgba8_with_mips: u64,
}

pub fn dimensions(mut w: u32, mut h: u32, shifts: u8) -> (u32, u32) {
    for _ in 0..shifts {
        w = (w / 2).max(1);
        h = (h / 2).max(1);
    }
    (w, h)
}

fn mip_bytes(mut w: u32, mut h: u32) -> u64 {
    let mut total = 0;
    loop {
        total += u64::from(w) * u64::from(h) * 4;
        if w == 1 && h == 1 {
            return total;
        }
        (w, h) = dimensions(w, h, 1);
    }
}

fn sizing(s: Source, edge: u32) -> (u8, u64) {
    let (mut w, mut h) = (s.width, s.height);
    let mut shift = 0;
    while w.max(h) > edge {
        (w, h) = dimensions(w, h, 1);
        shift += 1;
    }
    (shift, mip_bytes(w, h) * u64::from(s.variants))
}

/// Largest common edge ceiling fitting the full worst-case RGBA8 mip chain. The memory left
/// by that ceiling then returns single levels, starting with the largest sources.
/// Small images are untouched. Only equal sources depend on their order.
/// Work and arithmetic are bounded by MAX_IMAGES and MAX_EDGE.
pub fn plan(sources: &[Source]) -> Result<Plan> {
    ensure!(sources.len() <= MAX_IMAGES, "too many referenced images");
    for s in sources {
        ensure!(
            (1..=MAX_EDGE).contains(&s.width)
                && (1..=MAX_EDGE).contains(&s.height)
                && (1..=2).contains(&s.variants),
            "invalid image dimensions or color-space variants"
        );
    }
    let bytes = |edge| sources.iter().map(|&s| sizing(s, edge).1).sum::<u64>();
    ensure!(bytes(1) <= MODEL_BUDGET, "too many minimum-size images");
    let (mut low, mut high) = (1, MAX_EDGE);
    while low < high {
        let middle = low + (high - low).div_ceil(2);
        if bytes(middle) <= MODEL_BUDGET {
            low = middle;
        } else {
            high = middle - 1;
        }
    }
    let mut shifts: Vec<u8> = sources.iter().map(|&s| sizing(s, low).0).collect();
    let mut total = bytes(low);
    // One shared ceiling moves in powers of two and can leave most of the budget unused.
    let mut order: Vec<usize> = (0..sources.len()).filter(|&i| shifts[i] > 0).collect();
    order.sort_by_key(|&i| {
        let s = sources[i];
        let pixels = u64::from(s.width) * u64::from(s.height);
        (std::cmp::Reverse(pixels), s.variants, s.width, i)
    });
    loop {
        let before = total;
        for &i in &order {
            if shifts[i] == 0 {
                continue;
            }
            let s = sources[i];
            let size = |shift| {
                let (w, h) = dimensions(s.width, s.height, shift);
                mip_bytes(w, h) * u64::from(s.variants)
            };
            let grown = total - size(shifts[i]) + size(shifts[i] - 1);
            if grown <= MODEL_BUDGET {
                shifts[i] -= 1;
                total = grown;
            }
        }
        if total == before {
            break;
        }
    }
    Ok(Plan {
        shifts,
        rgba8_with_mips: total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn s(width: u32, height: u32, variants: u8) -> Source {
        Source {
            width,
            height,
            variants,
        }
    }

    #[test]
    fn keeps_small_sources_bit_exact() {
        let p = plan(&[s(128, 65, 1), s(4, 4, 2)]).unwrap();
        assert_eq!(p.shifts, vec![0, 0]);
        assert_eq!(p.rgba8_with_mips, mip_bytes(128, 65) + 2 * mip_bytes(4, 4));
    }

    #[test]
    fn large_neutral_material_set_fits_and_is_order_independent() {
        let sources = [s(8192, 8192, 1), s(4096, 4096, 2), s(257, 129, 1)];
        let p = plan(&sources).unwrap();
        assert!(p.shifts[0] > 0);
        assert_eq!(p.shifts[2], 0);
        assert!(p.rgba8_with_mips <= MODEL_BUDGET);
        let reversed = [sources[2], sources[1], sources[0]];
        let q = plan(&reversed).unwrap();
        assert_eq!(q.rgba8_with_mips, p.rgba8_with_mips);
        assert!(p.shifts.into_iter().eq(q.shifts.into_iter().rev()));
    }

    #[test]
    fn leftover_memory_returns_detail_to_the_largest_sources() {
        // A common ceiling of 512 is slightly too much, 256 leaves most of it unused.
        let mut sources = vec![s(1024, 1024, 1); 100];
        sources.extend(vec![s(512, 512, 1); 300]);
        let p = plan(&sources).unwrap();
        assert!(p.rgba8_with_mips <= MODEL_BUDGET);
        assert!(p.rgba8_with_mips > MODEL_BUDGET * 9 / 10);
        assert!(p.shifts[..100].iter().all(|&shift| shift <= 1));
        let exact: u64 = sources
            .iter()
            .zip(&p.shifts)
            .map(|(s, &shift)| {
                let (w, h) = dimensions(s.width, s.height, shift);
                mip_bytes(w, h)
            })
            .sum();
        assert_eq!(exact, p.rgba8_with_mips);
    }

    #[test]
    fn invalid_headers_cannot_relax_decode_limits() {
        assert!(plan(&[s(8193, 1, 1)]).is_err());
        assert!(plan(&[s(u32::MAX, u32::MAX, 1)]).is_err());
        assert!(plan(&[s(0, 1, 2)]).is_err());
        assert!(plan(&[s(1, 1, 0)]).is_err());
        assert!(plan(&vec![s(1, 1, 1); MAX_IMAGES + 1]).is_err());
        assert!(plan(&[]).unwrap().shifts.is_empty());
    }
}
