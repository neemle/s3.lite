use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::operand::Operand;
use crate::internal::s3select::sql::parser::primary_term::PrimaryTerm;

// SubstringFunc represents SUBSTRING sql function: SUBSTRING(expr FROM start [FOR length]) or
// SUBSTRING(expr, start [, length])
#[derive(Debug, Clone)]
pub(crate) struct SubstringFunc {
    pub expr: PrimaryTerm,
    pub from_form: bool,
    pub start: Operand,
    pub length: Option<Operand>,
}
