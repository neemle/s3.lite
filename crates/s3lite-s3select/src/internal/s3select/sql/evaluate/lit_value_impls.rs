use crate::internal::s3select::sql::parser::LitValue;
use crate::internal::s3select::sql::value::{
    Value, from_bool,
    from_float, from_int, from_missing, from_null, from_string,
};

impl LitValue {
// evalNode on a literal value is independent of the node being an
    // aggregation or a row function - it always returns a value.
    pub(super) fn eval_node(&self) -> Box<Value> {
        match self {
            // integers are the digits of a literal: never negative
            LitValue::Int(i) if *i < i64::MAX as f64 => from_int(*i as i64),
            LitValue::Int(i) => from_float(*i),
            LitValue::Float(f) => from_float(*f),
            LitValue::String(text) => from_string(text),
            LitValue::Boolean(flag) => from_bool(*flag),
            LitValue::Missing => from_missing(),
            LitValue::Null => from_null(),
        }
    }
}
