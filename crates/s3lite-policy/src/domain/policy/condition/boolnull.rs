//! Bool and Null condition functions (boolfunc.go, nullfunc.go).
use super::*;

/// go_parse_bool - strconv.ParseBool.
pub fn go_parse_bool(s: &str) -> Option<bool> {
    match s {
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
        let rvalues = getValuesByKey(values, &self.k);
        if rvalues.is_empty() {
            return false;
        }
        self.value == rvalues[0]
    }

    /// String - string representation.
    pub fn String(&self) -> String {
        format!("{}:{}:{}", boolean, self.k, self.value)
    }

    /// toMap - map representation of this function.
    pub fn toMap(&self) -> HashMap<Key, ValueSet> {
        let mut m = HashMap::new();
        if self.k.IsValid() {
            m.insert(self.k.clone(), NewValueSet([Value::Str(self.value.clone())]));
        }
        m
    }
}

/// newBooleanFunc - returns new Bool function.
pub fn newBooleanFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    if !key.Is(AWSSecureTransport) {
        return Err(format!("only {} key is allowed for {} condition", AWSSecureTransport, boolean));
    }
    if values.len() != 1 {
        return Err("only one value is allowed for boolean condition".to_string());
    }
    let value = values.0.iter().next().cloned().unwrap_or(Value::Int(0));
    match &value {
        Value::Bool(_) => {}
        Value::Str(s) => {
            if go_parse_bool(s).is_none() {
                return Err("value must be a boolean string for boolean condition".to_string());
            }
        }
        Value::Int(_) => return Err("value must be a boolean for boolean condition".to_string()),
    }
    Ok(Function::Bool(BooleanFunc { k: key, value: value.String() }))
}

/// NewBoolFunc - returns new Bool function.
pub fn NewBoolFunc(key: Key, value: bool) -> std::result::Result<Function, String> {
    newBooleanFunc(key, &NewValueSet([NewBoolValue(value)]), "")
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
        let rvalues = getValuesByKey(values, &self.k);
        if self.value {
            return rvalues.is_empty();
        }
        !rvalues.is_empty()
    }

    /// String - string representation.
    pub fn String(&self) -> String {
        format!("{}:{}:{}", null, self.k, self.value)
    }

    /// toMap - map representation of this function.
    pub fn toMap(&self) -> HashMap<Key, ValueSet> {
        let mut m = HashMap::new();
        if self.k.IsValid() {
            m.insert(self.k.clone(), NewValueSet([Value::Bool(self.value)]));
        }
        m
    }
}

/// newNullFunc - returns new Null function.
pub fn newNullFunc(key: Key, values: &ValueSet, _q: &str) -> std::result::Result<Function, String> {
    if values.len() != 1 {
        return Err("only one value is allowed for Null condition".to_string());
    }
    let value = match values.0.iter().next() {
        Some(Value::Bool(b)) => *b,
        Some(Value::Str(s)) => go_parse_bool(s).ok_or("value must be a boolean string for Null condition")?,
        _ => return Err("value must be a boolean for Null condition".to_string()),
    };
    Ok(Function::Null(NullFunc { k: key, value }))
}

/// NewNullFunc - returns new Null function.
pub fn NewNullFunc(key: Key, value: bool) -> std::result::Result<Function, String> {
    newNullFunc(key, &NewValueSet([NewBoolValue(value)]), "")
}
