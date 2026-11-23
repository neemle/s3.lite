use crate::internal::s3select::sql::value::ArithOp;
use crate::internal::s3select::sql::parser::UnaryTerm;

// MultOp represents a single term followed by an optional sequence of terms separated by *, / or % operators.
#[derive(Debug, Clone)]
pub(crate) struct MultOp {
    pub left: UnaryTerm,
    pub right: Vec<(ArithOp, UnaryTerm)>,
}
