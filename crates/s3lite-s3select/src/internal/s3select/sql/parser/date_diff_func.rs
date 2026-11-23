use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::PrimaryTerm;
use crate::internal::s3select::sql::parser::TimePart;

// DateDiffFunc represents the DATE_DIFF function
#[derive(Debug, Clone)]
pub(crate) struct DateDiffFunc {
    pub date_part: TimePart,
    pub timestamp1: PrimaryTerm,
    pub timestamp2: PrimaryTerm,
}
