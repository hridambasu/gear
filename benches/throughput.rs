//! Sequential vs. parallel throughput for cheap and expensive workloads.
//!
//! Run with `cargo bench`, or `cargo bench -- <filter>` to run only the
//! workloads whose name contains `<filter>`. Prints a Markdown table of the
//! median wall-clock time per call.
//!
//! This harness uses only the standard library so the crate stays
//! dependency-free. It needs Rust 1.66+ for `std::hint::black_box`; the MSRV
//! applies to the library itself.

#![allow(clippy::incompatible_msrv)]

use std::hint::black_box;
use std::time::{Duration, Instant};

use gear::Gear;

const SIZES: [usize; 4] = [1_000, 10_000, 100_000, 1_000_000];
const MIN_SAMPLES: usize = 11;
const TARGET: Duration = Duration::from_millis(400);

/// A benchmarked job: runs one workload over the input with the given `Gear`
/// and returns a checksum so results can be compared and not optimised away.
type Workload = fn(Gear, &[u64]) -> u64;

fn main() {
    let filter: Option<String> = std::env::args().skip(1).find(|a| !a.starts_with("--"));
    let threads = Gear::new().get_threads();

    println!("threads: {threads}\n");
    println!(
        "| workload | n | sequential | gear (always split) | gear (default threshold) | speedup |"
    );
    println!("|---|---:|---:|---:|---:|---:|");

    let workloads: [(&str, Workload); 4] = [
        ("square (map_slice)", square),
        ("sum of squares (map_reduce)", sum_of_squares),
        ("collatz steps (map_slice)", collatz),
        ("is prime (map_reduce)", count_primes),
    ];

    let sequential = Gear::new().threads(1);
    let always = Gear::new().threshold(0);
    let default = Gear::new();

    for (name, run) in workloads {
        if filter.as_deref().map_or(false, |f| !name.contains(f)) {
            continue;
        }
        for &n in &SIZES {
            let input: Vec<u64> = (1..=n as u64).collect();
            let expected = run(sequential, &input);
            assert_eq!(
                run(always, &input),
                expected,
                "{name}: parallel result differs"
            );

            let seq = measure(|| run(sequential, black_box(&input)));
            let par = measure(|| run(always, black_box(&input)));
            let def = measure(|| run(default, black_box(&input)));
            println!(
                "| {name} | {n} | {} | {} | {} | {:.2}x |",
                fmt(seq),
                fmt(par),
                fmt(def),
                seq.as_secs_f64() / def.as_secs_f64(),
            );
        }
    }
}

fn square(gear: Gear, input: &[u64]) -> u64 {
    let out = gear.map_slice(input, |&x| x.wrapping_mul(x));
    out[out.len() / 2]
}

fn sum_of_squares(gear: Gear, input: &[u64]) -> u64 {
    gear.map_reduce(input, || 0, |&x| x.wrapping_mul(x), u64::wrapping_add)
}

fn collatz(gear: Gear, input: &[u64]) -> u64 {
    let steps = gear.map_slice(input, |&start| {
        let (mut n, mut steps) = (start, 0u64);
        while n != 1 {
            n = if n % 2 == 0 { n / 2 } else { 3 * n + 1 };
            steps += 1;
        }
        steps
    });
    steps.iter().copied().max().unwrap_or(0)
}

fn count_primes(gear: Gear, input: &[u64]) -> u64 {
    gear.map_reduce(input, || 0, |&n| u64::from(is_prime(n)), |a, b| a + b)
}

fn is_prime(n: u64) -> bool {
    if n < 4 {
        return n >= 2;
    }
    if n % 2 == 0 {
        return false;
    }
    let mut d = 3;
    while d * d <= n {
        if n % d == 0 {
            return false;
        }
        d += 2;
    }
    true
}

/// Median time per call over at least `MIN_SAMPLES` runs and `TARGET` time.
fn measure<T>(mut f: impl FnMut() -> T) -> Duration {
    black_box(f()); // warm up caches and the allocator
    let mut samples = Vec::new();
    let started = Instant::now();
    while samples.len() < MIN_SAMPLES || started.elapsed() < TARGET {
        let t = Instant::now();
        black_box(f());
        samples.push(t.elapsed());
        if samples.len() >= 10_000 {
            break;
        }
    }
    samples.sort_unstable();
    samples[samples.len() / 2]
}

fn fmt(d: Duration) -> String {
    let us = d.as_secs_f64() * 1e6;
    if us < 1_000.0 {
        format!("{us:.1} µs")
    } else {
        format!("{:.2} ms", us / 1_000.0)
    }
}
