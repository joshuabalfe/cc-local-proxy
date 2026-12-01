//! The one-line request log. Lines hold no headers, bodies or keys, for any route.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Where log lines go. `eprintln!` in the real program; tests collect them.
pub type LogSink = Arc<dyn Fn(&str) + Send + Sync>;

pub fn stderr_sink() -> LogSink {
    Arc::new(|line| eprintln!("{line}"))
}

/// The fields of one request's log line.
pub struct RequestLine<'a> {
    pub time: SystemTime,
    pub method: &'a str,
    /// The request path, with or without a query; the query is dropped.
    pub path: &'a str,
    /// The model as Claude Code sent it, if the body had one.
    pub model: Option<&'a str>,
    /// The provider prefix, or `anthropic`.
    pub route: &'a str,
    /// The response status, or 0 when the client went away before one was chosen.
    pub status: u16,
    pub duration: Duration,
    /// The upstream failed after the response had started.
    pub stream_failed: bool,
}

const MAX_FIELD: usize = 200;

/// Keeps a client-controlled value on one line, so it can't forge log lines.
fn clean(value: &str) -> String {
    let mut out: String = value
        .chars()
        .take(MAX_FIELD)
        .map(|c| {
            if c.is_control() || c.is_whitespace() {
                '_'
            } else {
                c
            }
        })
        .collect();
    if out.is_empty() {
        out.push('-');
    }
    out
}

pub fn format_line(line: &RequestLine) -> String {
    let path = line.path.split('?').next().unwrap_or("");
    // 0 means no status was ever chosen, for example because the client went away first.
    let status = if line.status == 0 {
        "-".to_owned()
    } else {
        line.status.to_string()
    };
    let mut out = format!(
        "{} {} {} model={} route={} status={} {}ms",
        rfc3339_utc(line.time),
        clean(line.method),
        clean(path),
        clean(line.model.unwrap_or("-")),
        clean(line.route),
        status,
        line.duration.as_millis(),
    );
    if line.stream_failed {
        out.push_str(" stream=failed");
    }
    out
}

/// `2026-11-30T12:34:56Z`, without a date crate.
pub fn rfc3339_utc(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    #[test]
    fn timestamps() {
        assert_eq!(rfc3339_utc(at(0)), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_utc(at(951_782_400)), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339_utc(at(1_795_000_000)), "2026-11-18T11:06:40Z");
        assert_eq!(rfc3339_utc(at(1_798_761_599)), "2026-12-31T23:59:59Z");
    }

    fn line() -> RequestLine<'static> {
        RequestLine {
            time: at(0),
            method: "POST",
            path: "/v1/messages?beta=true&secret=1",
            model: Some("bl/qwen3.8-max"),
            route: "bl/",
            status: 200,
            duration: Duration::from_millis(42),
            stream_failed: false,
        }
    }

    #[test]
    fn line_format() {
        assert_eq!(
            format_line(&line()),
            "1970-01-01T00:00:00Z POST /v1/messages model=bl/qwen3.8-max route=bl/ status=200 42ms"
        );
    }

    #[test]
    fn no_model_and_failed_stream() {
        let mut l = line();
        l.model = None;
        l.route = "anthropic";
        l.stream_failed = true;
        assert_eq!(
            format_line(&l),
            "1970-01-01T00:00:00Z POST /v1/messages model=- route=anthropic status=200 42ms stream=failed"
        );
    }

    #[test]
    fn client_controlled_values_stay_on_one_line() {
        let mut l = line();
        l.model = Some("x\nFAKE LINE\r\u{1b}[31m");
        let out = format_line(&l);
        assert_eq!(out.lines().count(), 1);
        assert!(!out.contains('\u{1b}'));
    }

    #[test]
    fn a_request_that_never_got_a_status_logs_a_dash() {
        let mut l = line();
        l.status = 0;
        let out = format_line(&l);
        assert!(out.contains(" status=- "), "{out}");
    }
}
