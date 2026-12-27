//! Deterministic row-parallel loops for pixel and texel work.
//!
//! Every row is computed from shared inputs only, so the worker count and
//! the scheduling order cannot change a sample.

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    thread,
};

/// The most threads one loop uses. More bring little for one frame and cost
/// memory bandwidth. This is not a cap for the process: maps are read
/// concurrently and each may resize its rows on this many threads, so nested
/// loops can briefly run more threads than there are cores.
const MAX_WORKERS: usize = 16;
/// Smaller buffers finish sooner than extra threads can start.
const MIN_PARALLEL_LEN: usize = 128 * 1024;

pub(crate) fn workers() -> usize {
    static WORKERS: OnceLock<usize> = OnceLock::new();
    *WORKERS.get_or_init(|| {
        thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(MAX_WORKERS)
    })
}

/// Run `work` on this thread and up to `extra` helpers. A helper that cannot
/// start is not an error: the threads that did start share all the work.
fn share(extra: usize, work: impl Fn() + Sync) {
    thread::scope(|scope| {
        for _ in 0..extra {
            if thread::Builder::new().spawn_scoped(scope, &work).is_err() {
                break;
            }
        }
        work();
    });
}

/// Visit each `stride`-long row once, with one `init` state per worker.
pub(crate) fn rows_with<T: Send, S>(
    data: &mut [T],
    stride: usize,
    init: impl Fn() -> S + Sync,
    paint: impl Fn(&mut S, usize, &mut [T]) + Sync,
) {
    each_band(data, stride, 1, init, paint);
}

fn each_band<T: Send, S>(
    data: &mut [T],
    stride: usize,
    weight: usize,
    init: impl Fn() -> S + Sync,
    paint: impl Fn(&mut S, usize, &mut [T]) + Sync,
) {
    if data.is_empty() || stride == 0 {
        return;
    }
    let count = data.len().div_ceil(stride);
    let workers = if data.len().saturating_mul(weight) < MIN_PARALLEL_LEN {
        1
    } else {
        workers().min(count)
    };
    // Several bands per worker balance rows of very different cost.
    let band = if workers == 1 {
        count
    } else {
        count.div_ceil(workers * 8)
    };
    let queue = Mutex::new(data.chunks_mut(band * stride).enumerate());
    share(workers - 1, || {
        xplanet_native_math::accelerated(
            #[inline(always)]
            || {
                let mut state = init();
                loop {
                    let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                    let Some((index, rows)) = next else { break };
                    for (offset, row) in rows.chunks_mut(stride).enumerate() {
                        paint(&mut state, index * band + offset, row);
                    }
                }
            },
        )
    });
}

/// Visit prepared row groups, each covering `weight` samples, once.
pub(crate) fn row_groups<T: Send>(
    groups: &mut [T],
    weight: usize,
    paint: impl Fn(usize, &mut T) + Sync,
) {
    each_band(
        groups,
        1,
        weight,
        || (),
        #[inline(always)]
        |(), y, group| paint(y, &mut group[0]),
    );
}

/// Visit each row once without per-worker state.
pub(crate) fn rows<T: Send>(data: &mut [T], stride: usize, paint: impl Fn(usize, &mut [T]) + Sync) {
    rows_with(
        data,
        stride,
        || (),
        #[inline(always)]
        |(), y, row| paint(y, row),
    );
}

/// As [`rows`], but stop early and report failure if any row returns `None`.
pub(crate) fn try_rows<T: Send>(
    data: &mut [T],
    stride: usize,
    paint: impl Fn(usize, &mut [T]) -> Option<()> + Sync,
) -> Option<()> {
    let failed = AtomicBool::new(false);
    rows(
        data,
        stride,
        #[inline(always)]
        |y, row| {
            if !failed.load(Ordering::Relaxed) && paint(y, row).is_none() {
                failed.store(true, Ordering::Relaxed);
            }
        },
    );
    (!failed.into_inner()).then_some(())
}

/// Compute independent items concurrently and return them in input order.
pub(crate) fn map<T: Sync, R: Send>(items: &[T], run: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let mut slots: Vec<Option<R>> = items.iter().map(|_| None).collect();
    let queue = Mutex::new(items.iter().zip(&mut slots));
    share(workers().min(items.len()).saturating_sub(1), || loop {
        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
        let Some((item, slot)) = next else { break };
        *slot = Some(run(item));
    });
    slots
        .into_iter()
        .map(|slot| slot.expect("every queued item was visited"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_visited_once_at_its_own_index() {
        for (stride, rows_count) in [(3, 1), (7, 5), (1024, 401), (5000, 97)] {
            let mut data = vec![0u32; stride * rows_count];
            rows(&mut data, stride, |y, row| {
                for (x, value) in row.iter_mut().enumerate() {
                    *value += (y * stride + x) as u32 + 1;
                }
            });
            assert!(data.iter().enumerate().all(|(i, v)| *v == i as u32 + 1));
        }
    }

    #[test]
    fn a_failed_row_fails_the_whole_pass_and_items_keep_their_order() {
        let mut data = vec![0u8; 1024 * 512];
        assert!(try_rows(&mut data, 1024, |y, _| (y != 300).then_some(())).is_none());
        assert!(try_rows(&mut data, 1024, |_, _| Some(())).is_some());
        let items: Vec<_> = (0..100).collect();
        assert_eq!(
            map(&items, |n| n * 2),
            (0..200).step_by(2).collect::<Vec<_>>()
        );
    }
}
