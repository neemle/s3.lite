//! Text of a recovered panic, for the error answers and log lines of the transport.
//!
//! Go prints the recovered value with `%v`; the Rust payload is a `&'static str` (`panic!("literal")`), a `String`
//! (`panic!("{x}")`) or any other type. Formatting the `Box<dyn Any>` itself yields `Any { .. }` and downcasting only
//! to `String` loses every literal message, so every `catch_unwind` site of the grid goes through this helper.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]

/// The message of a panic payload: the text of a `&str` or `String` payload, `"non-string panic payload"` otherwise.
pub fn panicText(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        return (*s).to_string();
    }
    if let Some(s) = payload.downcast_ref::<String>() {
        return s.clone();
    }
    "non-string panic payload".to_string()
}
