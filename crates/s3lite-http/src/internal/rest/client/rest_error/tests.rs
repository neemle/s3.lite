use super::RestError;

#[test]
fn a_rest_timeout_preserves_its_message_for_callers_and_logs() {
    let message = "inter-node health check timed out";
    let error = RestError(message.into());
    assert!(error.timeout());
    assert_eq!(error.error(), message);
    assert_eq!(error.to_string(), message);
}
