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
use crate::domain::policy::condition::func::function::Function;
use crate::domain::policy::condition::func::into_function_list::IntoFunctionList;
use crate::domain::policy::condition::func::functions_marshal::marshal_keys;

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

impl IntoFunctionList for Functions {
    fn into_function_list(self) -> Vec<Function> {
        self.0
    }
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
