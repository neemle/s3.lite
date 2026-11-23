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
use crate::domain::policy::condition::func::functions::Functions;
use crate::domain::policy::condition::func::into_function_list::IntoFunctionList;
use crate::domain::policy::condition::func::constants::CONDITION_FUNC_MAP;

/// NewFunctions - returns new Functions with given function list.
pub fn new_functions<T: IntoFunctionList>(functions: T) -> Functions {
    Functions(functions.into_function_list())
}

pub(super) fn marshal_keys(keys: &BTreeMap<String, ValueSet>, out: &mut String) -> std::result::Result<(), String> {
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

/// newFunction - conditionFuncMap[name](key, values, qualifier).
pub(crate) fn new_function(n: &Name, key: Key, values: &ValueSet) -> std::result::Result<Function, String> {
    match CONDITION_FUNC_MAP.iter().find(|(name, _)| *name == n.name) {
        Some((_, ctor)) => ctor(key, values, &n.qualifier),
        None => Err(format!("condition {} is not handled", n)),
    }
}
