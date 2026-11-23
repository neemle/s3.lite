use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};

// LitValue represents a literal value parsed from the sql
#[derive(Debug, Clone)]
pub(crate) enum LitValue {
    Float(f64),
    // integers are floats too (to avoid value out of range): a literal that does not fit an int64 is a float
    Int(f64),
    String(String),
    Boolean(bool),
    Null,
    Missing,
}
