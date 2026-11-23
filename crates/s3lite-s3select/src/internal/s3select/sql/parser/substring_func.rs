use crate::internal::s3select::sql::parser::Operand;
use crate::internal::s3select::sql::parser::PrimaryTerm;

// SubstringFunc represents SUBSTRING sql function: SUBSTRING(expr FROM start [FOR length]) or
// SUBSTRING(expr, start [, length])
#[derive(Debug, Clone)]
pub(crate) struct SubstringFunc {
    pub expr: PrimaryTerm,
    pub from_form: bool,
    pub start: Operand,
    pub length: Option<Operand>,
}
