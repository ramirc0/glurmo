//! Times as the system's time zone reads them.

use glurmo_model::UnixTime;
use jiff::Timestamp;
use jiff::tz::TimeZone;

/// `at` in the system's time zone, as `Sat 14 Nov 14:05:09`.
pub fn clock(at: UnixTime) -> String {
    Timestamp::from_second(at.0).map_or_else(
        |_| String::new(),
        |time| {
            time.to_zoned_datetime(TimeZone::system())
                .strftime("%a %-d %b %H:%M:%S")
                .to_string()
        },
    )
}
