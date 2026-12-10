//! Behavioural tests: every operation must match its sequential equivalent,
//! keep order, use the expected threads, and propagate panics faithfully.

use std::collections::HashSet;
use std::panic::{self, AssertUnwindSafe};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::thread::{self, ThreadId};

use gear::Gear;

const LENGTHS: [usize; 11] = [0, 1, 2, 3, 7, 63, 64, 65, 1_000, 4_097, 10_007];
const THREADS: [usize; 7] = [1, 2, 3, 4, 7, 8, 64];

/// Every interesting configuration: always split, never split, and a
/// threshold that falls in the middle of `LENGTHS`.
fn gears() -> Vec<Gear> {
    let mut gears = Vec::new();
    for &threads in &THREADS {
        for &threshold in &[0, 64, usize::MAX] {
            gears.push(Gear::new().threads(threads).threshold(threshold));
        }
    }
    gears
}

fn mix(x: u64) -> u64 {
    let x = x.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (x ^ (x >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9)
}

#[test]
fn map_matches_sequential() {
    for gear in gears() {
        for &len in &LENGTHS {
            let input: Vec<u64> = (0..len as u64).collect();
            let expected: Vec<u64> = input.iter().map(|&x| mix(x)).collect();
            assert_eq!(gear.map(input, mix), expected, "{gear:?} len={len}");
        }
    }
}

#[test]
fn map_slice_matches_sequential() {
    for gear in gears() {
        for &len in &LENGTHS {
            let input: Vec<u64> = (0..len as u64).collect();
            let expected: Vec<u64> = input.iter().map(|&x| mix(x)).collect();
            assert_eq!(
                gear.map_slice(&input, |&x| mix(x)),
                expected,
                "{gear:?} len={len}"
            );
        }
    }
}

#[test]
fn for_each_mut_matches_sequential() {
    for gear in gears() {
        for &len in &LENGTHS {
            let mut data: Vec<u64> = (0..len as u64).collect();
            let expected: Vec<u64> = data.iter().map(|&x| mix(x)).collect();
            gear.for_each_mut(&mut data, |x| *x = mix(*x));
            assert_eq!(data, expected, "{gear:?} len={len}");
        }
    }
}

#[test]
fn map_reduce_matches_sequential() {
    for gear in gears() {
        for &len in &LENGTHS {
            let input: Vec<u64> = (0..len as u64).collect();
            let expected = input.iter().fold(0u64, |acc, &x| acc.wrapping_add(mix(x)));
            let got = gear.map_reduce(&input, || 0, |&x| mix(x), u64::wrapping_add);
            assert_eq!(got, expected, "{gear:?} len={len}");
        }
    }
}

#[test]
fn map_reduce_keeps_order_for_non_commutative_reduce() {
    let words: Vec<String> = (0..2_000).map(|i| format!("{i},")).collect();
    let expected: String = words.concat();
    for gear in gears() {
        let joined = gear.map_reduce(&words, String::new, String::clone, |mut a, b| {
            a.push_str(&b);
            a
        });
        assert_eq!(joined, expected, "{gear:?}");
    }
}

#[test]
fn map_reduce_of_empty_input_is_identity() {
    let empty: [u8; 0] = [];
    for gear in gears() {
        assert_eq!(gear.map_reduce(&empty, || 42, |_| 0, |a, b| a + b), 42);
    }
}

#[test]
fn randomised_configurations_match_sequential() {
    // Small xorshift generator: deterministic, dependency-free.
    let mut state = 0x2545_F491_4F6C_DD1D_u64;
    let mut next = move |bound: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % bound
    };
    for _ in 0..300 {
        let len = next(5_000) as usize;
        let gear = Gear::new()
            .threads(next(20) as usize)
            .threshold(next(200) as usize);
        let input: Vec<u64> = (0..len).map(|_| next(u64::MAX)).collect();
        let expected: Vec<u64> = input.iter().map(|&x| mix(x)).collect();
        assert_eq!(
            gear.map_slice(&input, |&x| mix(x)),
            expected,
            "{gear:?} len={len}"
        );
        assert_eq!(gear.map(input, mix), expected, "{gear:?} len={len}");
    }
}

#[test]
fn owned_elements_need_not_be_clone() {
    #[derive(Debug, PartialEq)]
    struct Ticket(u32);

    let tickets: Vec<Ticket> = (0..10_000).map(Ticket).collect();
    let numbers = Gear::new()
        .threshold(0)
        .threads(4)
        .map(tickets, |Ticket(n)| n);
    assert_eq!(numbers, (0..10_000).collect::<Vec<_>>());
}

#[test]
fn every_owned_element_is_dropped_exactly_once() {
    static DROPS: AtomicUsize = AtomicUsize::new(0);
    struct Counted;
    impl Drop for Counted {
        fn drop(&mut self) {
            DROPS.fetch_add(1, Ordering::SeqCst);
        }
    }

    let input: Vec<Counted> = (0..9_999).map(|_| Counted).collect();
    let out = Gear::new().threshold(0).threads(5).map(input, |c| {
        drop(c);
        1u8
    });
    assert_eq!(out.len(), 9_999);
    assert_eq!(DROPS.load(Ordering::SeqCst), 9_999);
}

#[test]
fn closures_may_borrow_from_the_stack() {
    let lookup: Vec<u64> = (0..256).map(|i| i * 3).collect();
    let indices: Vec<u8> = (0..=255).cycle().take(50_000).collect();
    let gear = Gear::new().threshold(0).threads(4);

    let mapped = gear.map_slice(&indices, |&i| lookup[i as usize]);
    assert_eq!(mapped[300], lookup[300 % 256]);

    let total = gear.map_reduce(&indices, || 0, |&i| lookup[i as usize], |a, b| a + b);
    assert_eq!(total, mapped.iter().sum::<u64>());
}

fn record_threads(gear: Gear, len: usize) -> HashSet<ThreadId> {
    let seen = Mutex::new(HashSet::new());
    let input = vec![0u8; len];
    gear.map_slice(&input, |_| {
        seen.lock().unwrap().insert(thread::current().id());
    });
    seen.into_inner().unwrap()
}

#[test]
fn no_threads_are_spawned_at_or_below_the_threshold() {
    let gear = Gear::new().threshold(1_000).threads(8);
    let seen = record_threads(gear, 1_000);
    assert_eq!(seen.len(), 1);
    assert!(seen.contains(&thread::current().id()));
}

#[test]
fn above_the_threshold_each_chunk_gets_its_own_thread() {
    for &threads in &[2, 3, 4, 8] {
        let gear = Gear::new().threshold(1_000).threads(threads);
        let seen = record_threads(gear, 1_001);
        assert_eq!(seen.len(), gear.workers_for(1_001));
        assert_eq!(seen.len(), threads);
        // The calling thread processes the first chunk itself.
        assert!(seen.contains(&thread::current().id()));
    }
}

fn panic_message<R>(f: impl FnOnce() -> R) -> String {
    match panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(_) => panic!("expected a panic"),
        Err(payload) => payload
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
            .unwrap_or_default(),
    }
}

#[test]
fn worker_panics_reach_the_caller_with_their_payload() {
    let gear = Gear::new().threshold(0).threads(4);
    let input: Vec<u32> = (0..4_000).collect();

    // 3 500 falls in the last chunk, processed on a spawned thread.
    let msg = panic_message(|| {
        gear.map_slice(&input, |&x| {
            if x == 3_500 {
                panic!("bad element {x}")
            } else {
                x
            }
        })
    });
    assert_eq!(msg, "bad element 3500");

    // 10 falls in the first chunk, processed on the calling thread.
    let msg = panic_message(|| {
        gear.map(input.clone(), |x| {
            if x == 10 {
                panic!("bad element {x}")
            } else {
                x
            }
        })
    });
    assert_eq!(msg, "bad element 10");

    let msg = panic_message(|| {
        gear.map_reduce(
            &input,
            || 0,
            |&x| x,
            |a, b| {
                if b > 3_990 {
                    panic!("overflowed")
                } else {
                    a + b
                }
            },
        )
    });
    assert_eq!(msg, "overflowed");
}
