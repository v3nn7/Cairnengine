use super::*;
use crate::texture_compress::{TextureFormatClass, mips_byte_budget};
use crate::texture_cooker::TextureCooker;

const A: TextureId = TextureId(1);
const B: TextureId = TextureId(2);
const C: TextureId = TextureId(3);

fn limits(resident_bytes: u64) -> Limits {
    Limits {
        resident_bytes,
        overlap_bytes: 256,
        upload_bytes_per_frame: 512,
        transfers_per_frame: 64,
        max_in_flight: 8,
    }
}

fn rgba(width: u32, height: u32) -> TextureDesc {
    TextureDesc {
        width,
        height,
        levels: TextureCooker::calculate_mip_count(width, height),
        format: TextureFormatClass::Rgba8,
    }
}

fn complete(manager: &mut TextureBudget) -> Transfer {
    let work = manager.next_transfer().expect("expected work");
    manager.finish(work, true).unwrap();
    work
}

#[test]
fn odd_cooked_chain_promotes_only_one_new_level_and_relocates_the_tail() {
    let cooked = TextureCooker::generate_mipmaps(5, 3, &[7; 60], None).unwrap();
    let mut m = TextureBudget::new(limits(72));
    m.register(A, rgba(5, 3)).unwrap();
    m.request(A, 0, 1).unwrap();
    for level in (0..cooked.mip_count()).rev() {
        let job = m.next_transfer().unwrap();
        let bytes = cooked.levels[level as usize].byte_size() as u64;
        assert_eq!(job.load_mip(), Some(level));
        assert_eq!(job.upload_bytes(), bytes);
        assert_eq!(job.overlap_bytes(), m.stats().resident_bytes);
        assert_eq!(
            job.copies().collect::<Vec<_>>(),
            (level + 1..3)
                .map(|i| (i, i - level - 1, i - level))
                .collect::<Vec<_>>()
        );
        assert_eq!(m.stats().reserved_bytes, bytes);
        assert_eq!(m.residency(A).unwrap().first_mip, job.old_first());
        assert!(m.next_transfer().is_none());
        m.finish(job, true).unwrap();
        let resident = m.residency(A).unwrap();
        assert_eq!(resident.resolve(0), Some(level));
        assert_eq!(resident.resolve(2), Some(2));
        assert_eq!(resident.resolve(3), None);
    }
    assert_eq!(m.stats().resident_bytes, cooked.total_bytes() as u64);
    assert_eq!(m.stats().overlap_bytes, 0);
    assert_eq!(m.stats().queued, 0);

    m.begin_frame(limits(12));
    let cut = complete(&mut m);
    assert_eq!(cut.load_mip(), None);
    assert_eq!(cut.new_first(), Some(1));
    assert_eq!(cut.copies().collect::<Vec<_>>(), [(1, 1, 0), (2, 2, 1)]);
    assert_eq!(m.stats().resident_bytes, 12);
    assert!(m.next_transfer().is_none());
}

#[test]
fn block_compressed_tail_uses_tight_block_sizes_not_staging_pitch() {
    let mut m = TextureBudget::new(limits(72));
    m.register(
        A,
        TextureDesc {
            format: TextureFormatClass::Bc1,
            ..rgba(5, 9)
        },
    )
    .unwrap();
    m.request(A, 0, 3).unwrap();
    for bytes in [8, 8, 8, 48] {
        assert_eq!(complete(&mut m).upload_bytes(), bytes);
    }
    assert_eq!(m.stats().resident_bytes, 72);
}

#[test]
fn requests_merge_across_views_then_relax_and_release() {
    let mut m = TextureBudget::new(limits(84));
    m.register(A, rgba(4, 4)).unwrap();
    m.register(B, rgba(1, 1)).unwrap();
    m.request(A, 0, 1).unwrap();
    m.request(B, 0, 5).unwrap();
    m.request(A, 2, 10).unwrap();
    assert_eq!(m.stats().queued, 2);
    assert_eq!(complete(&mut m).id(), A);
    assert_eq!(m.residency(A).unwrap().wanted_mip, Some(0));
    m.begin_frame(limits(84));
    m.request(A, 2, 1).unwrap();
    assert_eq!(complete(&mut m).id(), B);
    assert!(m.next_transfer().is_none());
    m.release(A).unwrap();
    assert_eq!(m.residency(A).unwrap().wanted_mip, None);
    assert_eq!(m.residency(A).unwrap().bytes, 4);
}

#[test]
fn caps_cover_inflight_dispatch_and_overlap_even_across_frames() {
    let mut l = Limits {
        max_in_flight: 1,
        transfers_per_frame: 2,
        upload_bytes_per_frame: 20,
        overlap_bytes: 4,
        ..limits(40)
    };
    let mut m = TextureBudget::new(l);
    for id in [B, A] {
        m.register(id, rgba(2, 2)).unwrap();
        m.request(id, 0, 1).unwrap();
    }
    let a = m.next_transfer().unwrap();
    assert_eq!(a.id(), A);
    assert!(m.next_transfer().is_none());
    m.finish(a, true).unwrap();
    assert_eq!(complete(&mut m).id(), B);
    assert_eq!(m.stats().frame_transfers, 2);
    assert!(m.next_transfer().is_none());

    l.max_in_flight = 2;
    m.begin_frame(l);
    let first = m.next_transfer().unwrap();
    assert_eq!(first.upload_bytes(), 16);
    assert!(m.next_transfer().is_none());
    m.begin_frame(l);
    assert_eq!(m.stats().reserved_bytes, 16);
    assert_eq!(m.stats().overlap_bytes, 4);
    assert!(m.next_transfer().is_none());
    m.finish(first, true).unwrap();
    let second = complete(&mut m);
    assert_ne!(first.id(), second.id());
    assert_eq!(m.stats().resident_bytes, 40);
}

#[test]
fn priority_eviction_waits_for_ack_and_never_double_spends_credit() {
    let mut m = TextureBudget::new(limits(20));
    m.register(A, rgba(2, 2)).unwrap();
    m.request(A, 0, 1).unwrap();
    assert!(complete(&mut m).load_mip().is_some());
    assert!(complete(&mut m).load_mip().is_some());
    m.register(B, rgba(1, 1)).unwrap();
    m.request(B, 0, 9).unwrap();
    let trim = m.next_transfer().unwrap();
    assert_eq!(trim.id(), A);
    assert_eq!(trim.released_bytes(), 16);
    assert_eq!(trim.new_first(), Some(1));
    assert_eq!(m.stats().retiring_bytes, 16);
    assert_eq!(m.stats().resident_bytes, 20);
    assert_eq!(m.pin(A, Some(0)), Err(BudgetError::InFlight));
    assert!(m.next_transfer().is_none());
    m.finish(trim, false).unwrap();
    assert_eq!(m.residency(A).unwrap().first_mip, Some(0));
    assert_eq!(m.stats().retiring_bytes, 0);
    let retry = complete(&mut m);
    assert_ne!(retry, trim);
    assert_eq!(m.stats().resident_bytes, 4);
    assert_eq!(complete(&mut m).id(), B);
    assert!(m.next_transfer().is_none());
    assert_eq!(m.residency(A).unwrap().resolve(0), Some(1));
}

#[test]
fn lru_and_equal_priority_do_not_ping_pong() {
    let mut m = TextureBudget::new(limits(8));
    for id in [A, B, C] {
        m.register(id, rgba(1, 1)).unwrap();
    }
    m.request(B, 0, 5).unwrap();
    assert!(complete(&mut m).load_mip().is_some());
    m.begin_frame(limits(8));
    m.request(A, 0, 5).unwrap();
    assert!(complete(&mut m).load_mip().is_some());
    m.request(C, 0, 5).unwrap();
    let trim = complete(&mut m);
    assert_eq!(trim.id(), B);
    assert_eq!(trim.new_first(), None);
    assert_eq!(complete(&mut m).id(), C);
    assert!(m.next_transfer().is_none());
    m.begin_frame(limits(8));
    m.request(B, 0, 5).unwrap();
    m.request(C, 0, 5).unwrap();
    m.request(A, 0, 5).unwrap();
    assert!(m.next_transfer().is_none());
}

#[test]
fn pinned_tail_survives_shrink_and_reports_unavoidable_overage() {
    let mut m = TextureBudget::new(limits(84));
    m.register(A, rgba(4, 4)).unwrap();
    m.pin(A, Some(2)).unwrap();
    assert_eq!(complete(&mut m).load_mip(), Some(2));
    m.request(A, 0, 7).unwrap();
    assert!(complete(&mut m).load_mip().is_some());
    assert!(complete(&mut m).load_mip().is_some());
    m.release(A).unwrap();
    m.begin_frame(limits(0));
    let cut = complete(&mut m);
    assert_eq!(cut.released_bytes(), 80);
    assert_eq!(cut.new_first(), Some(2));
    assert!(m.next_transfer().is_none());
    assert_eq!(m.stats().over_budget_bytes, 4);
    m.pin(A, None).unwrap();
    assert_eq!(complete(&mut m).new_first(), None);
    assert_eq!(m.stats().over_budget_bytes, 0);
}

#[test]
fn too_large_or_throttled_request_cannot_flush_cache_or_block_smaller_load() {
    let mut m = TextureBudget::new(limits(8));
    m.register(A, rgba(1, 1)).unwrap();
    m.register(
        B,
        TextureDesc {
            levels: 1,
            ..rgba(2, 2)
        },
    )
    .unwrap();
    m.register(C, rgba(1, 1)).unwrap();
    m.request(A, 0, 2).unwrap();
    assert!(complete(&mut m).load_mip().is_some());
    m.request(B, 0, 10).unwrap();
    m.request(C, 0, 1).unwrap();
    assert_eq!(complete(&mut m).id(), C);
    assert!(m.next_transfer().is_none());
    assert_eq!(m.residency(A).unwrap().bytes, 4);
    m.begin_frame(Limits {
        upload_bytes_per_frame: 8,
        ..limits(24)
    });
    assert!(m.next_transfer().is_none());
    m.begin_frame(limits(24));
    assert_eq!(complete(&mut m).id(), B);
}

#[test]
fn failed_cancelled_and_stale_tickets_do_not_damage_the_new_asset() {
    let mut m = TextureBudget::new(limits(4));
    m.register(A, rgba(1, 1)).unwrap();
    m.request(A, 0, 1).unwrap();
    let stale = m.next_transfer().unwrap();
    assert_eq!(m.unregister(A), Err(BudgetError::InFlight));
    m.release(A).unwrap();
    m.finish(stale, false).unwrap();
    assert!(m.next_transfer().is_none());
    assert_eq!(m.stats().reserved_bytes, 0);
    m.unregister(A).unwrap();
    m.register(A, rgba(1, 1)).unwrap();
    m.request(A, 0, 1).unwrap();
    let valid = m.next_transfer().unwrap();
    assert!(!m.is_pending(stale));
    assert_eq!(m.finish(stale, true), Err(BudgetError::StaleTransfer));
    assert!(m.is_pending(valid));
    m.finish(valid, true).unwrap();
    assert_eq!(m.finish(valid, true), Err(BudgetError::StaleTransfer));
    m.unregister(A).unwrap();
    assert_eq!(m.stats().resident_bytes, 0);
}

#[test]
fn invalid_descriptors_and_unknown_requests_do_not_change_state() {
    let mut m = TextureBudget::new(limits(32));
    assert_eq!(m.request(A, 0, 1), Err(BudgetError::UnknownId));
    assert_eq!(
        m.register(A, rgba(0, 5)),
        Err(BudgetError::InvalidDescriptor)
    );
    assert_eq!(
        m.register(
            A,
            TextureDesc {
                levels: 4,
                ..rgba(2, 2)
            }
        ),
        Err(BudgetError::InvalidDescriptor)
    );
    assert_eq!(
        m.register(A, rgba(u32::MAX, u32::MAX)),
        Err(BudgetError::SizeOverflow)
    );
    m.register(A, rgba(2, 2)).unwrap();
    assert_eq!(m.register(A, rgba(1, 1)), Err(BudgetError::DuplicateId));
    assert_eq!(m.request(A, 2, 8), Err(BudgetError::InvalidMip));
    assert_eq!(m.pin(A, Some(2)), Err(BudgetError::InvalidMip));
    assert_eq!(m.stats(), Stats::default());
}

#[test]
fn feedback_layout_rejects_empty_malformed_or_stale_slots() {
    let d = rgba(7, 3);
    let mut data = FeedbackSlot::encode(Some(d));
    assert_eq!(data.len(), 20);
    assert_eq!(&data[12..16], &u32::MAX.to_le_bytes());
    assert_eq!(FeedbackSlot::decode(&data, d), None);
    data[12..16].copy_from_slice(&1u32.to_le_bytes());
    data[16..20].copy_from_slice(&31u32.to_le_bytes());
    assert_eq!(
        FeedbackSlot::decode(&data, d),
        Some(FeedbackSlot {
            finest_mip: 1,
            samples: 31
        })
    );
    assert_eq!(FeedbackSlot::decode(&data[..19], d), None);
    assert_eq!(FeedbackSlot::decode(&data, rgba(8, 3)), None);
    assert_eq!(FeedbackSlot::decode(&FeedbackSlot::encode(None), d), None);
    data[12..16].copy_from_slice(&d.levels.to_le_bytes());
    assert_eq!(FeedbackSlot::decode(&data, d), None);
}

#[test]
fn mixed_lifecycle_conserves_bytes_and_queue_membership() {
    let mut seed = 0x91ab_2045u32;
    let mut rand = || {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        seed >> 8
    };
    let desc = rgba(4, 4);
    let layout = mips_byte_budget(4, 4, desc.format, None, 1);
    let ids: Vec<_> = (0..10).map(TextureId).collect();
    let mut l = limits(120);
    let mut m = TextureBudget::new(l);
    for &id in &ids {
        m.register(id, desc).unwrap();
    }
    let mut pending = Vec::new();
    for step in 0..3000 {
        let id = ids[rand() as usize % ids.len()];
        if step % 11 == 0 {
            l.resident_bytes = (rand() % 220) as u64;
            m.begin_frame(l);
        }
        match rand() % 8 {
            0 => m.release(id).unwrap(),
            1 => {
                let _ = m.pin(id, (rand() % 3 == 0).then_some(2));
            }
            2 | 3 if !pending.is_empty() => {
                let job = pending.swap_remove(rand() as usize % pending.len());
                m.finish(job, rand() % 6 != 0).unwrap();
            }
            4 | 5 => {
                if let Some(job) = m.next_transfer() {
                    assert!(job.upload_bytes() == 0 || m.stats().over_budget_bytes == 0);
                    pending.push(job);
                }
            }
            _ => m.request(id, rand() % 3, rand() % 10).unwrap(),
        }
        let s = m.stats();
        let mut queued = 0;
        let mut total = 0;
        for &id in &ids {
            let r = m.residency(id).unwrap();
            let first = r.first_mip.unwrap_or(r.levels);
            let expected: u64 = layout.levels[first as usize..]
                .iter()
                .map(|v| v.tight_bytes as u64)
                .sum();
            assert_eq!(r.bytes, expected);
            total += expected;
            assert_eq!(r.in_flight, pending.iter().any(|job| job.id() == id));
            if !r.in_flight && first > r.wanted_mip.unwrap_or(r.levels) {
                queued += 1;
            }
        }
        assert_eq!(s.resident_bytes, total);
        assert_eq!(s.queued, queued);
        assert_eq!(s.in_flight, pending.len());
        assert_eq!(
            s.reserved_bytes,
            pending.iter().map(|j| j.upload_bytes()).sum::<u64>()
        );
        assert_eq!(
            s.retiring_bytes,
            pending.iter().map(|j| j.released_bytes()).sum::<u64>()
        );
        assert_eq!(
            s.overlap_bytes,
            pending.iter().map(|j| j.overlap_bytes()).sum::<u64>()
        );
        assert!(s.overlap_bytes <= l.overlap_bytes);
        assert!(s.frame_upload_bytes <= l.upload_bytes_per_frame);
        assert!(s.frame_transfers <= l.transfers_per_frame);
    }
}

#[test]
fn preflight_respects_pins_and_reclaims_several_tails_only_once() {
    let mut m = TextureBudget::new(limits(24));
    m.register(A, rgba(2, 2)).unwrap();
    m.register(B, rgba(1, 1)).unwrap();
    m.register(
        C,
        TextureDesc {
            levels: 1,
            ..rgba(3, 2)
        },
    )
    .unwrap();
    m.request(A, 0, 1).unwrap();
    assert_eq!(complete(&mut m).id(), A);
    assert_eq!(complete(&mut m).id(), A);
    m.request(B, 0, 2).unwrap();
    assert_eq!(complete(&mut m).id(), B);
    m.pin(A, Some(1)).unwrap();
    m.request(C, 0, u32::MAX).unwrap();
    // The missing four pinned bytes make the entire replacement impossible.
    assert!(m.next_transfer().is_none());
    assert_eq!(m.stats().resident_bytes, 24);
    m.pin(A, None).unwrap();
    let a = m.next_transfer().unwrap();
    let b = m.next_transfer().unwrap();
    assert_eq!((a.id(), b.id()), (A, B));
    assert_eq!(m.stats().retiring_bytes, 24);
    assert!(m.next_transfer().is_none());
    m.finish(b, true).unwrap();
    assert!(m.next_transfer().is_none());
    m.finish(a, true).unwrap();
    assert_eq!(complete(&mut m).id(), C);
    assert_eq!(m.stats().resident_bytes, 24);
}

#[test]
fn zero_overlap_still_allows_cold_load_and_full_drop() {
    let l = Limits {
        overlap_bytes: 0,
        ..limits(20)
    };
    let mut m = TextureBudget::new(l);
    m.register(A, rgba(2, 2)).unwrap();
    m.request(A, 0, 1).unwrap();
    assert_eq!(complete(&mut m).new_first(), Some(1));
    assert!(m.next_transfer().is_none());
    m.begin_frame(Limits {
        resident_bytes: 0,
        ..l
    });
    assert_eq!(complete(&mut m).new_first(), None);
    assert_eq!(m.stats().over_budget_bytes, 0);
}

#[test]
fn surplus_high_priority_detail_is_cheaper_than_needed_low_priority_tail() {
    let mut m = TextureBudget::new(limits(88));
    m.register(A, rgba(4, 4)).unwrap();
    m.register(B, rgba(1, 1)).unwrap();
    m.request(A, 0, 100).unwrap();
    for mip in [2, 1, 0] {
        assert_eq!(complete(&mut m).load_mip(), Some(mip));
    }
    m.request(B, 0, 1).unwrap();
    assert_eq!(complete(&mut m).id(), B);
    m.begin_frame(limits(84));
    m.request(A, 2, 100).unwrap();
    m.request(B, 0, 1).unwrap();
    let cut = complete(&mut m);
    assert_eq!(cut.id(), A);
    assert_eq!(cut.new_first(), Some(1));
    assert_eq!(m.residency(B).unwrap().first_mip, Some(0));
    assert!(m.next_transfer().is_none());
}
