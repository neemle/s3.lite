use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::compare::Compare;
use crate::internal::s3select::sql::parser::like::Like;
use crate::internal::s3select::sql::parser::between::Between;
use crate::internal::s3select::sql::parser::in_items::In;

// ConditionRHS represents the right-hand-side of Compare, Between, In or Like expressions.
#[derive(Debug, Clone)]
pub(crate) enum ConditionRHS {
    Compare(Compare),
    Between(Between),
    In(In),
    Like(Like),
}
