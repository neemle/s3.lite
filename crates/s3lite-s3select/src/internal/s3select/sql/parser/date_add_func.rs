use crate::internal::s3select::sql::parser::Operand;
use crate::internal::s3select::sql::parser::PrimaryTerm;
use crate::internal::s3select::sql::parser::TimePart;

// DateAddFunc represents the DATE_ADD function
#[derive(Debug, Clone)]
pub(crate) struct DateAddFunc {
    pub date_part: TimePart,
    pub quantity: Operand,
    pub timestamp: PrimaryTerm,
}
