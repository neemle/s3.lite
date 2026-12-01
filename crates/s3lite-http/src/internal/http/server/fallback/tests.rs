use super::panic_message;

#[test]
fn panic_logs_preserve_text_and_use_a_description_for_other_payloads() {
    assert_eq!(panic_message(&"handler failed"), "handler failed");
    assert_eq!(panic_message(&String::from("handler failed")), "handler failed");
    assert_eq!(panic_message(&std::io::Error::other("read failed")), "panic with a non-string payload");
}
