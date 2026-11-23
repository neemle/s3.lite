use crate::domain::kernel::net::host_port::*;
use crate::domain::kernel::net::host_port::{join_host_port, split_host_port};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::LazyLock;
use std::fmt;
use std::collections::HashMap;
use crate::domain::kernel::net::parse_url::parse_url;
use crate::domain::kernel::net::constants::FALLBACK_NETWORK_DOWN_ERRORS;
use crate::domain::kernel::net::url::URL;

/// ParseHTTPURL - parses a string into HTTP URL, string is expected to be of form http:// or https://
pub fn parse_httpurl(text: &str) -> Result<URL> {
    let url = parse_url(text)?;
    match url.scheme.as_str() {
        "http" | "https" => {}
        _ => return Err(anyhow!("unexpected scheme found {}", url.scheme)),
    }
    Ok(url)
}

/// IsNetworkError / IsHostDown helpers ----------------------------------------------------------------

pub(super) fn io_error_of<'a>(cause: &'a (dyn std::error::Error + 'static)) -> Option<&'a std::io::Error> {
    s3lite_errkit::find::<_, std::io::Error>(cause)
}

pub(super) fn err_chain(err: &Error) -> Vec<String> {
    err.chain().map(std::string::ToString::to_string).collect()
}

pub(super) fn contains_any(err: &Error, needles: &[&str]) -> bool {
    for cause in err_chain(err) {
        let lowered = cause.to_lowercase();
        for n in needles {
            if lowered.contains(n) {
                return true;
            }
        }
    }
    false
}

/// IsConnRefusedErr - returns true if error is connection refused.
pub fn is_conn_refused_err(err: &Error) -> bool {
    for cause in err.chain() {
        if let Some(error) = io_error_of(cause)
            && (error.kind() == std::io::ErrorKind::ConnectionRefused
                || matches!(error.raw_os_error(), Some(111 | 10061 | 61)))
            {
                return true;
            }
    }
    contains_any(err, &["connection refused", "actively refused"])
}

/// IsConnResetErr - returns true if error is connection reset.
pub fn is_conn_reset_err(err: &Error) -> bool {
    for cause in err.chain() {
        if let Some(error) = io_error_of(cause)
            && (error.kind() == std::io::ErrorKind::ConnectionReset
                || matches!(error.raw_os_error(), Some(104 | 10054 | 54)))
            {
                return true;
            }
    }
    contains_any(err, &["connection reset by peer", "forcibly closed by the remote host"])
}

pub(super) fn is_timeout_err(err: &Error) -> bool {
    // (io TimedOut and reqwest timeouts are decided earlier, in causeNetworkVerdict)
    if err.chain().any(|cause| s3lite_errkit::find::<_, tokio::time::error::Elapsed>(&cause).is_some()) {
        return true;
    }
    contains_any(
        err,
        &["deadline exceeded", "i/o timeout", "timed out", "tls handshake timeout"],
    )
}

pub(super) fn is_canceled_err(err: &Error) -> bool {
    contains_any(err, &["context canceled", "operation canceled", "request canceled"])
}

/// IsNetworkOrHostDown - if there was a network error or if the host is down.
/// expectTimeouts indicates that *context* timeouts are expected and does not
/// indicate a downed host. Other timeouts still indicate a downed host.
pub fn is_network_or_host_down(err: &Error, expect_timeouts: bool) -> bool {
    if is_canceled_err(err) {
        return false;
    }
    // We need to figure if the error either a timeout or a non-temporary error.
    for cause in err.chain() {
        if let Some(verdict) = cause_network_verdict(cause, expect_timeouts) {
            return verdict;
        }
    }
    // A context deadline exceeded, when timeouts are expected, is not a downed host.
    if is_timeout_err(err) {
        // "i/o timeout" and TLS handshake timeouts indicate network trouble;
        // pure context deadlines are expected timeouts.
        if contains_any(err, &["i/o timeout", "tls handshake timeout", "connection timed out"]) {
            return true;
        }
        return !expect_timeouts;
    }
    // Fallback to other mechanisms.
    contains_any(err, FALLBACK_NETWORK_DOWN_ERRORS)
}

/// causeNetworkVerdict - Some(is host down) when one error of the chain decides it, None to keep looking.
fn cause_network_verdict(cause: &(dyn std::error::Error + 'static), expect_timeouts: bool) -> Option<bool> {
    if let Some(error) = io_error_of(cause) {
        use std::io::ErrorKind as K;
        match error.kind() {
            K::ConnectionRefused
            | K::ConnectionReset
            | K::ConnectionAborted
            | K::NotConnected
            | K::AddrNotAvailable
            | K::BrokenPipe
            | K::HostUnreachable
            | K::NetworkUnreachable
            | K::NetworkDown => return Some(true),
            K::TimedOut => return Some(!expect_timeouts),
            _ => {}
        }
    }
    let error = s3lite_errkit::find::<_, reqwest::Error>(&cause)?;
    if error.is_connect() {
        return Some(true);
    }
    if error.is_timeout() {
        return Some(!expect_timeouts);
    }
    None
}

// path.Clean: purely lexical shortest equivalent path.
pub(super) fn path_clean(path: &str) -> String {
    let rooted = path.starts_with('/');
    let mut out: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(last) = out.last()
                    && *last != ".." {
                        out.pop();
                        continue;
                    }
                if !rooted {
                    out.push("..");
                }
            }
            segment => out.push(segment),
        }
    }
    let joined = out.join("/");
    if rooted {
        format!("/{}", joined)
    } else if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    }
}
