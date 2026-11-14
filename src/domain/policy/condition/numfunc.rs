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
        let rv = match go_atoi(&rvalues[0]) {
            Ok(v) => v,
            Err(_) => return false,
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

fn direct(name: &str, key: Key, value: i64, c: Cond, ifExists: bool) -> Function {
    Function::Numeric(NumericFunc { n: Name::plain(name), k: key, value, c, ifExists })
}

/// NewNumericEqualsFunc - returns new NumericEquals function.
pub fn NewNumericEqualsFunc(key: Key, value: i64) -> Function {
    direct(numericEquals, key, value, Cond::Equals, false)
}
/// NewNumericNotEqualsFunc - returns new NumericNotEquals function.
pub fn NewNumericNotEqualsFunc(key: Key, value: i64) -> Function {
    direct(numericNotEquals, key, value, Cond::NotEquals, false)
}
/// NewNumericGreaterThanFunc - returns new NumericGreaterThan function.
pub fn NewNumericGreaterThanFunc(key: Key, value: i64) -> Function {
    direct(numericGreaterThan, key, value, Cond::GreaterThan, false)
}
/// NewNumericGreaterThanIfExistsFunc - returns new NumericGreaterThanIfExists function (named NumericGreaterThan).
pub fn NewNumericGreaterThanIfExistsFunc(key: Key, value: i64) -> Function {
    direct(numericGreaterThan, key, value, Cond::GreaterThan, true)
}
/// NewNumericGreaterThanEqualsFunc - returns new NumericGreaterThanEquals function.
pub fn NewNumericGreaterThanEqualsFunc(key: Key, value: i64) -> Function {
    direct(numericGreaterThanEquals, key, value, Cond::GreaterThanEquals, false)
}
/// NewNumericLessThanFunc - returns new NumericLessThan function.
pub fn NewNumericLessThanFunc(key: Key, value: i64) -> Function {
    direct(numericLessThan, key, value, Cond::LessThan, false)
}
/// NewNumericLessThanEqualsFunc - returns new NumericLessThanEquals function.
pub fn NewNumericLessThanEqualsFunc(key: Key, value: i64) -> Function {
    direct(numericLessThanEquals, key, value, Cond::LessThanEquals, false)
}
