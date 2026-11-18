//! Numeric condition functions (numericfunc.go).
use super::*;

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
    pub c: Cond,
    pub ifExists: bool,
}

/// go_atoi - strconv.Atoi with Go's error text.
pub fn go_atoi(s: &str) -> std::result::Result<i64, String> {
    let syntax = || format!("strconv.Atoi: parsing {}: invalid syntax", go_quote(s));
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(syntax());
    }
    s.parse::<i64>().map_err(|_| format!("strconv.Atoi: parsing {}: value out of range", go_quote(s)))
}

impl NumericFunc {
    /// evaluate - compares the first value of the key with the number.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        let rvalues = getValuesByKey(values, &self.k);
        if rvalues.is_empty() {
            return self.ifExists;
        }
        let Ok(rv) = go_atoi(&rvalues[0]) else {
            return false;
        };
        match self.c {
            Cond::Equals => rv == self.value,
            Cond::NotEquals => rv != self.value,
            Cond::GreaterThan => rv > self.value,
            Cond::GreaterThanEquals => rv >= self.value,
            Cond::LessThan => rv < self.value,
            Cond::LessThanEquals => rv <= self.value,
        }
    }

    /// String - string representation.
    pub fn String(&self) -> String {
        format!("{}:{}:{}:{}", self.n, self.ifExists, self.k, self.value)
    }

    /// toMap - map representation of this function.
    pub fn toMap(&self) -> HashMap<Key, ValueSet> {
        let mut m = HashMap::new();
        if self.k.IsValid() {
            m.insert(self.k.clone(), NewValueSet([Value::Int(self.value)]));
        }
        m
    }
}

fn valueToInt(n: &str, values: &ValueSet) -> std::result::Result<i64, String> {
    if values.len() != 1 {
        return Err(format!("only one value is allowed for {} condition", n));
    }
    let vs = values.0.iter().next().cloned().unwrap_or(Value::Int(0));
    match &vs {
        Value::Int(i) => Ok(*i),
        Value::Str(s) => go_atoi(s).map_err(|e| format!("value {} must be a int for {} condition: {}", vs, n, e)),
        Value::Bool(_) => Err(format!("value {} must be a int for {} condition", vs, n)),
    }
}

fn newNumericFunc(n: &str, ifExists: bool, key: Key, values: &ValueSet, cond: Cond) -> std::result::Result<Function, String> {
    let v = valueToInt(n, values)?;
    Ok(Function::Numeric(NumericFunc { n: Name::plain(n), k: key, value: v, c: cond, ifExists }))
}

/// newNumericEqualsFunc - returns new NumericEquals function.
pub fn newNumericEqualsFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newNumericFunc(numericEquals, false, key, values, Cond::Equals)
}

/// newNumericNotEqualsFunc - returns new NumericNotEquals function.
pub fn newNumericNotEqualsFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newNumericFunc(numericNotEquals, false, key, values, Cond::NotEquals)
}

/// newNumericGreaterThanFunc - returns new NumericGreaterThan function.
pub fn newNumericGreaterThanFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newNumericFunc(numericGreaterThan, false, key, values, Cond::GreaterThan)
}

/// newNumericGreaterThanIfExistsFunc - returns new NumericGreaterThanIfExists function.
pub fn newNumericGreaterThanIfExistsFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newNumericFunc(numericGreaterThanIfExists, true, key, values, Cond::GreaterThan)
}

/// newNumericGreaterThanEqualsFunc - returns new NumericGreaterThanEquals function.
pub fn newNumericGreaterThanEqualsFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newNumericFunc(numericGreaterThanEquals, false, key, values, Cond::GreaterThanEquals)
}

/// newNumericLessThanFunc - returns new NumericLessThan function.
pub fn newNumericLessThanFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newNumericFunc(numericLessThan, false, key, values, Cond::LessThan)
}

/// newNumericLessThanEqualsFunc - returns new NumericLessThanEquals function.
pub fn newNumericLessThanEqualsFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    newNumericFunc(numericLessThanEquals, false, key, values, Cond::LessThanEquals)
}

