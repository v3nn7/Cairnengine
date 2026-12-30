//! Standalone CPU bake of the forest's periodic void-and-cluster threshold tile.
//! No image inputs or external crates. Write a new file, never replace one.
use std::{fs::File, io::Write};

const SIDE: usize = 128;
const COUNT: usize = SIDE * SIDE;
const START: usize = COUNT / 10;

// Separable Gaussian, sigma 1.5, rounded to integer weights at each offset.
// Keep the convolution exact across removal and reinsertion of the same point.
const K: [i32; 7] = [10000, 8007, 4111, 1353, 286, 39, 3];

#[derive(Clone)]
struct Pattern {
    on: Vec<bool>,
    density: Vec<i64>,
}

impl Pattern {
    fn flip(&mut self, i: usize) {
        let sign = if self.on[i] { -1_i64 } else { 1 };
        self.on[i] = !self.on[i];
        for dy in 0..13usize {
            let y = (i / SIDE + SIDE + dy - 6) % SIDE;
            for dx in 0..13usize {
                let x = (i % SIDE + SIDE + dx - 6) % SIDE;
                self.density[y * SIDE + x] +=
                    sign * i64::from(K[dx.abs_diff(6)] * K[dy.abs_diff(6)]);
            }
        }
    }

    fn pick(&self, cluster: bool) -> usize {
        let mut best = None;
        let mut top = i64::MIN;
        for (i, (&on, &d)) in self.on.iter().zip(&self.density).enumerate() {
            if on == cluster {
                let score = if cluster { d } else { -d };
                if score > top {
                    top = score;
                    best = Some(i);
                }
            }
        }
        best.unwrap()
    }
}

fn main() -> std::io::Result<()> {
    let path = std::env::args_os().nth(1).expect("Supply the output path");
    let mut field = Pattern {
        on: vec![false; COUNT],
        density: vec![0; COUNT],
    };
    let mut rng = 31415_u32;
    let mut pool: Vec<usize> = (0..COUNT).collect();
    for _ in 0..START {
        rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
        let id = (u64::from(rng) * pool.len() as u64) >> 32;
        field.flip(pool.swap_remove(id as usize));
    }
    // Relax the initial set until the densest point fills its own void.
    // The strict ordering of ties in pick also makes the output repeatable.
    for _ in 0..COUNT {
        let old = field.pick(true);
        field.flip(old);
        let new = field.pick(false);
        field.flip(new);
        if old == new {
            break;
        }
    }
    let mut ranks = vec![u16::MAX; COUNT];
    let mut low = field.clone();
    for rank in (0..START).rev() {
        let i = low.pick(true);
        low.flip(i);
        ranks[i] = rank as u16;
    }
    // Above half coverage, filling the largest void is equivalent to
    // removing the densest remaining hole on the periodic domain.
    for rank in START..COUNT {
        let i = field.pick(false);
        field.flip(i);
        ranks[i] = rank as u16;
    }
    assert!(ranks.iter().all(|&x| usize::from(x) < COUNT));
    let bytes: Vec<_> = ranks.into_iter().flat_map(u16::to_le_bytes).collect();
    File::create_new(path)?.write_all(&bytes)
}
