use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::identifier::Identifier;

// ObjectKey is a type for parsed strings occurring in key paths
#[derive(Debug, Clone)]
pub(crate) enum ObjectKey {
    // ['name']
    Lit(String),
    // .name
    Id(Identifier),
}
