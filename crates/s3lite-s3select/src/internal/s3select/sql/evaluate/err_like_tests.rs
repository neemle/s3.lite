//! The value of a JSON scalar in an expression: what a record of a JSON or Parquet input holds becomes the typed value the
//! expression compares and computes with.
use super::json_scalar_to_value;
use serde_json::json;

#[test]
fn a_json_scalar_becomes_the_value_of_its_own_type() {
    assert_eq!(json_scalar_to_value(&json!("text")).to_string().as_deref(), Some("text"));
    assert_eq!(json_scalar_to_value(&json!(true)).to_bool(), Some(true));
    // an integer is an integer, anything with a fraction or beyond 64 bits is a float
    assert_eq!(json_scalar_to_value(&json!(7)).to_int(), Some(7));
    assert_eq!(json_scalar_to_value(&json!(-1)).to_int(), Some(-1));
    assert_eq!(json_scalar_to_value(&json!(2.5)).to_float(), Some(2.5));
    assert_eq!(json_scalar_to_value(&json!(u64::MAX)).to_float(), Some(u64::MAX as f64));
    // null and what is not a scalar are null
    assert!(json_scalar_to_value(&serde_json::Value::Null).equals(&super::from_null()));
    assert!(json_scalar_to_value(&json!([1])).equals(&super::from_null()));
}
