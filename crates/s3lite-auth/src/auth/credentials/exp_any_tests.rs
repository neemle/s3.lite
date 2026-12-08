use super::*;

#[test]
fn the_json_of_a_token_says_which_kind_of_expiry_it_holds() {
    assert!(matches!(ExpAny::from(&serde_json::Value::Null), ExpAny::Nil));
    assert!(matches!(ExpAny::from(&serde_json::Value::from("42")), ExpAny::String(_)));
    assert!(matches!(ExpAny::from(&serde_json::Value::from(42)), ExpAny::Float64(_)), "a JSON number is read as a float, as in the reference");
    assert!(matches!(ExpAny::from(&serde_json::Value::from(true)), ExpAny::Other));
    assert!(matches!(ExpAny::from(&serde_json::json!([])), ExpAny::Other));
    assert!(matches!(ExpAny::from(&serde_json::json!({})), ExpAny::Other));
}

#[test]
fn a_number_claim_reaches_the_expiry_check_as_a_float() {
    assert!(matches!(ExpAny::from(&serde_json::json!(18446744073709551615u64)), ExpAny::Float64(v) if v > 1.8e19), "an integer claim beyond i64 is still carried as a float");
    assert!(matches!(ExpAny::from(&serde_json::json!(-1)), ExpAny::Float64(v) if v == -1.0), "a negative expiry is carried as it came; the check decides what it means");
}
