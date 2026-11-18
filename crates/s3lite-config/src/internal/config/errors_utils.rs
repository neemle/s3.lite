//! PORT OF go-src/internal/config/errors-utils.go (161 lines)
#![warn(unused_must_use)]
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
    pub fn duplicate(&self) -> Err {
        let u = self;
        Err {
            msg: u.msg.clone(),
            detail: u.detail.clone(),
            action: u.action.clone(),
            hint: u.hint.clone(),
        }
    }

    /// Error returns the error message
    pub fn error(&self) -> String {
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
    pub fn msg(&self, m: &str) -> Err {
        let mut e = self.duplicate();
        e.msg = m.to_string();
        e
    }

    /// Msgf - Replace the current error's message
    /// (Go's `m string, args ...any`: pass the already formatted string, `hasArgs` tells if args were given)
    pub fn msgf(&self, m: impl Into<String>) -> Err {
    let m: String = m.into();
        let mut e = self.duplicate();
        e.msg = m;
        e
    }

    /// Hint - Replace the current error's message
    /// (Go's `m string, args ...any`: pass the already formatted string)
    pub fn hint(&self, m: String) -> Err {
        let mut e = self.duplicate();
        e.hint = m;
        e
    }
}

impl std::fmt::Display for Err {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.error())
    }
}

impl std::error::Error for Err {}

/// ErrFn function wrapper
pub(crate) type ErrFn = Arc<dyn Fn(Option<&anyhow::Error>) -> Err + Send + Sync>;

/// Create a UI error generator, this is needed to simplify
/// the update of the detailed error message in several places
/// in s3.lite code
pub fn new_err_fn(message: &str, action: &str, hint: &str) -> ErrFn {
    let message = message.to_string();
    let action = action.to_string();
    let hint = hint.to_string();
    Arc::new(move |err: Option<&anyhow::Error>| {
        let mut u = Err {
            msg: message.clone(),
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
pub fn error_to_err(err: Option<&anyhow::Error>) -> Err {
    let Some(err) = err else {
        return Err::default();
    };

    // If this is already a Err, do nothing
    if let Some(e) = err.downcast_ref::<Err>() {
        return e.clone();
    }

    // Show a generic message for known golang errors
    if let Some(ioe) = err.downcast_ref::<std::io::Error>() {
        // errors.Is(err, syscall.EADDRINUSE)
        if ioe.kind() == std::io::ErrorKind::AddrInUse {
            return err_port_already_in_use(Some(err)).msg("Specified port is already in use");
        } else if ioe.kind() == std::io::ErrorKind::PermissionDenied {
            // TODO(port): Go requires err.(*net.OpError) here
            return err_port_access(Some(err)).msg("Insufficient permissions to use specified port");
        }
    }

    // Failed to identify what type of error this, return a simple UI error
    Err { msg: err.to_string(), ..Default::default() }
}

/// FmtError converts a fatal error message to a more clear error
/// using some colors
pub fn fmt_error(intro_msg: &str, err: Option<&anyhow::Error>, json_flag: bool) -> String {
    let mut intro_msg = intro_msg.to_string();
    let mut rendered_txt = String::new();
    let ui_err = error_to_err(err);
    // JSON print
    if json_flag {
        // Message text in json should be simple
        if ui_err.detail != "" {
            return format!("{}: {}", ui_err.msg, ui_err.detail);
        }
        return ui_err.msg;
    }
    // Pretty print error message
    intro_msg.push_str(": ");
    if ui_err.msg != "" {
        intro_msg.push_str(&color::bold(&ui_err.msg));
    } else {
        intro_msg.push_str(&color::bold(&err.map(std::string::ToString::to_string).unwrap_or_default()));
    }
    rendered_txt.push_str(&color::red(&intro_msg));
    rendered_txt.push_str("\n");
    // Add action message
    if ui_err.action != "" {
        rendered_txt.push_str("> ");
        rendered_txt.push_str(&color::bg_yellow(&color::black(&ui_err.action)));
        rendered_txt.push_str("\n");
    }
    // Add hint
    if ui_err.hint != "" {
        rendered_txt.push_str(&color::bold("HINT:"));
        rendered_txt.push_str("\n");
        rendered_txt.push_str("  ");
        rendered_txt.push_str(&ui_err.hint);
    }
    rendered_txt
}
