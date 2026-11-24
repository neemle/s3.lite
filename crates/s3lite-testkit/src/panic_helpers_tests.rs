//! Unit tests of `catch_panic` and `panic_message`: what a caller of a user callback gets back for every kind of payload.
use super::{catch_panic, panic_message};
use std::cell::Cell;

#[test]
fn a_callback_that_returns_hands_its_value_back_untouched() {
    let outcome = catch_panic(|| vec![1_u8, 2, 3]);
    assert_eq!(outcome, Ok(vec![1, 2, 3]));
}

#[test]
fn a_literal_panic_message_comes_back_as_the_error() {
    let outcome = catch_panic(|| -> u8 { panic!("disk went away") });
    assert_eq!(outcome, Err("disk went away".to_string()));
}

#[test]
fn a_formatted_panic_message_comes_back_as_the_error() {
    let drive = 4;
    let outcome = catch_panic(|| -> u8 { panic!("drive {drive} offline") });
    assert_eq!(outcome, Err("drive 4 offline".to_string()));
}

#[test]
fn a_payload_that_is_not_text_is_named_instead_of_lost() {
    let outcome = catch_panic(|| -> u8 { std::panic::panic_any(7_u64) });
    assert_eq!(outcome, Err("non-string panic payload".to_string()));
}

#[test]
fn the_panic_does_not_unwind_into_the_caller_and_earlier_effects_stay() {
    let steps = Cell::new(0);
    let outcome = catch_panic(|| {
        steps.set(steps.get() + 1);
        if steps.get() == 1 {
            panic!("second step failed");
        }
        steps.set(steps.get() + 1);
    });
    assert_eq!(outcome, Err("second step failed".to_string()));
    assert_eq!(steps.get(), 1, "the work after the panic must not run");
}

#[test]
fn panic_message_reads_each_payload_kind_on_its_own() {
    assert_eq!(panic_message(&"static text"), "static text");
    assert_eq!(panic_message(&String::from("owned text")), "owned text");
    assert_eq!(panic_message(&Some(1_i32)), "non-string panic payload");
}
