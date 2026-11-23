use crate::internal::s3select::sql::parser::PrimaryTerm;

// UnaryTerm represents a single negated term (a leading minus sign) or a primary term
#[derive(Debug, Clone)]
pub(crate) struct UnaryTerm {
    pub negated: bool,
    pub term: PrimaryTerm,
}
