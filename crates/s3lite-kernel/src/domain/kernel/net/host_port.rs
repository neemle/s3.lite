//! `host:port` addresses: splitting (with `[ipv6]:port` brackets) and joining.

use std::fmt;

/// Why an address could not be split into host and port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostPortProblem {
    /// There is no `:port` suffix.
    MissingPort,
    /// An unbracketed host contains a colon (an IPv6 literal without brackets).
    TooManyColons,
    /// A `[` was opened and never closed.
    MissingBracket,
    /// A `[` appears somewhere other than the first position.
    UnexpectedOpenBracket,
    /// A `]` appears somewhere other than directly before the port separator.
    UnexpectedCloseBracket,
}

impl HostPortProblem {
    fn text(self) -> &'static str {
        match self {
            HostPortProblem::MissingPort => "missing port in address",
            HostPortProblem::TooManyColons => "too many colons in address",
            HostPortProblem::MissingBracket => "missing ']' in address",
            HostPortProblem::UnexpectedOpenBracket => "unexpected '[' in address",
            HostPortProblem::UnexpectedCloseBracket => "unexpected ']' in address",
        }
    }
}

/// The error of [`split_host_port`]: the offending address and what is wrong with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostPortError {
    /// The address as given.
    pub addr: String,
    /// What is wrong with it.
    pub problem: HostPortProblem,
}

impl fmt::Display for HostPortError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.addr.is_empty() {
            return f.write_str(self.problem.text()); // the reference leaves out the address part for an empty address
        }
        write!(f, "address {}: {}", self.addr, self.problem.text())
    }
}

impl std::error::Error for HostPortError {}

/// Locates the host of a `[host]:port` address: its text and the offsets before which no `[` and `]` may appear.
fn bracketed_host(address: &str, last_colon: usize) -> Result<(&str, usize, usize), HostPortProblem> {
    let close = address.find(']').ok_or(HostPortProblem::MissingBracket)?;
    if close + 1 == address.len() {
        return Err(HostPortProblem::MissingPort);
    }
    if close + 1 != last_colon {
        // either no colon follows the ']' or the colon after it is not the last one
        let again = address.as_bytes()[close + 1] == b':';
        return Err(if again { HostPortProblem::TooManyColons } else { HostPortProblem::MissingPort });
    }
    Ok((&address[1..close], 1, close + 1))
}

/// Splits `host:port`, `host%zone:port`, `[host]:port` and `[host%zone]:port` into host (without brackets) and port.
/// Neither part is validated beyond the bracket and colon structure: `":80"` yields an empty host.
pub fn split_host_port(address: &str) -> Result<(&str, &str), HostPortError> {
    let fail = |problem| HostPortError { addr: address.to_string(), problem };
    let last_colon = address.rfind(':').ok_or_else(|| fail(HostPortProblem::MissingPort))?;
    let (host, open_from, close_from) = if address.starts_with('[') {
        bracketed_host(address, last_colon).map_err(fail)?
    } else {
        let host = &address[..last_colon];
        if host.contains(':') {
            return Err(fail(HostPortProblem::TooManyColons));
        }
        (host, 0, 0)
    };
    if address[open_from..].contains('[') {
        return Err(fail(HostPortProblem::UnexpectedOpenBracket));
    }
    if address[close_from..].contains(']') {
        return Err(fail(HostPortProblem::UnexpectedCloseBracket));
    }
    Ok((host, &address[last_colon + 1..]))
}

/// Joins host and port into `host:port`; a host that contains a colon (an IPv6 literal) is put in brackets.
pub fn join_host_port(host: &str, port: &str) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}
