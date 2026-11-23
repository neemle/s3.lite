use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::operand::Operand;
use crate::internal::s3select::sql::parser::primary_term::PrimaryTerm;
use crate::internal::s3select::sql::parser::time_part::TimePart;

// DateAddFunc represents the DATE_ADD function
#[derive(Debug, Clone)]
pub(crate) struct DateAddFunc {
    pub date_part: TimePart,
    pub quantity: Operand,
    pub timestamp: PrimaryTerm,
}
