//! Function and Functions (func.go).
use super::*;
use serde::de::Deserializer;
use serde::ser::Serializer;

/// Function - a condition function: an operator applied to one key.
#[derive(Clone, Debug, PartialEq)]
pub enum Function {
    Str(StringFunc),
    Ip(IpAddrFunc),
    Numeric(NumericFunc),
    Date(DateFunc),
    Bool(BooleanFunc),
    Null(NullFunc),
}

impl Function {
    /// evaluate - evaluates this condition function with given values.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        match self {
            Function::Str(f) => f.evaluate(values),
            Function::Ip(f) => f.evaluate(values),
            Function::Numeric(f) => f.evaluate(values),
            Function::Date(f) => f.evaluate(values),
            Function::Bool(f) => f.evaluate(values),
            Function::Null(f) => f.evaluate(values),
        }
    }

    /// key - returns condition key used in this function.
    pub fn key(&self) -> Key {
        match self {
            Function::Str(f) => f.k.clone(),
            Function::Ip(f) => f.k.clone(),
            Function::Numeric(f) => f.k.clone(),
            Function::Date(f) => f.k.clone(),
            Function::Bool(f) => f.k.clone(),
            Function::Null(f) => f.k.clone(),
        }
    }

    /// name - returns condition name of this function.
    pub fn name(&self) -> Name {
        match self {
            Function::Str(f) => f.n.clone(),
            Function::Ip(f) => f.n.clone(),
            Function::Numeric(f) => f.n.clone(),
            Function::Date(f) => f.n.clone(),
            Function::Bool(_) => Name::plain(boolean),
            Function::Null(_) => Name::plain(null),
        }
    }

    /// String - returns string representation of function.
    pub fn String(&self) -> String {
        match self {
            Function::Str(f) => f.String(),
            Function::Ip(f) => f.String(),
            Function::Numeric(f) => f.String(),
            Function::Date(f) => f.String(),
            Function::Bool(f) => f.String(),
            Function::Null(f) => f.String(),
        }
    }

    /// toMap - returns map representation of this function.
    pub fn toMap(&self) -> HashMap<Key, ValueSet> {
        match self {
            Function::Str(f) => f.toMap(),
            Function::Ip(f) => f.toMap(),
            Function::Numeric(f) => f.toMap(),
            Function::Date(f) => f.toMap(),
            Function::Bool(f) => f.toMap(),
            Function::Null(f) => f.toMap(),
        }
    }

    /// clone - returns copy of this function.
    pub fn clone_function(&self) -> Function {
        self.clone()
    }
}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.String())
    }
}

/// Functions - list of functions.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Functions(pub Vec<Function>);

impl Deref for Functions {
    type Target = Vec<Function>;
    fn deref(&self) -> &Vec<Function> {
        &self.0
    }
}
impl DerefMut for Functions {
    fn deref_mut(&mut self) -> &mut Vec<Function> {
        &mut self.0
    }
}
impl<'a> IntoIterator for &'a Functions {
    type Item = &'a Function;
    type IntoIter = std::slice::Iter<'a, Function>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.iter()
    }
}
impl IntoIterator for Functions {
    type Item = Function;
    type IntoIter = std::vec::IntoIter<Function>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

/// IntoFunctionList - variadic helper for `NewFunctions`.
pub trait IntoFunctionList {
    fn into_function_list(self) -> Vec<Function>;
}
impl IntoFunctionList for Function {
    fn into_function_list(self) -> Vec<Function> {
        vec![self]
    }
}
impl IntoFunctionList for Vec<Function> {
    fn into_function_list(self) -> Vec<Function> {
        self
    }
}
impl IntoFunctionList for Functions {
    fn into_function_list(self) -> Vec<Function> {
        self.0
    }
}
impl<const N: usize> IntoFunctionList for [Function; N] {
    fn into_function_list(self) -> Vec<Function> {
        self.into_iter().collect()
    }
}
impl IntoFunctionList for () {
    fn into_function_list(self) -> Vec<Function> {
        Vec::new()
    }
}

/// NewFunctions - returns new Functions with given function list.
pub fn NewFunctions<T: IntoFunctionList>(functions: T) -> Functions {
    Functions(functions.into_function_list())
}

impl Functions {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn IsEmpty(&self) -> bool {
        self.0.is_empty()
    }

    /// Evaluate - evaluates all functions with given values map. Each function is evaluated
    /// sequencely and next function is called only if current function succeeds.
    pub fn Evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        self.0.iter().all(|f| f.evaluate(values))
    }

    /// Keys - returns list of keys used in all functions.
    pub fn Keys(&self) -> KeySet {
        let mut set = NewKeySet(std::iter::empty());
        for f in self.0.iter() {
            set.Add(f.key());
        }
        set
    }

    /// Clone clones Functions structure
    pub fn Clone(&self) -> Functions {
        self.clone()
    }

    /// Equals returns true if two Functions structures are equal
    pub fn Equals(&self, funcs: &Functions) -> bool {
        if self.0.len() != funcs.0.len() {
            return false;
        }
        self.0.iter().all(|fi| {
            let fistr = fi.String();
            funcs.0.iter().any(|fj| fistr == fj.String())
        })
    }

    /// Add - appends a function.
    pub fn Add(&mut self, f: Function) {
        self.0.push(f);
    }

    /// String - sorted function strings, formatted like a Go []string.
    pub fn String(&self) -> String {
        let mut v: Vec<String> = self.0.iter().map(Function::String).collect();
        v.sort();
        format!("[{}]", v.join(" "))
    }

    /// marshal - MarshalJSON: {"name": {"key": [values]}}.
    pub(crate) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        let mut nm: BTreeMap<String, BTreeMap<String, ValueSet>> = BTreeMap::new();
        for f in self.0.iter() {
            let entry = nm.entry(f.name().String()).or_default();
            for (k, v) in f.toMap() {
                entry.insert(k.String(), v);
            }
        }
        out.push('{');
        for (i, (name, keys)) in nm.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            marshal_string(name, out);
            out.push(':');
            marshal_keys(keys, out)?;
        }
        out.push('}');
        Ok(())
    }

    /// MarshalJSON - encodes Functions to JSON data.
    pub fn MarshalJSON(&self) -> Result<Vec<u8>> {
        let mut s = String::new();
        self.marshal(&mut s).map_err(|e| anyhow!("{}", e))?;
        Ok(s.into_bytes())
    }
}

fn marshal_keys(keys: &BTreeMap<String, ValueSet>, out: &mut String) -> std::result::Result<(), String> {
    out.push('{');
    for (i, (k, v)) in keys.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        marshal_string(k, out);
        out.push(':');
        v.marshal(out)?;
    }
    out.push('}');
    Ok(())
}

impl serde::Serialize for Functions {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        let mut text = String::new();
        self.marshal(&mut text).map_err(serde::ser::Error::custom)?;
        let raw = serde_json::value::RawValue::from_string(text).map_err(serde::ser::Error::custom)?;
        serde::Serialize::serialize(&raw, s)
    }
}

impl<'de> serde::Deserialize<'de> for Functions {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Functions, D::Error> {
        let (node, data) = raw_node::<D>(d)?;
        functions_from_node(&node, &data).map_err(|e| serde::de::Error::custom(e.text()))
    }
}

type Ctor = fn(Key, &ValueSet, &str) -> std::result::Result<Function, String>;

/// conditionFuncMap - the constructor of every condition name.
static CONDITION_FUNC_MAP: &[(&str, Ctor)] = &[
    (stringEquals, newStringEqualsFunc),
    (stringNotEquals, newStringNotEqualsFunc),
    (stringEqualsIgnoreCase, newStringEqualsIgnoreCaseFunc),
    (stringNotEqualsIgnoreCase, newStringNotEqualsIgnoreCaseFunc),
    (binaryEquals, newBinaryEqualsFunc),
    (stringLike, newStringLikeFunc),
    (stringNotLike, newStringNotLikeFunc),
    (ipAddress, newIPAddressFunc),
    (notIPAddress, newNotIPAddressFunc),
    (null, newNullFunc),
    (boolean, newBooleanFunc),
    (numericEquals, newNumericEqualsFunc),
    (numericNotEquals, newNumericNotEqualsFunc),
    (numericLessThan, newNumericLessThanFunc),
    (numericLessThanEquals, newNumericLessThanEqualsFunc),
    (numericGreaterThan, newNumericGreaterThanFunc),
    (numericGreaterThanIfExists, newNumericGreaterThanIfExistsFunc),
    (numericGreaterThanEquals, newNumericGreaterThanEqualsFunc),
    (dateEquals, newDateEqualsFunc),
    (dateNotEquals, newDateNotEqualsFunc),
    (dateLessThan, newDateLessThanFunc),
    (dateLessThanEquals, newDateLessThanEqualsFunc),
    (dateGreaterThan, newDateGreaterThanFunc),
    (dateGreaterThanEquals, newDateGreaterThanEqualsFunc),
];

/// newFunction - conditionFuncMap[name](key, values, qualifier).
pub(crate) fn newFunction(n: &Name, key: Key, values: &ValueSet) -> std::result::Result<Function, String> {
    match CONDITION_FUNC_MAP.iter().find(|(name, _)| *name == n.name) {
        Some((_, ctor)) => ctor(key, values, &n.qualifier),
        None => Err(format!("condition {} is not handled", n)),
    }
}
