use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::primary_term::PrimaryTerm;

// UnaryTerm represents a single negated term (a leading minus sign) or a primary term
#[derive(Debug, Clone)]
pub(crate) struct UnaryTerm {
    pub negated: bool,
    pub term: PrimaryTerm,
}
