//! Dev-only helpers shared by the s3lite crates.  Add it as
//! `s3lite-testkit = { path = "../s3lite-testkit" }` under `[dev-dependencies]` only; it must never
//! appear in a normal `[dependencies]` table (archlint --cargo rejects that).

#[cfg(feature = "kafka-broker")]
pub mod kafka_broker;

use std::panic::{catch_unwind, AssertUnwindSafe};

/// Runs `f` and turns a panic into `Err(message)`.  Used by the panic-path tests of every crate that
/// calls user callbacks or spawns tasks (spec ef978715, directive 5).
pub fn catch_panic<R>(f: impl FnOnce() -> R) -> Result<R, String> {
    catch_unwind(AssertUnwindSafe(f)).map_err(|payload| panic_message(payload.as_ref()))
}

/// Best-effort text of a panic payload (`&str` and `String` payloads; anything else is named).
pub fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        return (*message).to_string();
    }
    if let Some(message) = payload.downcast_ref::<String>() {
        return message.clone();
    }
    "non-string panic payload".to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_the_value_when_nothing_panics() {
        assert_eq!(catch_panic(|| 7), Ok(7));
    }

    #[test]
    fn reports_a_str_payload() {
        assert_eq!(catch_panic(|| -> u8 { panic!("boom") }), Err("boom".to_string()));
    }

    #[test]
    fn reports_a_string_payload() {
        let n = 3;
        assert_eq!(catch_panic(|| -> u8 { panic!("boom {n}") }), Err("boom 3".to_string()));
    }

    #[test]
    fn names_other_payloads() {
        let outcome = catch_panic(|| -> u8 { std::panic::panic_any(42_u32) });
        assert_eq!(outcome, Err("non-string panic payload".to_string()));
    }
}
