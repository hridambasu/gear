//! Square the numbers 1..=1 000 000, sequentially and with `gear`.
//!
//! ```text
//! cargo run --release --example squares
//! ```
//!
//! Squaring is so cheap that the job is bound by memory bandwidth, not CPU,
//! so expect a modest speedup at best. Compare with the `primes` example.

use std::time::Instant;

use gear::Gear;

fn main() {
    let numbers: Vec<i64> = (1..=1_000_000).collect();
    let gear = Gear::new();

    let start = Instant::now();
    let sequential: Vec<i64> = numbers.iter().map(|&x| x * x).collect();
    let sequential_time = start.elapsed();

    let start = Instant::now();
    let parallel = gear.map_slice(&numbers, |&x| x * x);
    let parallel_time = start.elapsed();

    assert_eq!(parallel, sequential);

    println!(
        "squared {} numbers on up to {} threads",
        parallel.len(),
        gear.get_threads()
    );
    println!("first five: {:?}", &parallel[..5]);
    println!("last:       {}", parallel[parallel.len() - 1]);
    println!("sequential: {sequential_time:?}");
    println!("gear:       {parallel_time:?}");
}
