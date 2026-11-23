//! Date condition functions (datefunc.go).
use super::timefmt::{format_rfc3339, parse_rfc3339, Rfc3339Time};
use crate::domain::policy::condition::{key, value};
use crate::domain::policy::condition::func::Function;
use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::name::{
    DATE_EQUALS, DATE_GREATER_THAN, DATE_GREATER_THAN_EQUALS, DATE_LESS_THAN,
    DATE_LESS_THAN_EQUALS, DATE_NOT_EQUALS, Name,
};
use crate::domain::policy::condition::numfunc::Cond;
use crate::domain::policy::condition::value::{Value, ValueSet, get_values_by_key, new_value_set};
use std::collections::HashMap;
use base64::Engine as _;
use std::fmt::Write as _;

/// DateFunc - compares the first request value (an RFC 3339 time) with a time.
#[derive(Clone, Debug, PartialEq)]
pub struct DateFunc {
    pub n: Name,
    pub k: Key,
    pub(crate) value: Rfc3339Time,
    pub comparison: Cond,
}

impl DateFunc {
    /// evaluate - compares the first value of the key with the time.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = get_values_by_key(values, &self.k);
        if rvalues.is_empty() {
            return false;
        }
        let Ok(time) = parse_rfc3339(&rvalues[0]) else {
            return false;
        };
        let f = &self.value;
        match self.comparison {
            Cond::Equals => f.equal(&time),
            Cond::NotEquals => !f.equal(&time),
            Cond::GreaterThan => time.after(f),
            Cond::GreaterThanEquals => time.after(f) || time.equal(f),
            Cond::LessThan => time.before(f),
            Cond::LessThanEquals => time.before(f) || time.equal(f),
        }
    }

    /// String - string representation.
    pub fn string(&self) -> String {
        format!("{}:{}:{}", self.n, self.k, format_rfc3339(&self.value))
    }

    /// toMap - map representation of this function.
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        let mut values = HashMap::new();
        if self.k.is_valid() {
            values.insert(self.k.clone(), new_value_set([Value::Str(format_rfc3339(&self.value))]));
        }
        values
    }
}

fn value_to_time(n: &str, values: &ValueSet) -> std::result::Result<Rfc3339Time, String> {
    let Some(value) = values.only_value() else {
        return Err(format!("only one value is allowed for {} condition", n));
    };
    match value {
        Value::Str(text) => parse_rfc3339(text).map_err(|error| format!("value {} must be a time.Time string for {} condition: {}", value, n, error)),
        _ => Err(format!("value {} must be a time.Time for {} condition", value, n)),
    }
}

fn new_date_func(n: &str, key: Key, values: &ValueSet, cond: Cond) -> std::result::Result<Function, String> {
    let time = value_to_time(n, values)?;
    Ok(Function::Date(DateFunc { n: Name::plain(n), k: key, value: time, comparison: cond }))
}

/// newDateEqualsFunc - returns new DateEquals function.
pub fn new_date_equals_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_date_func(DATE_EQUALS, key, values, Cond::Equals)
}
/// newDateNotEqualsFunc - returns new DateNotEquals function.
pub fn new_date_not_equals_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_date_func(DATE_NOT_EQUALS, key, values, Cond::NotEquals)
}
/// newDateGreaterThanFunc - returns new DateGreaterThan function.
pub fn new_date_greater_than_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_date_func(DATE_GREATER_THAN, key, values, Cond::GreaterThan)
}
/// newDateGreaterThanEqualsFunc - returns new DateGreaterThanEquals function.
pub fn new_date_greater_than_equals_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_date_func(DATE_GREATER_THAN_EQUALS, key, values, Cond::GreaterThanEquals)
}
/// newDateLessThanFunc - returns new DateLessThan function.
pub fn new_date_less_than_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_date_func(DATE_LESS_THAN, key, values, Cond::LessThan)
}
/// newDateLessThanEqualsFunc - returns new DateLessThanEquals function.
pub fn new_date_less_than_equals_func(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    new_date_func(DATE_LESS_THAN_EQUALS, key, values, Cond::LessThanEquals)
}
