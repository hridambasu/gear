# gear

[![CI](https://github.com/hridambasu/gear/actions/workflows/ci.yml/badge.svg)](https://github.com/hridambasu/gear/actions/workflows/ci.yml)
[![MSRV](https://img.shields.io/badge/rustc-1.63%2B-blue.svg)](#minimum-supported-rust-version)
[![License: MIT](https://img.shields.io/badge/license-MIT-green.svg)](LICENSE)
![Dependencies: none](https://img.shields.io/badge/dependencies-none-brightgreen.svg)

**Threshold-gated data parallelism for Rust.** `gear` splits a data-parallel
job across CPU cores only when the input is large enough to pay for the
threads. Small inputs run sequentially on the calling thread with no threads
spawned; large inputs are cut into one contiguous chunk per core, processed on
scoped threads, and joined back in order.

```rust
let numbers: Vec<u64> = (1..=1_000_000).collect();

// Above the threshold: split across cores. Below it: a plain loop.
let squares = gear::map_slice(&numbers, |&x| x * x);
let total = gear::map_reduce(&numbers, || 0, |&x| x, |a, b| a + b);
```

## Features

- **Zero dependencies**, `#![forbid(unsafe_code)]`, standard library only.
- **Borrow-friendly:** built on `std::thread::scope`, so closures can capture
  references to local data. No `'static` bounds.
- **Move-friendly:** `map` moves owned elements to workers, so `T` needs to
  be `Send`, not `Clone`.
- **Order preserving and deterministic:** results come back in input order,
  and `map_reduce` combines chunks left to right, so non-commutative
  reductions such as string concatenation work.
- **No idle caller:** the calling thread processes the first chunk itself,
  so a call on `n` threads spawns `n - 1`.
- **Panic transparent:** a panic in any worker is re-raised on the caller
  with its original payload, after every worker has finished.
- **Predictable:** the split depends only on the input length, the threshold
  and the thread count, and `Gear::workers_for` tells you the outcome in
  advance.

## Installation

`gear` is not published to crates.io. Add it as a Git dependency:

```toml
[dependencies]
gear = { git = "https://github.com/hridambasu/gear" }
```

## Usage

### Crate-level functions

The free functions use the default configuration: a threshold of
[`DEFAULT_THRESHOLD`](src/config.rs) (4 096 elements) and one thread per
unit of available parallelism.

```rust
// Consume a Vec: elements are moved to workers, no Clone required.
let names = vec![String::from("ada"), String::from("grace")];
let upper = gear::map(names, |name| name.to_uppercase());

// Borrow a slice.
let lengths = gear::map_slice(&upper, |name| name.len());

// Update in place: each thread owns a disjoint sub-slice, no locks.
let mut samples = vec![0.25_f32; 1 << 20];
gear::for_each_mut(&mut samples, |s| *s = s.sqrt());

// Map and reduce with an associative operator.
let longest = gear::map_reduce(&upper, || 0, |name| name.len(), usize::max);
```

### Configuring a `Gear`

```rust
use gear::Gear;

// Expensive per-element work: parallelise from 64 elements, on at most 8 threads.
let gear = Gear::new().threshold(64).threads(8);

assert_eq!(gear.workers_for(64), 1);  // at the threshold: sequential
assert_eq!(gear.workers_for(65), 8);  // above it: split eight ways
assert_eq!(gear.workers_for(3), 1);   // still sequential, below the threshold

let checksums = gear.map((0..1_000u64).collect(), |seed| {
    (0..10_000).fold(seed, |h, i| h.rotate_left(5) ^ i)
});
```

`Gear` is a small `Copy` value; build it once and reuse it.

### API

Every operation exists as a `Gear` method and as a crate-level function.

| Operation | Input | Closure(s) | Returns |
|---|---|---|---|
| `map` | `Vec<T>`, consumed | `Fn(T) -> R` | `Vec<R>` |
| `map_slice` | `&[T]` | `Fn(&T) -> R` | `Vec<R>` |
| `for_each_mut` | `&mut [T]` | `Fn(&mut T)` | `()` |
| `map_reduce` | `&[T]` | `identity: Fn() -> A`, `map: Fn(&T) -> A`, `reduce: Fn(A, A) -> A` | `A` |

Elements must be `Send` when moved or mutated and `Sync` when shared;
results must be `Send`; closures must be `Sync`. `map_reduce` returns the same
value as the sequential fold whenever `reduce` is associative and `identity()`
is its neutral element.

| `Gear` method | Purpose |
|---|---|
| `Gear::new()` / `Gear::default()` | Default threshold, one thread per core |
| `.threshold(n)` | Inputs of at most `n` elements run sequentially (`0` splits every input of 2+ elements) |
| `.threads(n)` | At most `n` threads per call, counting the caller (`0` is treated as `1`) |
| `.workers_for(len)` | How many threads an input of `len` elements would use |

## How it works

```text
len <= threshold, or threads == 1      len > threshold
┌───────────────────────────────┐      ┌───────────────────────────────────────────────────┐
│ calling thread: f(x0), f(x1)… │      │ workers   = min(threads, len)                     │
│ no threads spawned            │      │ chunk_len = ceil(len / workers)                   │
└───────────────────────────────┘      │                                                   │
                                       │ [ chunk 0  | chunk 1  | chunk 2  | chunk 3  ]     │
                                       │   caller     spawned    spawned    spawned        │
                                       │                                                   │
                                       │ join in order → Vec<R>, or reduce(acc, chunk_i)   │
                                       └───────────────────────────────────────────────────┘
```

1. **Decide.** If the input has at most `threshold` elements, or only one
   thread is allowed, the operation is a plain sequential loop.
2. **Partition.** Otherwise the input is cut into contiguous chunks of
   `ceil(len / min(threads, len))` elements. Rounding up means no chunk is
   ever empty and there are never more chunks than threads.
3. **Run.** Chunks after the first go to threads spawned inside a
   `std::thread::scope`; the calling thread processes the first chunk. Each
   worker builds its own result, so there is no shared lock.
4. **Join.** Results are appended (or reduced) in chunk order. If any worker
   panicked, the scope waits for the rest and the first panic is resumed with
   its original payload.

For `map`, owned chunks are cut from the back of the input `Vec`, so each
element after the first chunk is moved once and the first chunk keeps the
original allocation.

## Choosing a threshold

The right threshold depends on how expensive each element is, not just on
how many there are. Spawning costs tens of microseconds per call (35–50 µs on
the machine below), so splitting only pays off once the sequential work is
well above that.

A practical starting point: measure the per-element cost `t` and the spawn
cost `s` (the "threshold 0" column below at 1 000 elements is a good proxy),
then set the threshold to about `10 × s / t` elements. For the Collatz
workload below, `t ≈ 97 ns` and `s ≈ 40 µs`, giving about 4 000, which is
close to the default. Trivially cheap operations, such as one multiplication
per element, are limited by memory bandwidth rather than CPU and may never
benefit; give them a high threshold or keep them sequential.

## Benchmarks

Median time per call from `cargo bench` on a 2-vCPU Intel Xeon @ 2.30 GHz,
Rust 1.97, Linux. *Speedup* compares the default threshold (4 096) with
sequential execution.

| Workload | n | Sequential | gear, threshold 0 | gear, default | Speedup |
|---|---:|---:|---:|---:|---:|
| Collatz steps (`map_slice`) | 1 000 | 67.6 µs | 88.7 µs | 67.6 µs | 1.00× |
| | 10 000 | 969.6 µs | 575.4 µs | 568.3 µs | 1.71× |
| | 100 000 | 12.24 ms | 6.56 ms | 6.65 ms | 1.84× |
| | 1 000 000 | 152.20 ms | 82.22 ms | 82.15 ms | 1.85× |
| Prime count (`map_reduce`) | 1 000 | 3.7 µs | 50.1 µs | 3.6 µs | 1.00× |
| | 10 000 | 105.1 µs | 113.4 µs | 112.6 µs | 0.93× |
| | 100 000 | 2.39 ms | 1.55 ms | 1.54 ms | 1.55× |
| | 1 000 000 | 56.07 ms | 34.64 ms | 34.67 ms | 1.62× |
| Sum of squares (`map_reduce`) | 1 000 | 0.3 µs | 42.5 µs | 0.3 µs | 1.05× |
| | 10 000 | 2.7 µs | 42.1 µs | 45.8 µs | 0.06× |
| | 100 000 | 27.9 µs | 60.6 µs | 63.6 µs | 0.44× |
| | 1 000 000 | 617.5 µs | 488.4 µs | 414.5 µs | 1.49× |
| Square (`map_slice`) | 1 000 | 0.3 µs | 35.6 µs | 0.3 µs | 1.00× |
| | 10 000 | 2.6 µs | 46.3 µs | 46.3 µs | 0.06× |
| | 100 000 | 26.5 µs | 109.8 µs | 100.8 µs | 0.26× |
| | 1 000 000 | 764.5 µs | 978.4 µs | 1.04 ms | 0.73× |

What the numbers show:

- **CPU-bound work scales.** Collatz reaches 1.84–1.85× on two cores from
  100 000 elements on.
- **The threshold removes the spawn cost for small inputs.** At 1 000
  elements, always splitting costs 20–50 µs; the default runs sequentially and
  matches the plain loop.
- **Uneven work limits static partitioning.** Trial division gets more
  expensive as numbers grow, so the last chunk carries more work and the
  prime count tops out at 1.62×.
- **Memory-bound work does not benefit.** Squaring is one multiplication per
  element; splitting it is slower at every size measured, which is why cheap
  operations need a much higher threshold than the default.

Reproduce with:

```sh
cargo bench                  # all workloads
cargo bench -- collatz       # only workloads whose name contains "collatz"
```

## When to use something else

`gear` spawns fresh scoped threads on every call and divides work statically.
That keeps it small, dependency-free and easy to reason about, but
[rayon](https://github.com/rayon-rs/rayon) is the better choice when you need:

- **many small parallel calls**, where a persistent thread pool avoids paying
  the spawn cost each time;
- **uneven per-element cost**, where work stealing balances the load;
- **nested or recursive parallelism**, or parallel iterators beyond map,
  for-each and reduce.

## Examples

```sh
cargo run --release --example squares           # the cheap, memory-bound case
cargo run --release --example primes            # the CPU-bound case
cargo run --release --example primes -- 500000  # custom limit
```

## Development

```sh
cargo test                                  # unit, integration and doc tests
cargo test --release
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo doc --no-deps --open
cargo bench
```

CI runs formatting, Clippy, tests on Linux, macOS and Windows, docs, the
MSRV build and a benchmark build on every push and pull request.

```text
src/lib.rs           crate documentation, re-exports, crate-level functions
src/config.rs        Gear: threshold, thread count, partitioning plan
src/ops.rs           map, map_slice, for_each_mut, map_reduce
tests/parallel.rs    equivalence, ordering, thread-usage and panic tests
examples/            squares and primes
benches/throughput.rs  dependency-free benchmark harness
```

### Minimum supported Rust version

The library supports Rust **1.63** and later (the release that stabilised
`std::thread::scope`). The benchmark harness needs 1.66 for
`std::hint::black_box`.

## License

Released under the [MIT License](LICENSE).
