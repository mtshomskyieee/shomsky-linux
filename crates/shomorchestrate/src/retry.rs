//! Classify failures and compute backoff delays.

use crate::pipeline::RetryCfg;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureClass {
    /// Always retry (timeouts, DNS, 5xx, empty body, quickyn transport).
    Transient,
    /// Ask quickyn whether to retry.
    AskQuickyn,
}

/// Heuristic: timeouts, connection errors, HTTP 408/429/5xx, empty body.
pub fn classify_failure(stderr_or_msg: &str, exit_code: Option<i32>) -> FailureClass {
    let lower = stderr_or_msg.to_ascii_lowercase();
    if lower.trim().is_empty() && exit_code == Some(0) {
        return FailureClass::AskQuickyn;
    }
    let transient_needles = [
        "timeout",
        "timed out",
        "connection refused",
        "connection reset",
        "network is unreachable",
        "temporary failure",
        "could not resolve",
        "name or service not known",
        "dns",
        "http 408",
        "http 429",
        "http 500",
        "http 502",
        "http 503",
        "http 504",
        " 408 ",
        " 429 ",
        " 500 ",
        " 502 ",
        " 503 ",
        " 504 ",
        "empty body",
        "empty response",
        "broken pipe",
        "i/o error",
        "try again",
        "econnreset",
        "econnrefused",
        "etimedout",
    ];
    if transient_needles.iter().any(|n| lower.contains(n)) {
        return FailureClass::Transient;
    }
    // curl exit 28 = timeout, 6 = DNS, 7 = failed to connect
    match exit_code {
        Some(6) | Some(7) | Some(28) | Some(35) | Some(52) | Some(56) => {
            return FailureClass::Transient;
        }
        _ => {}
    }
    FailureClass::AskQuickyn
}

/// Backoff seconds for attempt `attempt` (0-based), capped.
pub fn backoff_secs(cfg: &RetryCfg, attempt: u32) -> u64 {
    let base = cfg.backoff_secs.max(1);
    let shift = attempt.min(16);
    let raw = base.saturating_mul(1u64 << shift);
    raw.min(cfg.backoff_cap_secs.max(base))
}

pub const RETRY_QUESTION: &str =
    "Is this a transient failure worth retrying (network/timeout/temporary)? Answer yes or no.";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timeout_is_transient() {
        assert_eq!(
            classify_failure("curl: (28) Operation timed out", Some(28)),
            FailureClass::Transient
        );
    }

    #[test]
    fn not_found_asks() {
        assert_eq!(
            classify_failure("HTTP 404 Not Found", Some(22)),
            FailureClass::AskQuickyn
        );
    }

    #[test]
    fn backoff_grows() {
        let cfg = RetryCfg {
            tries: 5,
            backoff_secs: 2,
            backoff_cap_secs: 60,
        };
        assert_eq!(backoff_secs(&cfg, 0), 2);
        assert_eq!(backoff_secs(&cfg, 1), 4);
        assert_eq!(backoff_secs(&cfg, 2), 8);
        assert_eq!(backoff_secs(&cfg, 10), 60);
    }
}
