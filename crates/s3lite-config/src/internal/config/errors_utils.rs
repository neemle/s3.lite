//! PORT OF go-src/internal/config/errors-utils.go (161 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::config::config::error;
use crate::internal::config::errors::{err_port_access, err_port_already_in_use};
use std::sync::Arc;
use base64::Engine as _;
use rustls::pki_types::pem::PemObject as _;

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
        let config_error = self;
        Err {
            msg: config_error.msg.clone(),
            detail: config_error.detail.clone(),
            action: config_error.action.clone(),
            hint: config_error.hint.clone(),
        }
    }

    /// Error returns the error message
    pub fn error(&self) -> String {
        let config_error = self;
        if config_error.detail == "" {
            if config_error.msg != "" {
                return config_error.msg.clone();
            }
            return "<nil>".to_string();
        }
        config_error.detail.clone()
    }

    /// Msg - Replace the current error's message
    pub fn msg(&self, message: &str) -> Err {
        let mut copy = self.duplicate();
        copy.msg = message.to_string();
        copy
    }

    /// Msgf - Replace the current error's message
    /// (Go's `m string, args ...any`: pass the already formatted string, `hasArgs` tells if args were given)
    pub fn msgf(&self, message: impl Into<String>) -> Err {
    let message: String = message.into();
        let mut copy = self.duplicate();
        copy.msg = message;
        copy
    }

    /// Hint - Replace the current error's message
    /// (Go's `m string, args ...any`: pass the already formatted string)
    pub fn hint(&self, message: String) -> Err {
        let mut copy = self.duplicate();
        copy.hint = message;
        copy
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
        let mut built = Err {
            msg: message.clone(),
            action: action.clone(),
            hint: hint.clone(),
            detail: String::new(),
        };
        if let Some(err) = err {
            built.detail = err.to_string();
        }
        built
    })
}

/// ErrorToErr inspects the passed error and transforms it
/// to the appropriate UI error.
pub(crate) fn error_to_err(err: Option<&anyhow::Error>) -> Err {
    let Some(err) = err else {
        return Err::default();
    };

    // If this is already a Err, do nothing
    if let Some(config_error) = err.downcast_ref::<Err>() {
        return config_error.clone();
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
