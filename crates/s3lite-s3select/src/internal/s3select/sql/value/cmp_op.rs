use crate::internal::s3select::sql::timestamp_text::{Time, format_sql_timestamp, parse_sql_timestamp};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use crate::internal::s3select::sql::value_contrib::timestamp_compare;
use crate::internal::s3select::sql::errors::err_invalid_data_type;
use crate::internal::s3select::sql::evaluate::FLOAT_CMP_TOLERANCE;

// Value comparison functions: we do not expose them outside the
// module. Logical operators "<", ">", ">=", "<=" work on strings and
// numbers. Equality operators "=", "!=" work on strings,
// numbers and booleans.

// Supported comparison operators (those that compare typed values)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CmpOp {
    Lt,
    Lte,
    Gt,
    Gte,
    Eq,
    Ineq,
}
