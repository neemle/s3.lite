use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::object_key::ObjectKey;

// JSONPathElement represents a keypath component
#[derive(Debug, Clone)]
pub(crate) enum JSONPathElement {
    // ['name'] and .name forms
    Key(ObjectKey),
    // [3] form
    Index(i64),
    // .* form
    ObjectWildcard,
    // [*] form
    ArrayWildcard,
}
