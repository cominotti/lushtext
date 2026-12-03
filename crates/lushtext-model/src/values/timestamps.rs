// SPDX-License-Identifier: GPL-3.0-or-later

//! Zero-cost epoch and monotonic timestamp wrappers preventing cross-clock unit mixups.

use core::fmt;
use core::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use super::units::Micros;

/// UNIX epoch timestamp in whole seconds (`#[repr(transparent)]` over `u64`).
#[repr(transparent)]
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct UnixSecs(u64);

const _: () = assert!(core::mem::size_of::<UnixSecs>() == core::mem::size_of::<u64>());

impl UnixSecs {
    /// UNIX epoch origin (`0` seconds).
    pub const ZERO: Self = Self(0);

    /// Wrap a raw second count since `UNIX_EPOCH`.
    #[must_use]
    pub const fn new(secs: u64) -> Self {
        Self(secs)
    }

    /// Capture the current system wall-clock time floored to whole seconds.
    #[must_use]
    pub fn now() -> Self {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(Self::ZERO, |d| Self(d.as_secs()))
    }

    /// Convert a `SystemTime` into `UnixSecs`, clamping pre-epoch values to zero.
    #[must_use]
    pub fn from_system_time(time: SystemTime) -> Self {
        time.duration_since(UNIX_EPOCH)
            .map_or(Self::ZERO, |d| Self(d.as_secs()))
    }

    /// Return the underlying raw second count.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Convert to a `std::time::Duration` since `UNIX_EPOCH`.
    #[must_use]
    pub const fn as_duration_since_epoch(self) -> Duration {
        Duration::from_secs(self.0)
    }

    /// Add seconds, saturating on overflow.
    #[must_use]
    pub const fn saturating_add_secs(self, secs: u64) -> Self {
        Self(self.0.saturating_add(secs))
    }

    /// Subtract seconds, saturating at `0`.
    #[must_use]
    pub const fn saturating_sub_secs(self, secs: u64) -> Self {
        Self(self.0.saturating_sub(secs))
    }

    /// Return the elapsed duration when `later >= self`.
    #[must_use]
    pub const fn checked_elapsed(self, later: Self) -> Option<Duration> {
        match later.0.checked_sub(self.0) {
            Some(secs) => Some(Duration::from_secs(secs)),
            None => None,
        }
    }
}

impl From<u64> for UnixSecs {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl fmt::Display for UnixSecs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// UNIX epoch timestamp in milliseconds (`#[repr(transparent)]` over `u64`).
#[repr(transparent)]
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct UnixMillis(u64);

const _: () = assert!(core::mem::size_of::<UnixMillis>() == core::mem::size_of::<u64>());

impl UnixMillis {
    /// UNIX epoch origin (`0` milliseconds).
    pub const ZERO: Self = Self(0);

    /// Wrap a raw millisecond count since `UNIX_EPOCH`.
    #[must_use]
    pub const fn new(millis: u64) -> Self {
        Self(millis)
    }

    /// Capture the current system wall-clock time floored to milliseconds.
    #[must_use]
    pub fn now() -> Self {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(Self::ZERO, |d| {
                Self(u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
            })
    }

    /// Return the underlying raw millisecond count.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }

    /// Floor down to whole [`UnixSecs`].
    #[must_use]
    pub const fn to_unix_secs_floor(self) -> UnixSecs {
        UnixSecs::new(self.0 / 1_000)
    }

    /// Convert to a `Duration` since `UNIX_EPOCH`.
    #[must_use]
    pub const fn as_duration_since_epoch(self) -> Duration {
        Duration::from_millis(self.0)
    }

    /// Return the elapsed duration when `later >= self`.
    #[must_use]
    pub const fn checked_elapsed(self, later: Self) -> Option<Duration> {
        match later.0.checked_sub(self.0) {
            Some(millis) => Some(Duration::from_millis(millis)),
            None => None,
        }
    }
}

impl From<u64> for UnixMillis {
    fn from(value: u64) -> Self {
        Self(value)
    }
}

impl fmt::Display for UnixMillis {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// Monotonic GLib/UI clock instant in microseconds (`#[repr(transparent)]` over `i64`).
#[repr(transparent)]
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
)]
#[serde(transparent)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct MonotonicMicros(i64);

const _: () = assert!(core::mem::size_of::<MonotonicMicros>() == core::mem::size_of::<i64>());

impl MonotonicMicros {
    /// Zero monotonic timestamp (`0` microseconds).
    pub const ZERO: Self = Self(0);

    /// Wrap a raw signed monotonic microsecond timestamp (e.g. `glib::monotonic_time()`).
    #[must_use]
    pub const fn new(micros: i64) -> Self {
        Self(micros)
    }

    /// Return the underlying signed microsecond timestamp.
    #[must_use]
    pub const fn get(self) -> i64 {
        self.0
    }

    /// Add `delta`, saturating at `i64::MAX`.
    #[must_use]
    pub const fn saturating_add(self, delta: Micros) -> Self {
        let sum = (self.0 as i128).saturating_add(delta.as_us() as i128);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "clamped to <= i64::MAX above and delta >= 0"
        )]
        let clamped = if sum > i64::MAX as i128 {
            i64::MAX
        } else {
            sum as i64
        };
        Self(clamped)
    }

    /// Return elapsed [`Micros`] from `self` to `later` if `later >= self` without overflow.
    #[must_use]
    pub const fn checked_elapsed(self, later: Self) -> Option<Micros> {
        match later.0.checked_sub(self.0) {
            Some(diff) if diff >= 0 => Some(Micros::from_us(diff.cast_unsigned())),
            _ => None,
        }
    }

    /// Return non-negative elapsed [`Micros`] from `self` to `later`, clamping negative/overflow differences.
    #[must_use]
    pub const fn saturating_elapsed(self, later: Self) -> Micros {
        if later.0 <= self.0 {
            return Micros::ZERO;
        }
        Micros::from_us(later.0.abs_diff(self.0))
    }
}

impl From<i64> for MonotonicMicros {
    fn from(value: i64) -> Self {
        Self(value)
    }
}

impl fmt::Display for MonotonicMicros {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// Subsecond modification timestamp captured from a single filesystem metadata read.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    Hash,
    Ord,
    PartialEq,
    PartialOrd,
    serde::Deserialize,
    serde::Serialize,
)]
#[cfg_attr(kani, derive(kani::Arbitrary))]
pub struct FileTimestamp {
    /// Whole seconds since the Unix epoch.
    pub secs: UnixSecs,
    /// Subsecond nanoseconds in `0..1_000_000_000`.
    pub nanos: u32,
}

impl FileTimestamp {
    /// Unix epoch timestamp (`0s, 0ns`).
    pub const ZERO: Self = Self {
        secs: UnixSecs::ZERO,
        nanos: 0,
    };

    /// Construct a timestamp from Unix seconds and subsecond nanoseconds.
    #[must_use]
    pub const fn new(secs: UnixSecs, nanos: u32) -> Self {
        Self { secs, nanos }
    }

    /// Convert a [`std::time::SystemTime`] when it is at or after the Unix epoch.
    #[must_use]
    pub fn from_system_time(time: std::time::SystemTime) -> Option<Self> {
        let duration = time.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(Self {
            secs: UnixSecs::new(duration.as_secs()),
            nanos: duration.subsec_nanos(),
        })
    }

    /// Construct from total nanoseconds since the Unix epoch when representable.
    #[must_use]
    pub const fn from_unix_nanos(nanos: u128) -> Option<Self> {
        let whole_secs = nanos / 1_000_000_000;
        if whole_secs > u64::MAX as u128 {
            return None;
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "whole_secs is bounded above by u64::MAX"
        )]
        let secs = whole_secs as u64;
        Some(Self {
            secs: UnixSecs::new(secs),
            nanos: (nanos % 1_000_000_000) as u32,
        })
    }

    /// Total nanoseconds since the Unix epoch.
    #[must_use]
    pub const fn as_unix_nanos(self) -> u128 {
        (self.secs.get() as u128) * 1_000_000_000 + (self.nanos as u128)
    }

    /// Whole seconds since the Unix epoch.
    #[must_use]
    pub const fn secs(self) -> UnixSecs {
        self.secs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps_checked_elapsed_and_conversions_work() {
        let t0 = UnixSecs::new(100);
        let t1 = UnixSecs::new(145);
        assert_eq!(t0.checked_elapsed(t1), Some(Duration::from_secs(45)));
        assert_eq!(t1.checked_elapsed(t0), None);

        let ms = UnixMillis::new(42_500);
        assert_eq!(ms.to_unix_secs_floor(), UnixSecs::new(42));
        assert_eq!(
            UnixMillis::new(1_000).checked_elapsed(UnixMillis::new(1_250)),
            Some(Duration::from_millis(250))
        );

        let m0 = MonotonicMicros::new(-50);
        let m1 = MonotonicMicros::new(200);
        assert_eq!(m0.checked_elapsed(m1), Some(Micros::from_us(250)));
        assert_eq!(m1.checked_elapsed(m0), None);
        assert_eq!(m1.saturating_elapsed(m0), Micros::ZERO);
        assert_eq!(
            MonotonicMicros::new(-10).saturating_add(Micros::from_us((i64::MAX as u64) + 10)),
            MonotonicMicros::new(i64::MAX)
        );
        assert_eq!(
            MonotonicMicros::new(i64::MIN).saturating_add(Micros::from_us(u64::MAX)),
            MonotonicMicros::new(i64::MAX)
        );
        assert_eq!(serde_json::to_string(&UnixSecs::new(7)).expect("json"), "7");
    }
}
