//! Text of a recovered panic, for the error answers and log lines of the transport.
//!
//! The reference prints the recovered value with `%v`; the Rust payload is a `&'static str` (`panic!("literal")`), a
//! `String` (`panic!("{x}")`) or any other type. Formatting the `Box<dyn Any>` itself yields `Any { .. }` and
//! downcasting only to `String` loses every literal message, so every `catch_unwind` site of the grid goes through
//! this helper.
#![warn(unused_must_use)]

/// The message of a panic payload: the text of a `&str` or `String` payload, `"non-string panic payload"` otherwise.
pub fn panic_text(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(text) = payload.downcast_ref::<&str>() {
        return (*text).to_string();
    }
    if let Some(text) = payload.downcast_ref::<String>() {
        return text.clone();
    }
    "non-string panic payload".to_string()
}
