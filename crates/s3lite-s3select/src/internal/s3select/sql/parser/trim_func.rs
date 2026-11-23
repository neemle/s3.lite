use crate::internal::s3select::sql::parser::PrimaryTerm;
use crate::internal::s3select::sql::parser::TrimWhere;

// TrimFunc represents TRIM sql function
#[derive(Debug, Clone)]
pub(crate) struct TrimFunc {
    pub trim_where: Option<TrimWhere>,
    pub trim_chars: Option<PrimaryTerm>,
    pub trim_from: PrimaryTerm,
}
