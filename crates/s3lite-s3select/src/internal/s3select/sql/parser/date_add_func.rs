use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::Operand;
use crate::internal::s3select::sql::parser::PrimaryTerm;
use crate::internal::s3select::sql::parser::TimePart;

// DateAddFunc represents the DATE_ADD function
#[derive(Debug, Clone)]
pub(crate) struct DateAddFunc {
    pub date_part: TimePart,
    pub quantity: Operand,
    pub timestamp: PrimaryTerm,
}
