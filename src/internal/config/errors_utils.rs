//! PORT OF go-src/internal/config/errors-utils.go (161 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::color;

/// Err is a structure which contains all information
/// to print a fatal error message in json or pretty mode
/// Err implements error so we can use it anywhere
#[derive(Debug, Clone, Default)]
pub struct Err {
    pub msg: String,
    pub detail: String,
    pub action: String,
    pub hint: String,
}

impl Err {
    /// Clone returns a new Err struct with the same information
    pub fn Clone(&self) -> Err {
        let u = self;
        Err {
            msg: u.msg.clone(),
            detail: u.detail.clone(),
            action: u.action.clone(),
            hint: u.hint.clone(),
        }
    }

    /// Error returns the error message
    pub fn Error(&self) -> String {
        let u = self;
        if u.detail == "" {
            if u.msg != "" {
                return u.msg.clone();
            }
            return "<nil>".to_string();
        }
        u.detail.clone()
    }

    /// Msg - Replace the current error's message
    pub fn Msg(&self, m: &str) -> Err {
        let mut e = self.Clone();
        e.msg = m.to_string();
        e
    }

    /// Msgf - Replace the current error's message
    /// (Go's `m string, args ...any`: pass the already formatted string, `hasArgs` tells if args were given)
    pub fn Msgf(&self, m: impl Into<String>) -> Err {
    let m: String = m.into();
        let mut e = self.Clone();
        e.msg = m;
        e
    }

    /// Hint - Replace the current error's message
    /// (Go's `m string, args ...any`: pass the already formatted string)
    pub fn Hint(&self, m: String) -> Err {
        let mut e = self.Clone();
        e.hint = m;
        e
    }
}

impl std::fmt::Display for Err {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.Error())
    }
}

impl std::error::Error for Err {}

/// ErrFn function wrapper
pub type ErrFn = Arc<dyn Fn(Option<&anyhow::Error>) -> Err + Send + Sync>;

/// Create a UI error generator, this is needed to simplify
/// the update of the detailed error message in several places
/// in s3.lite code
pub fn newErrFn(msg: &str, action: &str, hint: &str) -> ErrFn {
    let msg = msg.to_string();
    let action = action.to_string();
    let hint = hint.to_string();
    Arc::new(move |err: Option<&anyhow::Error>| {
        let mut u = Err {
            msg: msg.clone(),
            action: action.clone(),
            hint: hint.clone(),
            detail: String::new(),
        };
        if let Some(err) = err {
            u.detail = err.to_string();
        }
        u
    })
}

/// ErrorToErr inspects the passed error and transforms it
/// to the appropriate UI error.
pub fn ErrorToErr(err: Option<&anyhow::Error>) -> Err {
    let err = match err {
        None => return Err::default(),
        Some(e) => e,
    };

    // If this is already a Err, do nothing
    if let Some(e) = err.downcast_ref::<Err>() {
        return e.clone();
    }

    // Show a generic message for known golang errors
    if let Some(ioe) = err.downcast_ref::<std::io::Error>() {
        // errors.Is(err, syscall.EADDRINUSE)
        if ioe.kind() == std::io::ErrorKind::AddrInUse {
            return ErrPortAlreadyInUse(Some(err)).Msg("Specified port is already in use");
        } else if ioe.kind() == std::io::ErrorKind::PermissionDenied {
            // TODO(port): Go requires err.(*net.OpError) here
            return ErrPortAccess(Some(err)).Msg("Insufficient permissions to use specified port");
        }
    }

    // Failed to identify what type of error this, return a simple UI error
    Err { msg: err.to_string(), ..Default::default() }
}

/// FmtError converts a fatal error message to a more clear error
/// using some colors
pub fn FmtError(introMsg: &str, err: Option<&anyhow::Error>, jsonFlag: bool) -> String {
    let mut introMsg = introMsg.to_string();
    let mut renderedTxt = String::new();
    let uiErr = ErrorToErr(err);
    // JSON print
    if jsonFlag {
        // Message text in json should be simple
        if uiErr.detail != "" {
            return format!("{}: {}", uiErr.msg, uiErr.detail);
        }
        return uiErr.msg;
    }
    // Pretty print error message
    introMsg.push_str(": ");
    if uiErr.msg != "" {
        introMsg.push_str(&color::Bold(&uiErr.msg));
    } else {
        introMsg.push_str(&color::Bold(&err.map(|e| e.to_string()).unwrap_or_default()));
    }
    renderedTxt.push_str(&color::Red(&introMsg));
    renderedTxt.push_str("\n");
    // Add action message
    if uiErr.action != "" {
        renderedTxt.push_str("> ");
        renderedTxt.push_str(&color::BgYellow(&color::Black(&uiErr.action)));
        renderedTxt.push_str("\n");
    }
    // Add hint
    if uiErr.hint != "" {
        renderedTxt.push_str(&color::Bold("HINT:"));
        renderedTxt.push_str("\n");
        renderedTxt.push_str("  ");
        renderedTxt.push_str(&uiErr.hint);
    }
    renderedTxt
}
