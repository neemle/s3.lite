use crate::internal::s3select::sql::parser::PrimaryTerm;
use crate::internal::s3select::sql::parser::ExtractPart;

// ExtractFunc represents EXTRACT sql function
#[derive(Debug, Clone)]
pub(crate) struct ExtractFunc {
    pub part: ExtractPart,
    pub from: PrimaryTerm,
}
