use crate::domain::policy::condition::boolnull::{BooleanFunc, NullFunc};
use crate::domain::policy::condition::datefunc::DateFunc;
use crate::domain::policy::condition::ipfunc::IpAddrFunc;
use crate::domain::policy::condition::key::Key;
use crate::domain::policy::condition::name::{
    BOOLEAN, NULL, Name,
};
use crate::domain::policy::condition::numfunc::NumericFunc;
use crate::domain::policy::condition::stringfunc::StringFunc;
use crate::domain::policy::condition::value::ValueSet;
use std::fmt;
use std::collections::HashMap;
use crate::domain::policy::condition::func::IntoFunctionList;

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
