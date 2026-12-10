//! 时间格式化（纯函数）。
//!
//! 不引入 `chrono` / `time`：只需要「Unix 秒 → RFC 3339 UTC 整秒」一种格式，
//! 用 Howard Hinnant 的 civil-from-days 算法实现。

use std::time::{SystemTime, UNIX_EPOCH};

/// 把 Unix 秒数格式化成 `YYYY-MM-DDTHH:MM:SSZ`（UTC，整秒）。
///
/// 负数（1970 年之前）也能正确处理。
pub fn format_unix_secs_rfc3339(secs: i64) -> String {
    let (year, month, day, hour, minute, second) = civil_from_unix_secs(secs);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// 把 Unix 秒数格式化成 `YYYYMMDDTHHMMSSZ`（备份文件名用）。
pub fn format_unix_secs_compact(secs: i64) -> String {
    let (year, month, day, hour, minute, second) = civil_from_unix_secs(secs);
    format!("{year:04}{month:02}{day:02}T{hour:02}{minute:02}{second:02}Z")
}

/// 把 [`SystemTime`] 格式化成 RFC 3339 UTC 整秒字符串。
pub fn system_time_to_rfc3339(time: SystemTime) -> String {
    format_unix_secs_rfc3339(unix_secs(time))
}

/// [`SystemTime`] → Unix 秒（1970 年之前为负）。
pub fn unix_secs(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(delta) => delta.as_secs() as i64,
        Err(err) => -(err.duration().as_secs() as i64),
    }
}

fn civil_from_unix_secs(secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = secs.div_euclid(86_400);
    let secs_of_day = secs.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = (secs_of_day / 3_600) as u32;
    let minute = ((secs_of_day % 3_600) / 60) as u32;
    let second = (secs_of_day % 60) as u32;
    (year, month, day, hour, minute, second)
}

/// days since 1970-01-01 → (year, month, day)。
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    // 1970-01-01 相对 0000-03-01 的天数偏移。
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64; // [0, 146096]
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365; // [0, 399]
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); // [0, 365]
    let mp = (5 * doy + 2) / 153; // [0, 11]
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32; // [1, 31]
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32; // [1, 12]
    (if month <= 2 { year + 1 } else { year }, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn epoch_and_known_values() {
        assert_eq!(format_unix_secs_rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(
            format_unix_secs_rfc3339(946_684_800),
            "2000-01-01T00:00:00Z"
        );
        assert_eq!(
            format_unix_secs_rfc3339(1_234_567_890),
            "2009-02-13T23:31:30Z"
        );
        // 闰年 2 月 29 日
        assert_eq!(
            format_unix_secs_rfc3339(1_709_208_000),
            "2024-02-29T12:00:00Z"
        );
        // 2026-12-07T00:00:00Z
        assert_eq!(
            format_unix_secs_rfc3339(1_796_601_600),
            "2026-12-07T00:00:00Z"
        );
    }

    #[test]
    fn negative_and_boundaries() {
        assert_eq!(format_unix_secs_rfc3339(-1), "1969-12-31T23:59:59Z");
        assert_eq!(format_unix_secs_rfc3339(-86_400), "1969-12-31T00:00:00Z");
        assert_eq!(format_unix_secs_rfc3339(86_399), "1970-01-01T23:59:59Z");
        assert_eq!(format_unix_secs_rfc3339(86_400), "1970-01-02T00:00:00Z");
    }

    #[test]
    fn compact_form() {
        assert_eq!(format_unix_secs_compact(1_796_601_600), "20261207T000000Z");
    }

    #[test]
    fn system_time_round_trip() {
        let t = UNIX_EPOCH + Duration::from_secs(1_796_601_600);
        assert_eq!(system_time_to_rfc3339(t), "2026-12-07T00:00:00Z");
        assert_eq!(unix_secs(UNIX_EPOCH), 0);
        assert_eq!(unix_secs(UNIX_EPOCH - Duration::from_secs(5)), -5);
    }

    #[test]
    fn every_day_of_a_year_is_consistent() {
        // 逐日递增：日期必须单调且不重复（防止 civil_from_days 写错）。
        let mut seen = std::collections::HashSet::new();
        for day in 0..400 {
            let secs = 1_767_225_600 + day * 86_400; // 2026-01-01 起
            let text = format_unix_secs_rfc3339(secs);
            assert!(seen.insert(text), "第 {day} 天重复");
        }
    }
}
