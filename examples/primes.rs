//! Count primes by trial division: a CPU-bound job that scales with cores.
//!
//! ```text
//! cargo run --release --example primes            # primes below 3 000 000
//! cargo run --release --example primes -- 500000  # primes below 500 000
//! ```

use std::time::Instant;

use gear::Gear;

fn is_prime(n: u64) -> bool {
    if n < 4 {
        return n >= 2;
    }
    if n % 2 == 0 {
        return false;
    }
    let mut divisor = 3;
    while divisor * divisor <= n {
        if n % divisor == 0 {
            return false;
        }
        divisor += 2;
    }
    true
}

fn main() {
    let limit: u64 = match std::env::args().nth(1) {
        Some(arg) => arg.parse().expect("limit must be a non-negative integer"),
        None => 3_000_000,
    };
    let candidates: Vec<u64> = (0..limit).collect();
    let count = |gear: Gear| {
        gear.map_reduce(
            &candidates,
            || 0u64,
            |&n| u64::from(is_prime(n)),
            |a, b| a + b,
        )
    };

    let start = Instant::now();
    let sequential = count(Gear::new().threads(1));
    let sequential_time = start.elapsed();

    let gear = Gear::new();
    let start = Instant::now();
    let parallel = count(gear);
    let parallel_time = start.elapsed();

    assert_eq!(parallel, sequential);

    println!("primes below {limit}: {parallel}");
    println!("sequential:  {sequential_time:?}");
    println!(
        "gear:        {parallel_time:?} on {} threads ({:.2}x)",
        gear.workers_for(candidates.len()),
        sequential_time.as_secs_f64() / parallel_time.as_secs_f64()
    );
}
