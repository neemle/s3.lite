//! Unit tests of the Go naming helpers of the decoder.
use serde_json::Value;

use super::*;
use serde_json::json;

#[test]
fn every_json_kind_has_its_go_name() {
    assert_eq!(kind_of(&Value::Null), "null");
    assert_eq!(kind_of(&json!(true)), "bool");
    assert_eq!(kind_of(&json!(1.5)), "number");
    assert_eq!(kind_of(&json!("s")), "string");
    assert_eq!(kind_of(&json!([])), "array");
    assert_eq!(kind_of(&json!({})), "object");
}

#[test]
fn the_go_package_comes_from_the_rust_module_path() {
    struct Local;
    // crate::pkg::quick::godecode::tests::<fn>::Local: below `pkg` the next module names the package
    assert_eq!(Names::for_type::<Local>().pkg, "quick");
    // crate::internal::config::<file>::Err
    assert_eq!(Names::for_type::<crate::internal::config::Err>().pkg, "config");
    // a path of three segments names its second one, shorter ones are the main package
    assert_eq!(Names::for_type::<std::string::String>().pkg, "string");
    assert_eq!(Names::for_type::<u8>().pkg, "main");
    assert_eq!(Names::for_type::<(u8, u8)>().pkg, "main");
    assert_eq!(Names::for_type::<Names>().pkg, "quick");
}
