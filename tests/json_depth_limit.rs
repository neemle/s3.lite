//! No crate of the server's dependency graph turns serde_json's `raw_value` feature on. With it, one private object
//! key restarts the parser inside itself and the depth limit does not hold (RUSTSEC-2026-0650): an unauthenticated
//! request then overflows the stack of a worker.

#[test]
fn the_private_raw_value_key_is_an_ordinary_key() {
    let value: serde_json::Value = serde_json::from_str(r#"{"$serde_json::private::RawValue":"1"}"#).unwrap();
    assert!(value.is_object(), "serde_json's raw_value feature is on: {value}");
}

#[test]
fn nesting_past_the_depth_limit_is_refused() {
    let nested = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    assert!(
        serde_json::from_str::<serde_json::Value>(&nested)
            .unwrap_err()
            .to_string()
            .contains("recursion limit")
    );
}
