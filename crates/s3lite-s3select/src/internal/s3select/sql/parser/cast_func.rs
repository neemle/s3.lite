use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::expression::Expression;
use crate::internal::s3select::sql::parser::cast_type::CastType;

// CastFunc represents CAST sql function
#[derive(Debug, Clone)]
pub(crate) struct CastFunc {
    pub expr: Expression,
    pub cast_type: CastType,
}
