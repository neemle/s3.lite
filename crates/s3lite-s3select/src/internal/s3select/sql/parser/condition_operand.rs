use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::condition_rhs::ConditionRHS;
use crate::internal::s3select::sql::parser::operand::Operand;

// ConditionOperand is a operand followed by an optional operation expression.
#[derive(Debug, Clone)]
pub(crate) struct ConditionOperand {
    pub operand: Operand,
    pub condition_rhs: Option<ConditionRHS>,
}
