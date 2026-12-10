//! Threshold-gated data parallelism on scoped threads.
//!
//! `gear` splits a data-parallel job across CPU cores **only when the input is
//! large enough to pay for it**. Inputs at or below a threshold run
//! sequentially on the calling thread with no threads spawned; larger inputs
//! are cut into contiguous chunks, one per core, processed on
//! [scoped threads](std::thread::scope) and stitched back together in order.
//!
//! - **Zero dependencies** and `#![forbid(unsafe_code)]`.
//! - **No `'static` bounds:** closures may borrow from the caller's stack.
//! - **No `Clone` or `Default` bounds:** owned elements are moved to workers.
//! - **Order preserving** and deterministic.
//! - **Panic transparent:** a panic in a worker is re-raised on the caller
//!   with its original payload.
//!
//! # Quick start
//!
//! The free functions use a default [`Gear`]: [`DEFAULT_THRESHOLD`] elements
//! and one thread per core.
//!
//! ```
//! let numbers: Vec<i64> = (1..=1_000_000).collect();
//!
//! let squares = gear::map_slice(&numbers, |&x| x * x);
//! assert_eq!(squares[999_999], 1_000_000_000_000);
//!
//! let total = gear::map_reduce(&numbers, || 0, |&x| x, |a, b| a + b);
//! assert_eq!(total, 500_000_500_000);
//! ```
//!
//! Build a [`Gear`] to tune the threshold or cap the number of threads:
//!
//! ```
//! use gear::Gear;
//!
//! // Each element is expensive, so parallelise even small inputs.
//! let gear = Gear::new().threshold(16).threads(4);
//! let digests = gear.map((0..64u64).collect(), |seed| {
//!     (0..10_000).fold(seed, |h, i| h.rotate_left(5) ^ i)
//! });
//! assert_eq!(digests.len(), 64);
//! ```
//!
//! # Choosing a threshold
//!
//! Spawning a thread costs on the order of tens of microseconds. Splitting
//! pays off once the work per input, divided by the number of cores, clearly
//! exceeds that cost. For cheap per-element work (an addition, a
//! multiplication) the job is usually memory-bound and gains little at any
//! size; for expensive per-element work (hashing, parsing, simulation) a
//! threshold of a few dozen elements can already be worthwhile. Measure with
//! `cargo bench` and set [`Gear::threshold`] accordingly.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![warn(missing_debug_implementations, rust_2018_idioms, unreachable_pub)]

mod config;
mod ops;

pub use crate::config::{Gear, DEFAULT_THRESHOLD};

/// Applies `f` to every element of `input` using a default [`Gear`].
///
/// See [`Gear::map`].
///
/// ```
/// let lengths = gear::map(vec!["a".to_string(), "bc".to_string()], |s| s.len());
/// assert_eq!(lengths, [1, 2]);
/// ```
pub fn map<T, R, F>(input: Vec<T>, f: F) -> Vec<R>
where
    T: Send,
    R: Send,
    F: Fn(T) -> R + Sync,
{
    Gear::new().map(input, f)
}

/// Applies `f` to a reference to every element of `input` using a default
/// [`Gear`].
///
/// See [`Gear::map_slice`].
///
/// ```
/// let doubled = gear::map_slice(&[1, 2, 3], |x| x * 2);
/// assert_eq!(doubled, [2, 4, 6]);
/// ```
pub fn map_slice<T, R, F>(input: &[T], f: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(&T) -> R + Sync,
{
    Gear::new().map_slice(input, f)
}

/// Calls `f` on every element of `data` in place using a default [`Gear`].
///
/// See [`Gear::for_each_mut`].
///
/// ```
/// let mut values = vec![1, 2, 3];
/// gear::for_each_mut(&mut values, |v| *v *= 10);
/// assert_eq!(values, [10, 20, 30]);
/// ```
pub fn for_each_mut<T, F>(data: &mut [T], f: F)
where
    T: Send,
    F: Fn(&mut T) + Sync,
{
    Gear::new().for_each_mut(data, f);
}

/// Maps and reduces `input` using a default [`Gear`].
///
/// See [`Gear::map_reduce`].
///
/// ```
/// let longest = gear::map_reduce(&["gear", "train", "sprocket"], || 0, |w| w.len(), usize::max);
/// assert_eq!(longest, 8);
/// ```
pub fn map_reduce<T, A, Id, M, Op>(input: &[T], identity: Id, map: M, reduce: Op) -> A
where
    T: Sync,
    A: Send,
    Id: Fn() -> A + Sync,
    M: Fn(&T) -> A + Sync,
    Op: Fn(A, A) -> A + Sync,
{
    Gear::new().map_reduce(input, identity, map, reduce)
}

/// Compiles and runs the Rust snippets in `README.md` as doctests.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
