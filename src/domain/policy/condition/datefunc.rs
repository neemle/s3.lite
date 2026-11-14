//! Date condition functions (datefunc.go).
use super::timefmt::{format_rfc3339, parse_rfc3339, Rfc3339Time};
use super::*;

/// DateFunc - compares the first request value (an RFC 3339 time) with a time.
#[derive(Clone, Debug, PartialEq)]
pub struct DateFunc {
    pub n: Name,
    pub k: Key,
    pub value: Rfc3339Time,
    pub c: Cond,
}

impl DateFunc {
    /// evaluate - compares the first value of the key with the time.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = getValuesByKey(values, &self.k);
        if rvalues.is_empty() {
            return false;
        }
        let t = match parse_rfc3339(&rvalues[0]) {
            Ok(t) => t,
            Err(_) => return false,
        };
        let f = &self.value;
        match self.c {
            Cond::Equals => f.Equal(&t),
            Cond::NotEquals => !f.Equal(&t),
            Cond::GreaterThan => t.After(f),
            Cond::GreaterThanEquals => t.After(f) || t.Equal(f),
            Cond::LessThan => t.Before(f),
            Cond::LessThanEquals => t.Before(f) || t.Equal(f),
        }
    }

    /// String - string representation.
    pub fn String(&self) -> String {
        format!("{}:{}:{}", self.n, self.k, format_rfc3339(&self.value))
    }

    /// toMap - map representation of this function.
    pub fn toMap(&self) -> HashMap<Key, ValueSet> {
        let mut m = HashMap::new();
        if self.k.IsValid() {
            m.insert(self.k.clone(), NewValueSet([Value::Str(format_rfc3339(&self.value))]));
        }
        m
    }
}

fn valueToTime(n: &str, values: &ValueSet) -> std::result::Result<Rfc3339Time, String> {
    if values.len() != 1 {
        return Err(format!("only one value is allowed for {} condition", n));
    }
    let vs = values.0.iter().next().cloned().unwrap_or(Value::Int(0));
    match &vs {
        Value::Str(s) => parse_rfc3339(s).map_err(|e| format!("value {} must be a time.Time string for {} condition: {}", vs, n, e)),
        _ => Err(format!("value {} must be a time.Time for {} condition", vs, n)),
    }
}

fn newDateFunc(n: &str, key: Key, values: &ValueSet, cond: Cond) -> std::result::Result<Function, String> {
    let v = valueToTime(n, values)?;
    Ok(Function::Date(DateFunc { n: Name::plain(n), k: key, value: v, c: cond }))
}

/// newDateEqualsFunc - returns new DateEquals function.
pub fn newDateEqualsFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newDateFunc(dateEquals, key, values, Cond::Equals)
}
/// newDateNotEqualsFunc - returns new DateNotEquals function.
pub fn newDateNotEqualsFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newDateFunc(dateNotEquals, key, values, Cond::NotEquals)
}
/// newDateGreaterThanFunc - returns new DateGreaterThan function.
pub fn newDateGreaterThanFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newDateFunc(dateGreaterThan, key, values, Cond::GreaterThan)
}
/// newDateGreaterThanEqualsFunc - returns new DateGreaterThanEquals function.
pub fn newDateGreaterThanEqualsFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newDateFunc(dateGreaterThanEquals, key, values, Cond::GreaterThanEquals)
}
/// newDateLessThanFunc - returns new DateLessThan function.
pub fn newDateLessThanFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newDateFunc(dateLessThan, key, values, Cond::LessThan)
}
/// newDateLessThanEqualsFunc - returns new DateLessThanEquals function.
pub fn newDateLessThanEqualsFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newDateFunc(dateLessThanEquals, key, values, Cond::LessThanEquals)
}
