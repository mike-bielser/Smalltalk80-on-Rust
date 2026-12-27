//! Optional performance counters, compiled in only with the `stats` cargo
//! feature (`cargo build --features st80-vm/stats`). Without the feature the
//! counting macro expands to nothing, so normal builds pay nothing.
//!
//! `examples/bench.rs` prints these for a few headless scenarios.

use std::time::Duration;

/// Counters kept by the interpreter while it runs.
#[derive(Clone, Debug)]
pub struct Stats {
    /// Full garbage collections run, and the time they took.
    pub gcs: u64,
    pub gc_time: Duration,
    /// Young-generation collections run, and the time they took.
    pub young_gcs: u64,
    pub young_gc_time: Duration,
    /// Young collections checked against a full trace, and the young
    /// objects those found reachable that the young collection missed (each
    /// would be a hole in the write barrier).
    pub young_checks: u64,
    pub young_check_misses: u64,
    /// Check one young collection in this many against a full trace (0, the
    /// default, checks none). Kept by `reset_counters`.
    pub check_young_every: u64,
    /// Objects allocated, and how many of those were method or block contexts.
    pub allocations: u64,
    pub contexts: u64,
    /// Method lookups (sends that reached the method cache) and cache misses.
    pub lookups: u64,
    pub cache_misses: u64,
    /// Calls and failures per primitive index.
    pub primitive_calls: [u64; 256],
    pub primitive_failures: [u64; 256],
}

impl Stats {
    /// Sets the counters to zero.
    pub fn reset_counters(&mut self) {
        *self = Stats {
            check_young_every: self.check_young_every,
            ..Stats::default()
        };
    }
}

impl Default for Stats {
    fn default() -> Self {
        Stats {
            gcs: 0,
            gc_time: Duration::ZERO,
            young_gcs: 0,
            young_gc_time: Duration::ZERO,
            young_checks: 0,
            young_check_misses: 0,
            check_young_every: 0,
            allocations: 0,
            contexts: 0,
            lookups: 0,
            cache_misses: 0,
            primitive_calls: [0; 256],
            primitive_failures: [0; 256],
        }
    }
}

/// Adds one to a counter of `Interpreter::stats` when the `stats` feature is
/// on; expands to nothing otherwise.
macro_rules! count {
    ($vm:expr, $($field:tt)+) => {
        #[cfg(feature = "stats")]
        {
            $vm.stats.$($field)+ += 1;
        }
    };
}
pub(crate) use count;
