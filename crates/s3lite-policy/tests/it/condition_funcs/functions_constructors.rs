use s3lite_policy::domain::policy::condition::*;
use crate::common::{bool_func, cv};
use std::collections::HashMap;
use crate::condition_funcs::string_ip::{func, owned, strs, user};
use crate::condition_funcs::date_function::secure;

#[test]
fn functions_constructors_and_collection_traits() {
    let function = func(new_string_equals_func("", user(), &owned(&["a"])));
    let other_function = func(bool_func(secure(), true));
    assert_eq!(new_functions(function.clone()).len(), 1);
    assert_eq!(new_functions(vec![function.clone(), other_function.clone()]).len(), 2);
    assert_eq!(new_functions(new_functions([function.clone(), other_function.clone()])).len(), 2);
    let mut fs = new_functions(());
    fs.add_entry(function.clone());
    fs.add_entry(other_function.clone());
    assert_eq!(fs.len(), 2);
    
    assert_eq!((&fs).into_iter().count(), 2);
    let owned_fns: Vec<Function> = fs.clone().into_iter().collect();
    assert_eq!(owned_fns, vec![function, other_function]);
    fs.clear(); // DerefMut
    assert!(fs.is_empty());
}

#[test]
fn functions_equality_ignores_order() {
    let function = func(new_string_equals_func("", user(), &owned(&["a"])));
    let other_function = func(bool_func(secure(), true));
    let third_function = func(bool_func(secure(), false));
    assert!(new_functions([function.clone(), other_function.clone()]).equals(&new_functions([other_function.clone(), function.clone()])));
    assert!(!new_functions([function.clone(), other_function.clone()]).equals(&new_functions([function.clone(), third_function])));
    assert!(!new_functions([function.clone()]).equals(&new_functions([function.clone(), other_function.clone()])), "different sizes");
    assert_eq!(new_functions([function.clone(), other_function.clone()]).string(), format!("[{} {}]", other_function.string(), function.string()), "sorted by text");
    assert_eq!(new_functions([other_function.clone(), function.clone()]).string(), new_functions([function, other_function]).string());
}

#[test]
fn functions_json_decoding_errors() {
    let error = |text: &str| serde_json::from_str::<Functions>(text).unwrap_err().to_string();
    assert!(error("{}").contains("condition must not be empty"));
    assert!(error("null").contains("condition must not be empty"));
    assert!(error(r#"{"Nope":{"aws:username":["a"]}}"#).contains("invalid condition name 'Nope'"));
    assert!(error(r#"{"StringEquals":{"bogus":["a"]}}"#).contains("invalid condition key 'bogus'"));
    assert!(error(r#"{"StringEquals":{"aws:username":[1]}}"#).contains("value must be a string for StringEquals condition"));
    assert!(error(r#"{"StringEquals":{"aws:username":[]}}"#).contains("invalid value"));
    assert!(error("[]").contains("cannot unmarshal array into Go value of type map[string]map[string]condition.ValueSet"));
    let test_error = error(r#"{"StringEquals":[]}"#);
    assert!(test_error.contains("cannot unmarshal array into") && test_error.contains("of type map[string]condition.ValueSet"), "{test_error}");
    assert!(error(r#"{"StringEquals":{"aws:username":{"a":1}}}"#).contains("cannot unmarshal object into Go value of type []condition.Value"));
    assert!(error("{").contains("EOF") || error("{").contains("unexpected end"));
    // a null inner map is an empty set of keys: no function results
    let f: Functions = serde_json::from_str(r#"{"StringEquals":null,"Bool":{"aws:SecureTransport":[true]}}"#).unwrap();
    assert_eq!(f.len(), 1);
    // a repeated name or key replaces the earlier entry
    let f: Functions = serde_json::from_str(r#"{"StringEquals":{"aws:username":["a"]},"StringEquals":{"aws:username":["b"]}}"#).unwrap();
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].to_map()[&user()], strs(&["b"]));
}
