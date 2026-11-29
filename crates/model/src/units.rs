//! Numbers and durations written short, for narrow columns.

use crate::UnixTime;

/// Megabytes as whole gigabytes with a `G`, terabytes with one decimal and a `T`, or, under a
/// gigabyte, megabytes with an `M`.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::gigabytes;
///
/// assert_eq!(gigabytes(512), "512M");
/// assert_eq!(gigabytes(64_000), "62G");
/// assert_eq!(gigabytes(2_000_000), "1.9T");
/// ```
pub fn gigabytes(mb: u64) -> String {
    if mb >= 1_000_000 {
        #[expect(clippy::cast_precision_loss, reason = "megabytes fit in an f64")]
        let tb = mb as f64 / 1_048_576.0;
        format!("{tb:.1}T")
    } else if mb < 1_024 {
        format!("{mb}M")
    } else {
        format!("{}G", mb / 1_024)
    }
}

/// Writes a count as [`thousands`] does, or `–` for none.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::count;
///
/// assert_eq!((count(0), count(1_024)), ("–".to_owned(), "1,024".to_owned()));
/// ```
pub fn count(number: u64) -> String {
    if number == 0 {
        "–".to_owned()
    } else {
        thousands(number)
    }
}

/// Writes `1205` as `1,205`.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::thousands;
///
/// assert_eq!(thousands(1_234_567), "1,234,567");
/// ```
pub fn thousands(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::new();
    for (i, digit) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// Writes a duration in its largest whole unit: `45s`, `12m`, `5h`, `3d`.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::span;
///
/// assert_eq!(span(3_599), "59m");
/// ```
pub fn span(seconds: i64) -> String {
    let seconds = seconds.max(0);
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3_600 => format!("{}m", seconds / 60),
        3_600..86_400 => format!("{}h", seconds / 3_600),
        _ => format!("{}d", seconds / 86_400),
    }
}

/// Writes a span as a person would type it, to the nearest whole unit: in hours under two days, and
/// else in days. A whole number of days reads in days. [`read_span`] reads it back.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::typed_span;
///
/// assert_eq!(typed_span(86_400), "1d");
/// assert_eq!(typed_span(36 * 3_600), "36h");
/// assert_eq!(typed_span(126 * 3_600), "5d");
/// ```
pub fn typed_span(seconds: i64) -> String {
    let nearest = |unit: i64| (seconds + unit / 2) / unit;
    if seconds % 86_400 == 0 || seconds >= 2 * 86_400 {
        format!("{}d", nearest(86_400))
    } else {
        format!("{}h", nearest(3_600))
    }
}

/// Reads a span typed as a count of hours or days, such as `6h` or `3 d`, in seconds.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::read_span;
///
/// assert_eq!(read_span(" 3 d "), Some(259_200));
/// assert_eq!(read_span("6 hours"), None);
/// ```
pub fn read_span(text: &str) -> Option<i64> {
    let text = text.trim();
    let (count, unit) = text.split_at(text.find(|c: char| !c.is_ascii_digit())?);
    let unit = match unit.trim() {
        "h" => 3_600,
        "d" => 86_400,
        _ => return None,
    };
    count.parse::<i64>().ok()?.checked_mul(unit)
}

/// Writes a stretch of time left in whole hours up to two days, then as [`span`] does, so a day
/// reads as `24h` beside `4h` and `8h`.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::horizon;
///
/// assert_eq!(horizon(86_400), "24h");
/// assert_eq!(horizon(3 * 86_400), "3d");
/// ```
pub fn horizon(seconds: i64) -> String {
    match seconds {
        3_600..172_800 => format!("{}h", seconds / 3_600),
        _ => span(seconds),
    }
}

/// Labels for steps of time left that end at `ends`, in seconds, soonest first: `<4h` for a step that
/// ends, and `20h+` for the last, which also takes everything beyond it.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::step_labels;
///
/// assert_eq!(step_labels([28_800, 57_600, 86_400]), ["<8h", "<16h", "16h+"]);
/// assert_eq!(step_labels([86_400]), ["0h+"]);
/// ```
pub fn step_labels(ends: impl IntoIterator<Item = i64>) -> Vec<String> {
    let ends: Vec<i64> = ends.into_iter().collect();
    let mut from = 0;
    let mut labels = Vec::new();
    for (step, end) in ends.iter().enumerate() {
        labels.push(if step + 1 == ends.len() {
            format!("{}h+", from / 3_600)
        } else {
            format!("<{}", horizon(*end))
        });
        from = *end;
    }
    labels
}

/// How long ago `then` was at `now`.
///
/// # Examples
///
/// ```
/// use glurmo_model::UnixTime;
/// use glurmo_model::units::since;
///
/// assert_eq!(since(UnixTime(0), UnixTime(7_200)), "2h");
/// ```
pub fn since(then: UnixTime, now: UnixTime) -> String {
    span(now.0 - then.0)
}

/// Writes a load average in five characters or fewer: `0.06`, `48.6`, `378`.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::load;
///
/// assert_eq!(load(48.62), "48.6");
/// ```
pub fn load(load: f64) -> String {
    if load < 10.0 {
        format!("{load:.2}")
    } else if load < 100.0 {
        format!("{load:.1}")
    } else {
        format!("{load:.0}")
    }
}

/// `part` as a whole percentage of `whole`, or 0 when `whole` is 0.
///
/// # Examples
///
/// ```
/// use glurmo_model::units::percent;
///
/// assert_eq!(percent(1, 3), 33);
/// assert_eq!(percent(1, 0), 0);
/// ```
pub fn percent(part: u64, whole: u64) -> u64 {
    (part * 100).checked_div(whole).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_read_back_as_written() {
        assert_eq!(read_span("6h"), Some(21_600));
        assert_eq!(read_span("90d").map(typed_span).as_deref(), Some("90d"));
        assert_eq!(read_span("36h").map(typed_span).as_deref(), Some("36h"));
        assert_eq!(read_span("48h").map(typed_span).as_deref(), Some("2d"));
    }

    #[test]
    fn zoomed_spans_read_in_days_from_two_days() {
        let hours = |hours: f64| {
            #[expect(clippy::cast_possible_truncation, reason = "a test's few hours")]
            let seconds = (hours * 3_600.0) as i64;
            typed_span(seconds)
        };
        assert_eq!(hours(5.6), "6h");
        assert_eq!(hours(47.4), "47h");
        assert_eq!(hours(126.2), "5d");
        assert_eq!(hours(847.0), "35d");
    }

    #[test]
    fn spans_need_a_count_and_a_unit_that_fit() {
        for text in ["", "6", "h", "6m", "6 hours", "-6h", "99999999999999999d"] {
            assert_eq!(read_span(text), None, "{text:?}");
        }
    }

    #[test]
    fn numbers_and_spans_read_short() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(1_205), "1,205");
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(span(-5), "0s");
        assert_eq!(span(59), "59s");
        assert_eq!(span(3_599), "59m");
        assert_eq!(span(90_000), "1d");
        assert_eq!(load(0.061), "0.06");
        assert_eq!(load(48.62), "48.6");
        assert_eq!(load(377.6), "378");
        assert_eq!(percent(1, 3), 33);
        assert_eq!(percent(1, 0), 0);
    }

    #[test]
    fn memory_under_a_gigabyte_reads_in_megabytes() {
        assert_eq!(gigabytes(0), "0M");
        assert_eq!(gigabytes(512), "512M");
        assert_eq!(gigabytes(1_023), "1023M");
        assert_eq!(gigabytes(1_024), "1G");
    }
}
