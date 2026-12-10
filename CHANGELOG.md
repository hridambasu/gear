# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [0.2.0] - 2026-12-10

The prototype binary is now a documented, tested library crate named `gear`.

### Added

- `Gear` configuration type with a sequential-cutoff `threshold` and a
  maximum `threads` count, plus `workers_for` to inspect how an input of a
  given length will be divided.
- Four operations, available as `Gear` methods and as crate-level functions
  using the default configuration:
  - `map`: consumes a `Vec<T>`, moving elements to workers.
  - `map_slice`: maps over a borrowed slice.
  - `for_each_mut`: updates a slice in place.
  - `map_reduce`: maps and folds with an associative operator, combining
    per-chunk results in input order.
- Integration tests covering equivalence with sequential code across thread
  counts and thresholds, ordering, thread usage, drop accounting and panic
  propagation; doctests for every public item.
- `squares` and `primes` examples and a dependency-free `cargo bench`
  harness.
- GitHub Actions CI: formatting, Clippy, tests on Linux, macOS and Windows,
  docs, MSRV (Rust 1.63) and benchmark build.

### Changed

- Work runs on `std::thread::scope`, so closures can borrow from the caller
  and no longer need `'static` bounds. Capturing closures are accepted, not
  only function pointers.
- Dropped the `Clone`, `Default` and `Debug` bounds on inputs and outputs.
- The calling thread processes the first chunk instead of idling, and each
  worker returns its own results, removing the shared `Arc<Mutex<Vec<_>>>`.
- Replaced the `num_cpus` dependency with `std::thread::available_parallelism`;
  the crate now has no dependencies.
- The default threshold is 4 096 elements (was a hard-coded 100) and is
  configurable per `Gear`.

### Fixed

- Inputs whose length was not a multiple of the CPU count were split into one
  chunk more than there were CPUs.
- On machines with more CPUs than input elements above the threshold, the
  chunk size was zero and `slice::chunks(0)` panicked.
- Worker panics surfaced as an opaque `unwrap` failure on the join handle;
  they now propagate with their original message.

## [0.1.0] - 2024-04-10

- Initial prototype: a binary that squares one million numbers, splitting the
  work across threads when the input exceeds a fixed threshold.

[0.2.0]: https://github.com/hridambasu/gear/compare/60bd623...07e9648
[0.1.0]: https://github.com/hridambasu/gear/tree/60bd623a54de89aa02a20fc921e8432d86bfa085
