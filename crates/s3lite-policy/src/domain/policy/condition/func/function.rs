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
use std::fmt;
use std::collections::{BTreeMap, HashMap};
use std::ops::{Deref, DerefMut};
use serde::de::Deserializer;
use serde::ser::Serializer;
use crate::domain::policy::condition::func::into_function_list::IntoFunctionList;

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

impl IntoFunctionList for Function {
    fn into_function_list(self) -> Vec<Function> {
        vec![self]
    }
}
