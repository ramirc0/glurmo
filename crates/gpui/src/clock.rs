//! Times as the system's time zone reads them.

use glurmo_model::UnixTime;
use jiff::Timestamp;
use jiff::tz::TimeZone;

/// `at` in the system's time zone, as `Sat 14 Nov 14:05:09`.
pub fn clock(at: UnixTime) -> String {
    local(at, "%a %-d %b %H:%M:%S")
}

/// `at` in the system's time zone, written as the `strftime` `format` says.
pub fn local(at: UnixTime, format: &str) -> String {
    Timestamp::from_second(at.0).map_or_else(
        |_| String::new(),
        |time| {
            time.to_zoned_datetime(TimeZone::system())
                .strftime(format)
                .to_string()
        },
    )
}

/// How far east of UTC the system's time zone is at `at`, in seconds.
pub fn offset_s(at: UnixTime) -> i64 {
    Timestamp::from_second(at.0).map_or(0, |time| {
        i64::from(TimeZone::system().to_offset(time).seconds())
    })
}

/// The moment `text` names: seconds since the epoch, a time with its offset such as
/// `2026-11-14T22:50:00Z`, or a date and time in the system's time zone such as `2026-11-14 17:50`.
pub fn read(text: &str) -> Option<f64> {
    if let Ok(seconds) = text.parse::<f64>() {
        return Some(seconds).filter(|seconds| seconds.is_finite());
    }
    let time = text.parse::<Timestamp>().ok().or_else(|| {
        let civil = text.parse::<jiff::civil::DateTime>().ok()?;
        TimeZone::system().to_timestamp(civil).ok()
    })?;
    #[expect(
        clippy::cast_precision_loss,
        reason = "seconds since 1970 fit in an f64"
    )]
    Some(time.as_second() as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_moment_reads_as_seconds_or_a_time() {
        assert_eq!(read("1794696400"), Some(1_794_696_400.0));
        assert_eq!(read("2026-11-14T22:50:00Z"), Some(1_794_696_600.0));
        let local = read("2026-11-14 22:50").expect("a local time");
        let offset = offset_s(UnixTime(1_794_696_600));
        #[expect(clippy::cast_precision_loss, reason = "an offset in seconds")]
        let offset = offset as f64;
        assert_eq!(local, 1_794_696_600.0 - offset);
        assert_eq!(read("tomorrow"), None);
        assert_eq!(read("NaN"), None);
    }
}
