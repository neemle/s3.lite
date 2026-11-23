//! Function and Functions (func.go).
use crate::domain::policy::condition::{key, name, value};
use crate::domain::policy::condition::boolnull::{BooleanFunc, NullFunc, new_boolean_func, new_null_func};
use crate::domain::policy::condition::datefunc::{
    DateFunc, new_date_equals_func, new_date_greater_than_equals_func, new_date_greater_than_func,
    new_date_less_than_equals_func, new_date_less_than_func, new_date_not_equals_func,
};
use crate::domain::policy::condition::decode::functions_from_node;
use crate::domain::policy::condition::ipfunc::{IpAddrFunc, parse_ip_address_func, parse_not_ip_address_func};
use crate::domain::policy::condition::key::{Key, KeySet, new_key_set};
use crate::domain::policy::condition::name::{
    BINARY_EQUALS, BOOLEAN, DATE_EQUALS, DATE_GREATER_THAN, DATE_GREATER_THAN_EQUALS,
    DATE_LESS_THAN, DATE_LESS_THAN_EQUALS, DATE_NOT_EQUALS, IP_ADDRESS, NOT_IP_ADDRESS, NULL,
    NUMERIC_EQUALS, NUMERIC_GREATER_THAN, NUMERIC_GREATER_THAN_EQUALS,
    NUMERIC_GREATER_THAN_IF_EXISTS, NUMERIC_LESS_THAN, NUMERIC_LESS_THAN_EQUALS,
    NUMERIC_NOT_EQUALS, Name, STRING_EQUALS, STRING_EQUALS_IGNORE_CASE, STRING_LIKE,
    STRING_NOT_EQUALS, STRING_NOT_EQUALS_IGNORE_CASE, STRING_NOT_LIKE,
};
use crate::domain::policy::condition::numfunc::{
    NumericFunc, new_numeric_equals_func, new_numeric_greater_than_equals_func,
    new_numeric_greater_than_func, new_numeric_greater_than_if_exists_func,
    new_numeric_less_than_equals_func, new_numeric_less_than_func, new_numeric_not_equals_func,
};
use crate::domain::policy::condition::stringfunc::{
    StringFunc, parse_binary_equals_func, parse_string_equals_func,
    parse_string_equals_ignore_case_func, parse_string_like_func, parse_string_not_equals_func,
    parse_string_not_equals_ignore_case_func, parse_string_not_like_func,
};
use crate::domain::policy::condition::value::ValueSet;
use crate::domain::policy::gojson::marshal_string;
use s3lite_kernel::domain::kernel::set;
use std::fmt;
use std::collections::{BTreeMap, HashMap};
use std::ops::{Deref, DerefMut};
use base64::Engine as _;
use std::fmt::Write as _;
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
            Function::Bool(_) => Name::plain(BOOLEAN),
            Function::Null(_) => Name::plain(NULL),
        }
    }

    /// String - returns string representation of function.
    pub fn string(&self) -> String {
        match self {
            Function::Str(f) => f.string(),
            Function::Ip(f) => f.string(),
            Function::Numeric(f) => f.string(),
            Function::Date(f) => f.string(),
            Function::Bool(f) => f.string(),
            Function::Null(f) => f.string(),
        }
    }

    /// toMap - returns map representation of this function.
    pub fn to_map(&self) -> HashMap<Key, ValueSet> {
        match self {
            Function::Str(f) => f.to_map(),
            Function::Ip(f) => f.to_map(),
            Function::Numeric(f) => f.to_map(),
            Function::Date(f) => f.to_map(),
            Function::Bool(f) => f.to_map(),
            Function::Null(f) => f.to_map(),
        }
    }

}

impl fmt::Display for Function {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.string())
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
pub fn new_functions<T: IntoFunctionList>(functions: T) -> Functions {
    Functions(functions.into_function_list())
}

impl Functions {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn is_blank(&self) -> bool {
        self.0.is_empty()
    }

    /// Evaluate - evaluates all functions with given values map. Each function is evaluated
    /// sequencely and next function is called only if current function succeeds.
    pub fn evaluate(&self, values: &HashMap<String, Vec<String>>) -> bool {
        self.0.iter().all(|f| f.evaluate(values))
    }

    /// Keys - returns list of keys used in all functions.
    pub fn key_list(&self) -> KeySet {
        let mut set = new_key_set(std::iter::empty());
        for f in self.0.iter() {
            set.add_entry(f.key());
        }
        set
    }

    /// Equals returns true if two Functions structures are equal
    pub fn equals(&self, funcs: &Functions) -> bool {
        if self.0.len() != funcs.0.len() {
            return false;
        }
        self.0.iter().all(|file_info| {
            let fistr = file_info.string();
            funcs.0.iter().any(|fj| fistr == fj.string())
        })
    }

    /// Add - appends a function.
    pub fn add_entry(&mut self, f: Function) {
        self.0.push(f);
    }

    /// String - sorted function strings, formatted like a Go []string.
    pub fn string(&self) -> String {
        let mut texts: Vec<String> = self.0.iter().map(Function::string).collect();
        texts.sort();
        format!("[{}]", texts.join(" "))
    }

    /// marshal - MarshalJSON: {"name": {"key": [values]}}.
    pub(crate) fn marshal(&self, out: &mut String) -> std::result::Result<(), String> {
        let mut nm: BTreeMap<String, BTreeMap<String, ValueSet>> = BTreeMap::new();
        for f in self.0.iter() {
            let entry = nm.entry(f.name().string()).or_default();
            for (k, value) in f.to_map() {
                entry.insert(k.string(), value);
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
}

fn marshal_keys(keys: &BTreeMap<String, ValueSet>, out: &mut String) -> std::result::Result<(), String> {
    out.push('{');
    for (i, (k, value)) in keys.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        marshal_string(k, out);
        out.push(':');
        value.marshal(out)?;
    }
    out.push('}');
    Ok(())
}

impl serde::Serialize for Functions {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        crate::domain::policy::encode::serialize_with(serializer, |text| self.marshal(text))
    }
}

impl<'de> serde::Deserialize<'de> for Functions {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Functions, D::Error> {
        crate::domain::policy::decode::decode_raw(deserializer, |node, data| functions_from_node(node, data).map_err(|error| error.text()))
    }
}

type Ctor = fn(Key, &ValueSet, &str) -> std::result::Result<Function, String>;

/// conditionFuncMap - the constructor of every condition name.
static CONDITION_FUNC_MAP: &[(&str, Ctor)] = &[
    (STRING_EQUALS, parse_string_equals_func),
    (STRING_NOT_EQUALS, parse_string_not_equals_func),
    (STRING_EQUALS_IGNORE_CASE, parse_string_equals_ignore_case_func),
    (STRING_NOT_EQUALS_IGNORE_CASE, parse_string_not_equals_ignore_case_func),
    (BINARY_EQUALS, parse_binary_equals_func),
    (STRING_LIKE, parse_string_like_func),
    (STRING_NOT_LIKE, parse_string_not_like_func),
    (IP_ADDRESS, parse_ip_address_func),
    (NOT_IP_ADDRESS, parse_not_ip_address_func),
    (NULL, new_null_func),
    (BOOLEAN, new_boolean_func),
    (NUMERIC_EQUALS, new_numeric_equals_func),
    (NUMERIC_NOT_EQUALS, new_numeric_not_equals_func),
    (NUMERIC_LESS_THAN, new_numeric_less_than_func),
    (NUMERIC_LESS_THAN_EQUALS, new_numeric_less_than_equals_func),
    (NUMERIC_GREATER_THAN, new_numeric_greater_than_func),
    (NUMERIC_GREATER_THAN_IF_EXISTS, new_numeric_greater_than_if_exists_func),
    (NUMERIC_GREATER_THAN_EQUALS, new_numeric_greater_than_equals_func),
    (DATE_EQUALS, new_date_equals_func),
    (DATE_NOT_EQUALS, new_date_not_equals_func),
    (DATE_LESS_THAN, new_date_less_than_func),
    (DATE_LESS_THAN_EQUALS, new_date_less_than_equals_func),
    (DATE_GREATER_THAN, new_date_greater_than_func),
    (DATE_GREATER_THAN_EQUALS, new_date_greater_than_equals_func),
];

/// newFunction - conditionFuncMap[name](key, values, qualifier).
pub(crate) fn new_function(n: &Name, key: Key, values: &ValueSet) -> std::result::Result<Function, String> {
    match CONDITION_FUNC_MAP.iter().find(|(name, _)| *name == n.name) {
        Some((_, ctor)) => ctor(key, values, &n.qualifier),
        None => Err(format!("condition {} is not handled", n)),
    }
}
