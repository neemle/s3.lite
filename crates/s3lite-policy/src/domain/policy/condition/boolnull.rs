//! Bool and Null condition functions (boolfunc.go, nullfunc.go).
use crate::domain::policy::condition::{key, value};
use crate::domain::policy::condition::func::Function;
use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::keynames_gen::AWS_SECURE_TRANSPORT;
use crate::domain::policy::condition::name::{BOOLEAN, NULL};
use crate::domain::policy::condition::value::{Value, ValueSet, get_values_by_key, new_value_set};
use std::collections::HashMap;
use base64::Engine as _;
use std::fmt::Write as _;

/// go_parse_bool - strconv.ParseBool.
pub fn go_parse_bool(text: &str) -> Option<bool> {
    match text {
        "1" | "t" | "T" | "TRUE" | "true" | "True" => Some(true),
        "0" | "f" | "F" | "FALSE" | "false" | "False" => Some(false),
        _ => None,
    }
}

/// BooleanFunc - Bool condition function. It compares the first request value of the key with the stored text.
#[derive(Clone, Debug, PartialEq)]
pub struct BooleanFunc {
    pub k: Key,
    pub value: String,
}

impl BooleanFunc {
    /// evaluate - the first value of the key has to be exactly the stored text.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = get_values_by_key(values, &self.k);
        if rvalues.is_empty() {
            return false;
        }
        self.value == rvalues[0]
    }

    /// String - string representation.
    pub fn string(&self) -> String {
        format!("{}:{}:{}", BOOLEAN, self.k, self.value)
    }

    /// toMap - map representation of this function (the constructor accepts the one supported key only).
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        HashMap::from([(self.k.clone(), new_value_set([Value::Str(self.value.clone())]))])
    }
}

/// newBooleanFunc - returns new Bool function.
pub fn new_boolean_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    if !key.is(AWS_SECURE_TRANSPORT) {
        return Err(format!("only {} key is allowed for {} condition", AWS_SECURE_TRANSPORT, BOOLEAN));
    }
    let Some(value) = values.only_value() else {
        return Err("only one value is allowed for boolean condition".to_string());
    };
    match value {
        Value::Bool(_) => {}
        Value::Str(text) => {
            if go_parse_bool(text).is_none() {
                return Err("value must be a boolean string for boolean condition".to_string());
            }
        }
        Value::Int(_) => return Err("value must be a boolean for boolean condition".to_string()),
    }
    Ok(Function::Bool(BooleanFunc { k: key, value: value.string() }))
}

/// NullFunc - Null condition function. It checks whether the key is not present in the given values.
#[derive(Clone, Debug, PartialEq)]
pub struct NullFunc {
    pub k: Key,
    pub value: bool,
}

impl NullFunc {
    /// evaluate - Null:true holds when the key has no values, Null:false when it has some.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = get_values_by_key(values, &self.k);
        if self.value {
            return rvalues.is_empty();
        }
        !rvalues.is_empty()
    }

    /// String - string representation.
    pub fn string(&self) -> String {
        format!("{}:{}:{}", NULL, self.k, self.value)
    }

    /// toMap - map representation of this function.
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        let mut values = HashMap::new();
        if self.k.is_valid() {
            values.insert(self.k.clone(), new_value_set([Value::Bool(self.value)]));
        }
        values
    }
}

/// newNullFunc - returns new Null function.
pub fn new_null_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    let Some(value) = values.only_value() else {
        return Err("only one value is allowed for Null condition".to_string());
    };
    let value = match value {
        Value::Bool(flag) => *flag,
        Value::Str(text) => go_parse_bool(text).ok_or("value must be a boolean string for Null condition")?,
        Value::Int(_) => return Err("value must be a boolean for Null condition".to_string()),
    };
    Ok(Function::Null(NullFunc { k: key, value }))
}
