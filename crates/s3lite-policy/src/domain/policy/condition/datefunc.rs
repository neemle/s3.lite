//! Date condition functions (datefunc.go).
use super::timefmt::{format_rfc3339, parse_rfc3339, Rfc3339Time};
use super::*;

/// DateFunc - compares the first request value (an RFC 3339 time) with a time.
#[derive(Clone, Debug, PartialEq)]
pub struct DateFunc {
    pub n: Name,
    pub k: Key,
    pub(crate) value: Rfc3339Time,
    pub c: Cond,
}

impl DateFunc {
    /// evaluate - compares the first value of the key with the time.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = get_values_by_key(values, &self.k);
        if rvalues.is_empty() {
            return false;
        }
        let Ok(t) = parse_rfc3339(&rvalues[0]) else {
            return false;
        };
        let f = &self.value;
        match self.c {
            Cond::Equals => f.equal(&t),
            Cond::NotEquals => !f.equal(&t),
            Cond::GreaterThan => t.after(f),
            Cond::GreaterThanEquals => t.after(f) || t.equal(f),
            Cond::LessThan => t.before(f),
            Cond::LessThanEquals => t.before(f) || t.equal(f),
        }
    }

    /// String - string representation.
    pub fn string(&self) -> String {
        format!("{}:{}:{}", self.n, self.k, format_rfc3339(&self.value))
    }

    /// toMap - map representation of this function.
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        let mut m = HashMap::new();
        if self.k.is_valid() {
            m.insert(self.k.clone(), new_value_set([Value::Str(format_rfc3339(&self.value))]));
        }
        m
    }
}

fn value_to_time(n: &str, values: &ValueSet) -> std::result::Result<Rfc3339Time, String> {
    if values.len() != 1 {
        return Err(format!("only one value is allowed for {} condition", n));
    }
    let vs = values.0.iter().next().cloned().unwrap_or(Value::Int(0));
    match &vs {
        Value::Str(s) => parse_rfc3339(s).map_err(|e| format!("value {} must be a time.Time string for {} condition: {}", vs, n, e)),
        _ => Err(format!("value {} must be a time.Time for {} condition", vs, n)),
    }
}

fn new_date_func(n: &str, key: Key, values: &ValueSet, cond: Cond) -> std::result::Result<Function, String> {
    let v = value_to_time(n, values)?;
    Ok(Function::Date(DateFunc { n: Name::plain(n), k: key, value: v, c: cond }))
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
