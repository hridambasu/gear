use std::panic;
use std::thread::{self, ScopedJoinHandle};

use crate::config::Gear;

impl Gear {
    /// Applies `f` to every element of `input`, consuming it, and returns the
    /// results in input order.
    ///
    /// Elements are moved into the threads that process them, so `T` does not
    /// need to be `Clone`. `f` may borrow from the caller's stack: it only has
    /// to be `Sync`, not `'static`.
    ///
    /// # Panics
    ///
    /// If `f` panics on any thread, every thread is joined and the first panic
    /// is then resumed on the calling thread with its original payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use gear::Gear;
    ///
    /// let gear = Gear::new().threshold(2);
    /// let names = vec![String::from("ada"), String::from("grace"), String::from("linus")];
    /// let shouted = gear.map(names, |name| name.to_uppercase());
    /// assert_eq!(shouted, ["ADA", "GRACE", "LINUS"]);
    /// ```
    pub fn map<T, R, F>(&self, input: Vec<T>, f: F) -> Vec<R>
    where
        T: Send,
        R: Send,
        F: Fn(T) -> R + Sync,
    {
        let len = input.len();
        let plan = self.plan(len);
        if plan.is_sequential() {
            return input.into_iter().map(f).collect();
        }

        let (head, tail) = split_vec(input, plan.chunk_len);
        let f = &f;
        thread::scope(|scope| {
            let handles: Vec<_> = tail
                .into_iter()
                .map(|chunk| scope.spawn(move || chunk.into_iter().map(f).collect::<Vec<R>>()))
                .collect();

            let mut out = Vec::with_capacity(len);
            out.extend(head.into_iter().map(f));
            for handle in handles {
                out.extend(join(handle));
            }
            out
        })
    }

    /// Applies `f` to a reference to every element of `input` and returns the
    /// results in input order.
    ///
    /// # Panics
    ///
    /// If `f` panics on any thread, every thread is joined and the first panic
    /// is then resumed on the calling thread with its original payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use gear::Gear;
    ///
    /// let offset = 10; // borrowed by the closure: no `'static` bound
    /// let values: Vec<u32> = (0..10_000).collect();
    /// let shifted = Gear::new().map_slice(&values, |v| v + offset);
    /// assert_eq!(shifted[9_999], 10_009);
    /// ```
    pub fn map_slice<T, R, F>(&self, input: &[T], f: F) -> Vec<R>
    where
        T: Sync,
        R: Send,
        F: Fn(&T) -> R + Sync,
    {
        let plan = self.plan(input.len());
        if plan.is_sequential() {
            return input.iter().map(f).collect();
        }

        let mut chunks = input.chunks(plan.chunk_len);
        let head = chunks.next().unwrap_or_default();
        let f = &f;
        thread::scope(|scope| {
            let handles: Vec<_> = chunks
                .map(|chunk| scope.spawn(move || chunk.iter().map(f).collect::<Vec<R>>()))
                .collect();

            let mut out = Vec::with_capacity(input.len());
            out.extend(head.iter().map(f));
            for handle in handles {
                out.extend(join(handle));
            }
            out
        })
    }

    /// Calls `f` on a mutable reference to every element of `data`, in place.
    ///
    /// Each thread owns a disjoint sub-slice, so no locking is involved.
    ///
    /// # Panics
    ///
    /// If `f` panics on any thread, every thread is joined and the first panic
    /// is then resumed on the calling thread with its original payload.
    /// Elements may be left partially updated.
    ///
    /// # Examples
    ///
    /// ```
    /// use gear::Gear;
    ///
    /// let mut pixels = vec![0.5_f32; 1 << 16];
    /// Gear::new().for_each_mut(&mut pixels, |p| *p = 1.0 - *p);
    /// assert!(pixels.iter().all(|&p| p == 0.5));
    /// ```
    pub fn for_each_mut<T, F>(&self, data: &mut [T], f: F)
    where
        T: Send,
        F: Fn(&mut T) + Sync,
    {
        let plan = self.plan(data.len());
        if plan.is_sequential() {
            data.iter_mut().for_each(f);
            return;
        }

        let mut chunks = data.chunks_mut(plan.chunk_len);
        let head = chunks.next().unwrap_or_default();
        let f = &f;
        thread::scope(|scope| {
            let handles: Vec<_> = chunks
                .map(|chunk| scope.spawn(move || chunk.iter_mut().for_each(f)))
                .collect();

            head.iter_mut().for_each(f);
            for handle in handles {
                join(handle);
            }
        });
    }

    /// Maps every element with `map` and combines the results with `reduce`.
    ///
    /// Each thread folds its chunk starting from `identity()`; the per-chunk
    /// results are then combined left to right in input order. The result
    /// equals the sequential fold
    /// `input.iter().fold(identity(), |acc, x| reduce(acc, map(x)))`
    /// whenever `reduce` is associative and `identity()` is its neutral
    /// element. `reduce` does not need to be commutative.
    ///
    /// Returns `identity()` for an empty input.
    ///
    /// # Panics
    ///
    /// If any closure panics on any thread, every thread is joined and the
    /// first panic is then resumed on the calling thread with its original
    /// payload.
    ///
    /// # Examples
    ///
    /// ```
    /// use gear::Gear;
    ///
    /// let values: Vec<u64> = (1..=100_000).collect();
    /// let sum_of_squares = Gear::new().map_reduce(&values, || 0, |&v| v * v, |a, b| a + b);
    /// assert_eq!(sum_of_squares, 333_338_333_350_000);
    /// ```
    pub fn map_reduce<T, A, Id, M, Op>(&self, input: &[T], identity: Id, map: M, reduce: Op) -> A
    where
        T: Sync,
        A: Send,
        Id: Fn() -> A + Sync,
        M: Fn(&T) -> A + Sync,
        Op: Fn(A, A) -> A + Sync,
    {
        let fold = |chunk: &[T]| chunk.iter().fold(identity(), |acc, x| reduce(acc, map(x)));

        let plan = self.plan(input.len());
        if plan.is_sequential() {
            return fold(input);
        }

        let mut chunks = input.chunks(plan.chunk_len);
        let head = chunks.next().unwrap_or_default();
        let fold = &fold;
        thread::scope(|scope| {
            let handles: Vec<_> = chunks
                .map(|chunk| scope.spawn(move || fold(chunk)))
                .collect();

            let mut acc = fold(head);
            for handle in handles {
                acc = reduce(acc, join(handle));
            }
            acc
        })
    }
}

/// Joins a scoped thread, resuming its panic (with the original payload) on
/// the calling thread instead of replacing it with a generic message.
fn join<T>(handle: ScopedJoinHandle<'_, T>) -> T {
    match handle.join() {
        Ok(value) => value,
        Err(payload) => panic::resume_unwind(payload),
    }
}

/// Splits `input` into its first `chunk_len` elements (which keep the original
/// allocation) and the remaining chunks, in order. Chunks are cut from the
/// back, so every element after the first chunk is moved exactly once.
fn split_vec<T>(mut input: Vec<T>, chunk_len: usize) -> (Vec<T>, Vec<Vec<T>>) {
    debug_assert!(chunk_len > 0);
    let mut tail = Vec::new();
    if input.is_empty() {
        return (input, tail);
    }
    let mut start = (input.len() - 1) / chunk_len * chunk_len;
    while start > 0 {
        tail.push(input.split_off(start));
        start -= chunk_len;
    }
    tail.reverse();
    (input, tail)
}

#[cfg(test)]
mod tests {
    use super::split_vec;

    #[test]
    fn split_vec_preserves_order_and_chunk_sizes() {
        for len in 0..50 {
            for chunk_len in 1..12 {
                let input: Vec<usize> = (0..len).collect();
                let (head, tail) = split_vec(input, chunk_len);
                assert_eq!(head.len(), len.min(chunk_len));
                for (i, chunk) in tail.iter().enumerate() {
                    assert!(!chunk.is_empty());
                    if i + 1 < tail.len() {
                        assert_eq!(chunk.len(), chunk_len);
                    }
                }
                let joined: Vec<usize> =
                    head.into_iter().chain(tail.into_iter().flatten()).collect();
                assert_eq!(joined, (0..len).collect::<Vec<_>>());
            }
        }
    }
}
