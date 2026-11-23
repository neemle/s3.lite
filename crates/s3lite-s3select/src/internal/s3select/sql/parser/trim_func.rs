use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::primary_term::PrimaryTerm;
use crate::internal::s3select::sql::parser::trim_where::TrimWhere;

// TrimFunc represents TRIM sql function
#[derive(Debug, Clone)]
pub(crate) struct TrimFunc {
    pub trim_where: Option<TrimWhere>,
    pub trim_chars: Option<PrimaryTerm>,
    pub trim_from: PrimaryTerm,
}
