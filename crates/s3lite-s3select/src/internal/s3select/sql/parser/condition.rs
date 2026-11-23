use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::condition_operand::ConditionOperand;
use crate::internal::s3select::sql::parser::operand::Operand;

// Condition represents a negation or a condition operand
#[derive(Debug, Clone)]
pub(crate) enum Condition {
    Operand(ConditionOperand),
    Not(Box<Condition>),
}
