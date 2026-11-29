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
