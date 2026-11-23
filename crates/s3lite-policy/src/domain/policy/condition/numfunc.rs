//! Numeric condition functions (numericfunc.go).
use crate::domain::policy::condition::{key, value};
use crate::domain::policy::condition::func::Function;
use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::name::{
    NUMERIC_EQUALS, NUMERIC_GREATER_THAN, NUMERIC_GREATER_THAN_EQUALS,
    NUMERIC_GREATER_THAN_IF_EXISTS, NUMERIC_LESS_THAN, NUMERIC_LESS_THAN_EQUALS,
    NUMERIC_NOT_EQUALS, Name,
};
use crate::domain::policy::condition::value::{Value, ValueSet, get_values_by_key, new_value_set};
use crate::domain::policy::gojson::go_quote;
use std::collections::HashMap;
use base64::Engine as _;
use std::fmt::Write as _;

/// Cond - the comparison of a numeric / date function.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cond {
    Equals,
    NotEquals,
    GreaterThan,
    GreaterThanEquals,
    LessThan,
    LessThanEquals,
}

/// NumericFunc - compares the first request value with a number.
#[derive(Clone, Debug, PartialEq)]
pub struct NumericFunc {
    pub n: Name,
    pub k: Key,
    pub value: i64,
    pub comparison: Cond,
    pub if_exists: bool,
}

/// go_atoi - strconv.Atoi with Go's error text.
pub fn go_atoi(text: &str) -> std::result::Result<i64, String> {
    let syntax = || format!("strconv.Atoi: parsing {}: invalid syntax", go_quote(text));
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(syntax());
    }
    text.parse::<i64>().map_err(|_| format!("strconv.Atoi: parsing {}: value out of range", go_quote(text)))
}

impl NumericFunc {
    /// evaluate - compares the first value of the key with the number.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = get_values_by_key(values, &self.k);
        if rvalues.is_empty() {
            return self.if_exists;
        }
        let Ok(rv) = go_atoi(&rvalues[0]) else {
            return false;
        };
        match self.comparison {
            Cond::Equals => rv == self.value,
            Cond::NotEquals => rv != self.value,
            Cond::GreaterThan => rv > self.value,
            Cond::GreaterThanEquals => rv >= self.value,
            Cond::LessThan => rv < self.value,
            Cond::LessThanEquals => rv <= self.value,
        }
    }

    /// String - string representation.
    pub fn string(&self) -> String {
        format!("{}:{}:{}:{}", self.n, self.if_exists, self.k, self.value)
    }

    /// toMap - map representation of this function.
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        let mut values = HashMap::new();
        if self.k.is_valid() {
            values.insert(self.k.clone(), new_value_set([Value::Int(self.value)]));
        }
        values
    }
}

fn value_to_int(n: &str, values: &ValueSet) -> std::result::Result<i64, String> {
    let Some(value) = values.only_value() else {
        return Err(format!("only one value is allowed for {} condition", n));
    };
    match value {
        Value::Int(i) => Ok(*i),
        Value::Str(text) => go_atoi(text).map_err(|error| format!("value {} must be a int for {} condition: {}", value, n, error)),
        Value::Bool(_) => Err(format!("value {} must be a int for {} condition", value, n)),
    }
}

fn new_numeric_func(n: &str, if_exists: bool, key: Key, values: &ValueSet, cond: Cond) -> std::result::Result<Function, String> {
    let number = value_to_int(n, values)?;
    Ok(Function::Numeric(NumericFunc { n: Name::plain(n), k: key, value: number, comparison: cond, if_exists }))
}

/// newNumericEqualsFunc - returns new NumericEquals function.
pub fn new_numeric_equals_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_numeric_func(NUMERIC_EQUALS, false, key, values, Cond::Equals)
}

/// newNumericNotEqualsFunc - returns new NumericNotEquals function.
pub fn new_numeric_not_equals_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_numeric_func(NUMERIC_NOT_EQUALS, false, key, values, Cond::NotEquals)
}

/// newNumericGreaterThanFunc - returns new NumericGreaterThan function.
pub fn new_numeric_greater_than_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_numeric_func(NUMERIC_GREATER_THAN, false, key, values, Cond::GreaterThan)
}

/// newNumericGreaterThanIfExistsFunc - returns new NumericGreaterThanIfExists function.
pub(crate) fn new_numeric_greater_than_if_exists_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_numeric_func(NUMERIC_GREATER_THAN_IF_EXISTS, true, key, values, Cond::GreaterThan)
}

/// newNumericGreaterThanEqualsFunc - returns new NumericGreaterThanEquals function.
pub fn new_numeric_greater_than_equals_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_numeric_func(NUMERIC_GREATER_THAN_EQUALS, false, key, values, Cond::GreaterThanEquals)
}

/// newNumericLessThanFunc - returns new NumericLessThan function.
pub fn new_numeric_less_than_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_numeric_func(NUMERIC_LESS_THAN, false, key, values, Cond::LessThan)
}

/// newNumericLessThanEqualsFunc - returns new NumericLessThanEquals function.
pub fn new_numeric_less_than_equals_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_numeric_func(NUMERIC_LESS_THAN_EQUALS, false, key, values, Cond::LessThanEquals)
}

