// SPDX-License-Identifier: MIT
// Copyright (c) 2026 Piotr Błażejewicz and contributors

//! Lifetimes of the result caches that are meant to refresh with the 1 s stream tick.
//!
//! These caches are stamped at or after their read, and the next tick comes about 1000 ms after
//! the previous one, give or take its jitter. With a lifetime equal to the tick (1000 ms, or
//! 2000 ms for every 2nd tick), the cache was still valid on about half the ticks where it should
//! have expired, so it refreshed only every 2nd (or 3rd) tick: shown temperatures were up to
//! about 2 s old. Each lifetime is 100 ms below its tick multiple, so a tick that runs up to
//! 100 ms early relative to the stamp still finds the cache expired. At a 200 ms tick a 900 ms
//! cache refreshes every 5th tick (once per 1000 ms).

use std::time::{Duration, Instant};

/// A cache meant to refresh on every 1 s tick.
pub const ONE_TICK: Duration = Duration::from_millis(900);
/// A cache meant to refresh on every 2nd 1 s tick.
pub const TWO_TICKS: Duration = Duration::from_millis(1900);

/// True while a cache stamped at `stamp` is still valid at `now` for the lifetime `ttl`.
#[inline]
pub fn is_fresh(stamp: Instant, now: Instant, ttl: Duration) -> bool {
    now.saturating_duration_since(stamp) < ttl
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Refreshes of a cache over 59 ticks of `tick_ms` each, where every refresh takes `read_ms`
    /// and is stamped after the read (the read starts at the tick).
    fn refreshes(ttl: Duration, tick_ms: &[u64], read_ms: u64) -> usize {
        let t0 = Instant::now();
        let mut at = t0;
        let mut stamp = None;
        let mut n = 0;
        for &step in tick_ms {
            at += Duration::from_millis(step);
            if stamp.is_none_or(|s| !is_fresh(s, at, ttl)) {
                stamp = Some(at + Duration::from_millis(read_ms));
                n += 1;
            }
        }
        n
    }

    #[test]
    fn test_one_tick_refreshes_every_1s_tick_with_jitter() {
        // Ticks of 1000-1050 ms (late ticks), and the 1000 ms tick the stream asks for.
        for tick in [1000, 1010, 1025, 1050] {
            let ticks = vec![tick; 59];
            for read_ms in [0, 5, 30] {
                assert_eq!(
                    refreshes(ONE_TICK, &ticks, read_ms),
                    59,
                    "tick {tick} read {read_ms}"
                );
            }
        }
        // Mixed jitter, including a tick that comes 50 ms early after a late one.
        let ticks: Vec<u64> = (0..59).map(|i| [1000, 1050, 950, 1020][i % 4]).collect();
        assert_eq!(refreshes(ONE_TICK, &ticks, 30), 59);
        // The old 1000 ms lifetime aliases: a read that ends after the tick start leaves the
        // cache valid at the next 1000 ms tick, so it refreshes only every 2nd tick.
        assert_eq!(refreshes(Duration::from_millis(1000), &[1000; 59], 5), 30);
    }

    #[test]
    fn test_two_ticks_refreshes_every_2nd_tick() {
        for tick in [1000, 1025, 1050] {
            assert_eq!(refreshes(TWO_TICKS, &vec![tick; 59], 5), 30, "tick {tick}");
        }
        // The old 2000 ms lifetime refreshes every 3rd tick.
        assert_eq!(refreshes(Duration::from_millis(2000), &[1000; 59], 5), 20);
    }

    #[test]
    fn test_one_tick_at_200ms_refreshes_once_per_second() {
        // 300 ticks of 200 ms = 60 s: one refresh per 5 ticks, never more often than 900 ms.
        assert_eq!(refreshes(ONE_TICK, &[200; 300], 2), 60);
    }
}
