use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

/// Inputs with at most this many elements are processed sequentially by
/// [`Gear::new`] and by the crate-level functions.
///
/// The value is deliberately conservative: below a few thousand elements the
/// cost of spawning threads usually outweighs the work itself unless each
/// element is expensive. Tune it per workload with [`Gear::threshold`].
pub const DEFAULT_THRESHOLD: usize = 4096;

/// Configuration for splitting work across threads.
///
/// A `Gear` decides, for a given input length, whether to run sequentially on
/// the calling thread or to split the input into contiguous chunks and process
/// them on [scoped threads](std::thread::scope). The calling thread always
/// processes the first chunk itself, so at most `threads - 1` threads are
/// spawned per call.
///
/// `Gear` is a small `Copy` value: build one, keep it around, and reuse it.
///
/// # Examples
///
/// ```
/// use gear::Gear;
///
/// // Parallelise anything longer than 1 000 elements, on at most 4 threads.
/// let gear = Gear::new().threshold(1_000).threads(4);
///
/// let lengths = gear.map_slice(&["gear", "box", "ratio"], |word| word.len());
/// assert_eq!(lengths, vec![4, 3, 5]);
///
/// assert_eq!(gear.workers_for(1_000), 1); // at the threshold: sequential
/// assert_eq!(gear.workers_for(1_001), 4); // above it: split four ways
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Gear {
    threshold: usize,
    threads: usize,
}

impl Gear {
    /// Creates a `Gear` with [`DEFAULT_THRESHOLD`] and one thread per unit of
    /// [available parallelism](std::thread::available_parallelism).
    #[must_use]
    pub fn new() -> Self {
        Self {
            threshold: DEFAULT_THRESHOLD,
            threads: default_threads(),
        }
    }

    /// Sets the sequential cutoff: inputs with at most `threshold` elements
    /// are processed on the calling thread and no threads are spawned.
    ///
    /// A threshold of `0` parallelises every non-empty input.
    #[must_use]
    pub const fn threshold(mut self, threshold: usize) -> Self {
        self.threshold = threshold;
        self
    }

    /// Sets the maximum number of threads that work on one call, counting the
    /// calling thread. `0` is treated as `1`, which makes every call
    /// sequential.
    #[must_use]
    pub const fn threads(mut self, threads: usize) -> Self {
        self.threads = if threads == 0 { 1 } else { threads };
        self
    }

    /// Returns the sequential cutoff.
    #[must_use]
    pub const fn get_threshold(&self) -> usize {
        self.threshold
    }

    /// Returns the maximum number of threads per call, counting the calling
    /// thread. Always at least `1`.
    #[must_use]
    pub const fn get_threads(&self) -> usize {
        self.threads
    }

    /// Returns how many threads (including the calling thread) would process
    /// an input of `len` elements. `1` means the input runs sequentially.
    ///
    /// The input is cut into chunks of `ceil(len / threads)` elements, so the
    /// result can be lower than [`get_threads`](Self::get_threads) when the
    /// division leaves too few elements for the last threads, and it never
    /// exceeds `len`. No chunk is ever empty.
    #[must_use]
    pub const fn workers_for(&self, len: usize) -> usize {
        self.plan(len).chunks
    }

    /// Computes how an input of `len` elements is divided.
    pub(crate) const fn plan(&self, len: usize) -> Plan {
        if len <= self.threshold || self.threads == 1 || len < 2 {
            return Plan {
                chunks: 1,
                chunk_len: len,
            };
        }
        let workers = if self.threads < len {
            self.threads
        } else {
            len
        };
        let chunk_len = ceil_div(len, workers);
        Plan {
            chunks: ceil_div(len, chunk_len),
            chunk_len,
        }
    }
}

impl Default for Gear {
    fn default() -> Self {
        Self::new()
    }
}

/// How one call divides its input: `chunks` contiguous pieces of `chunk_len`
/// elements each, except the last, which may be shorter but is never empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) chunks: usize,
    pub(crate) chunk_len: usize,
}

impl Plan {
    pub(crate) const fn is_sequential(self) -> bool {
        self.chunks <= 1
    }
}

const fn ceil_div(a: usize, b: usize) -> usize {
    a / b + (a % b != 0) as usize
}

/// Available parallelism, queried once per process. On Linux the query reads
/// cgroup quotas from the filesystem, which is too slow to repeat per call.
fn default_threads() -> usize {
    static CACHED: AtomicUsize = AtomicUsize::new(0);
    match CACHED.load(Ordering::Relaxed) {
        0 => {
            let n = thread::available_parallelism().map_or(1, NonZeroUsize::get);
            CACHED.store(n, Ordering::Relaxed);
            n
        }
        n => n,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plan(threshold: usize, threads: usize, len: usize) -> Plan {
        Gear::new().threshold(threshold).threads(threads).plan(len)
    }

    #[test]
    fn inputs_at_or_below_threshold_are_sequential() {
        assert_eq!(plan(100, 8, 0).chunks, 1);
        assert_eq!(plan(100, 8, 1).chunks, 1);
        assert_eq!(plan(100, 8, 100).chunks, 1);
        assert_eq!(plan(100, 8, 101).chunks, 8);
    }

    #[test]
    fn single_thread_is_always_sequential() {
        assert_eq!(
            plan(0, 1, 1_000_000),
            Plan {
                chunks: 1,
                chunk_len: 1_000_000
            }
        );
        assert_eq!(Gear::new().threads(0).get_threads(), 1);
    }

    #[test]
    fn zero_threshold_parallelises_everything_but_tiny_inputs() {
        assert_eq!(plan(0, 4, 0).chunks, 1);
        assert_eq!(plan(0, 4, 1).chunks, 1);
        assert_eq!(plan(0, 4, 2).chunks, 2);
        assert_eq!(plan(0, 4, 3).chunks, 3);
    }

    #[test]
    fn chunks_cover_the_input_without_empty_chunks() {
        for threads in 1..=17 {
            for len in 0..=300 {
                let p = plan(0, threads, len);
                assert!(p.chunks >= 1 && p.chunks <= threads.max(1));
                if len == 0 {
                    continue;
                }
                assert!(p.chunks <= len);
                // Every chunk but the last is full; the last is non-empty.
                let full = (p.chunks - 1) * p.chunk_len;
                assert!(full < len, "empty last chunk: {p:?} len={len}");
                assert!(len - full <= p.chunk_len, "overflow: {p:?} len={len}");
            }
        }
    }

    #[test]
    fn remainder_does_not_create_an_extra_chunk() {
        // The original prototype used `len / threads` as the chunk length,
        // which produced `threads + 1` chunks whenever the division had a
        // remainder (and a zero-length chunk size when `len < threads`).
        assert_eq!(
            plan(0, 4, 10),
            Plan {
                chunks: 4,
                chunk_len: 3
            }
        );
        assert_eq!(
            plan(0, 4, 9),
            Plan {
                chunks: 3,
                chunk_len: 3
            }
        );
        assert_eq!(
            plan(0, 64, 3),
            Plan {
                chunks: 3,
                chunk_len: 1
            }
        );
    }

    #[test]
    fn default_uses_available_parallelism() {
        let expected = thread::available_parallelism().map_or(1, NonZeroUsize::get);
        assert_eq!(Gear::default().get_threads(), expected);
        assert_eq!(Gear::default().get_threshold(), DEFAULT_THRESHOLD);
    }
}
