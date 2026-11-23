use crate::internal::s3select::sql::aggregation::Aggregate;
use crate::internal::s3select::sql::value::{ArithOp, CompareOperator};
use std::sync::Arc;
use std::cell::RefCell;
use crate::vendor::participle;
use crate::vendor::participle::{engine, lexer};
use engine::{Conv, FieldDef, StructDef};
use crate::internal::s3select::sql::parser::identifier::Identifier;
use crate::internal::s3select::sql::parser::json_path_element::JSONPathElement;

// JSONPath represents a keypath.
// Instances should be treated idempotent and not change once created.
#[derive(Debug, Clone)]
pub(crate) struct JSONPath {
    pub base_key: Identifier,
    pub path_expr: Vec<Arc<JSONPathElement>>,

    // Cached values:
    pub path_string: String,
    // the table alias the path was last stripped of and the elements that are left of the path
    pub stripped: RefCell<(String, Vec<Arc<JSONPathElement>>)>,
}
