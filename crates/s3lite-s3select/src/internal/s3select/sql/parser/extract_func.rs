use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::primary_term::PrimaryTerm;
use crate::internal::s3select::sql::parser::extract_part::ExtractPart;

// ExtractFunc represents EXTRACT sql function
#[derive(Debug, Clone)]
pub(crate) struct ExtractFunc {
    pub part: ExtractPart,
    pub from: PrimaryTerm,
}
