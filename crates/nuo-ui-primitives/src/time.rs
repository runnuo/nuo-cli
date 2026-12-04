//! Wall-clock rendering: one rule, carried as a **value**.
//!
//! Every timestamp the client paints goes through a [`TimeFormat`], and every
//! `TimeFormat` is handed to the painter by its caller. Nothing here reads the
//! process environment on its own.
//!
//! That is not stylistic. `TimeZone::system()` called from inside a renderer
//! makes a painted frame a function of the environment it was painted in, and
//! the scene gallery — whose entire value is byte-identical output on every
//! machine (`[INV-TUI-PREVIEW-03]`) — silently recorded the build machine's UTC
//! offset into checked-in snapshots, so the gate failed for anyone standing in a
//! different zone. A renderer must be a pure function of its props; the zone is
//! a prop.
//!
//! The zone is therefore resolved **once per client**, at the boundary that owns
//! the environment (`App::time_format`), and pinned explicitly by the gallery and
//! the test harness.

use jiff::Timestamp;
use jiff::tz::TimeZone;

/// How a timestamp is projected onto a wall clock.
///
/// Cheap to clone (a `jiff` time zone is an interned handle), so a caller may
/// hold one and lend `&TimeFormat` to every painter in a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimeFormat {
    zone: TimeZone,
}

impl TimeFormat {
    /// The user's own zone.
    ///
    /// Called exactly once, where the client is constructed. A renderer asking
    /// for this is a renderer that has stopped being a pure function of its
    /// props — the defect this type exists to make unrepresentable.
    pub fn local() -> Self {
        Self {
            zone: TimeZone::system(),
        }
    }

    /// UTC: the zone-free zone.
    ///
    /// The gallery's pin and the fixtures' rule. A snapshot that shows a
    /// wall-clock must show *some* zone's clock, and "none" is the only choice
    /// that reproduces on every machine.
    pub fn utc() -> Self {
        Self {
            zone: TimeZone::UTC,
        }
    }

    /// An explicit zone, for fixtures that assert a specific offset.
    pub fn in_zone(zone: TimeZone) -> Self {
        Self { zone }
    }

    /// The zone this format projects into.
    pub fn zone(&self) -> &TimeZone {
        &self.zone
    }

    /// `HH:MM` for an epoch-millisecond stamp.
    ///
    /// An unrepresentable stamp renders `--:--` rather than an invented time.
    pub fn label(&self, epoch_ms: u64) -> String {
        i64::try_from(epoch_ms)
            .ok()
            .and_then(|ms| Timestamp::from_millisecond(ms).ok())
            .map(|ts| {
                ts.to_zoned_datetime(self.zone.clone())
                    .strftime("%H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "--:--".to_string())
    }

    /// [`Self::label`] for an optional stamp: `None` renders nothing.
    ///
    /// A missing stamp must not be rendered as *some* time: the Unix epoch is a
    /// real wall clock, so defaulting an absent stamp to `0` painted a
    /// fabricated time next to the user's own queued message. Time is either
    /// known or it is not shown.
    pub fn optional_label(&self, epoch_ms: Option<u64>) -> Option<String> {
        epoch_ms.map(|ms| self.label(ms))
    }

    /// `YYYY-MM-DD HH:MM` for an epoch-**second** stamp.
    ///
    /// The session-info view's form: a precise creation / last-active instant is
    /// more useful there than the picker's compact relative phrase.
    pub fn date_time(&self, epoch_secs: u64) -> String {
        i64::try_from(epoch_secs)
            .ok()
            .and_then(|secs| Timestamp::from_second(secs).ok())
            .map(|ts| {
                ts.to_zoned_datetime(self.zone.clone())
                    .strftime("%Y-%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "--".to_string())
    }

    /// `YYYY-MM-DD HH:MM:SS` for an epoch-millisecond stamp.
    ///
    /// The operator-facing absolute form (`nuo status`'s runtime diagnostics):
    /// seconds matter when reading a sequence of process events.
    pub fn date_time_seconds(&self, epoch_ms: u64) -> String {
        i64::try_from(epoch_ms)
            .ok()
            .and_then(|ms| Timestamp::from_millisecond(ms).ok())
            .map(|ts| {
                ts.to_zoned_datetime(self.zone.clone())
                    .strftime("%Y-%m-%d %H:%M:%S")
                    .to_string()
            })
            .unwrap_or_else(|| "--".to_string())
    }

    /// `MM-DD HH:MM` for an epoch-millisecond stamp.
    ///
    /// The usage ledger's form: the day is already the row's bucket, so the date
    /// only needs to disambiguate within a window and the time carries the rest.
    pub fn month_day_time(&self, epoch_ms: u64) -> String {
        i64::try_from(epoch_ms)
            .ok()
            .and_then(|ms| Timestamp::from_millisecond(ms).ok())
            .map(|ts| {
                ts.to_zoned_datetime(self.zone.clone())
                    .strftime("%m-%d %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "--:--".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPOCH_MS: u64 = 1_700_000_000_123;

    #[test]
    fn label_returns_hour_and_minute() {
        let label = TimeFormat::utc().label(EPOCH_MS);
        assert_eq!(label.len(), 5);
        assert_eq!(label.as_bytes()[2], b':');
    }

    /// The same instant in two zones is two different wall clocks, and the
    /// **caller** decides which one is painted — not the process environment.
    #[test]
    fn the_zone_is_an_input_not_an_ambient_read() {
        let utc = TimeFormat::utc();
        let shanghai = TimeFormat::in_zone(TimeZone::get("Asia/Shanghai").expect("zone"));
        assert_eq!(utc.label(EPOCH_MS), "22:13");
        assert_eq!(shanghai.label(EPOCH_MS), "06:13");
    }

    #[test]
    fn an_unrepresentable_stamp_renders_no_time() {
        let format = TimeFormat::utc();
        // `i64::try_from(u64::MAX)` fails: the stamp cannot be a moment.
        assert_eq!(format.label(u64::MAX), "--:--");
        assert_eq!(format.date_time(u64::MAX), "--");
        assert_eq!(format.month_day_time(u64::MAX), "--:--");
    }

    #[test]
    fn an_absent_stamp_renders_nothing() {
        assert_eq!(TimeFormat::utc().optional_label(None), None);
        assert_eq!(
            TimeFormat::utc().optional_label(Some(EPOCH_MS)).as_deref(),
            Some("22:13")
        );
    }

    #[test]
    fn the_long_forms_carry_their_documented_fields() {
        let format = TimeFormat::utc();
        assert_eq!(format.date_time(1_700_000_000), "2023-11-14 22:13");
        assert_eq!(format.month_day_time(EPOCH_MS), "11-14 22:13");
    }
}
