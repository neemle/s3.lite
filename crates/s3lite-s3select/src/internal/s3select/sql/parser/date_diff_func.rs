use crate::internal::s3select::sql::parser::PrimaryTerm;
use crate::internal::s3select::sql::parser::TimePart;

// DateDiffFunc represents the DATE_DIFF function
#[derive(Debug, Clone)]
pub(crate) struct DateDiffFunc {
    pub date_part: TimePart,
    pub timestamp1: PrimaryTerm,
    pub timestamp2: PrimaryTerm,
}
