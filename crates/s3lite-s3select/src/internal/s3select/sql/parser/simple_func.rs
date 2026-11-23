use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};

// SimpleFunc names the functions with simple expression arguments (the aggregations are `Aggregate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SimpleFunc {
    Coalesce,
    NullIf,
    ToString,
    ToTimestamp,
    UtcNow,
    CharLength,
    CharacterLength,
    Lower,
    Upper,
}
