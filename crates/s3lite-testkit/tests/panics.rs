//! `catch_panic` and `panic_message` through the public API: every payload kind.
use s3lite_testkit::{catch_panic, panic_message};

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
    let number = 3;
    assert_eq!(catch_panic(|| -> u8 { panic!("boom {number}") }), Err("boom 3".to_string()));
}

#[test]
fn names_other_payloads() {
    let outcome = catch_panic(|| -> u8 { std::panic::panic_any(42_u32) });
    assert_eq!(outcome, Err("non-string panic payload".to_string()));
}

#[test]
fn panic_message_reads_a_payload_directly() {
    assert_eq!(panic_message(&"direct"), "direct");
    assert_eq!(panic_message(&String::from("owned")), "owned");
    assert_eq!(panic_message(&1.5_f64), "non-string panic payload");
}
