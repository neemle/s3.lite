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
use crate::domain::policy::condition::func::ctor::Ctor;

/// conditionFuncMap - the constructor of every condition name.
pub(super) static CONDITION_FUNC_MAP: &[(&str, Ctor)] = &[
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
