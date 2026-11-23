use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};

// TrimWhere is the side of the text TRIM cuts. Go compares the spelling of the keyword as written in the statement
// with the upper case names, so LEADING, TRAILING and BOTH work and any other spelling of them is an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TrimWhere {
    Leading,
    Trailing,
    Both,
    Misspelled,
}
