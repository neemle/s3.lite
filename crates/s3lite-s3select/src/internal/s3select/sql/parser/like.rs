use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::operand::Operand;

// Like represents the RHS of a LIKE expression
#[derive(Debug, Clone)]
pub(crate) struct Like {
    pub not: bool,
    pub pattern: Operand,
    pub escape_char: Option<Operand>,
}
