use crate::internal::s3select::sql::parser::Expression;
use crate::internal::s3select::sql::parser::CastType;

// CastFunc represents CAST sql function
#[derive(Debug, Clone)]
pub(crate) struct CastFunc {
    pub expr: Expression,
    pub cast_type: CastType,
}
