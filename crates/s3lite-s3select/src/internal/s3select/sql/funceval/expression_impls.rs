use crate::internal::s3select::sql::parser::{
    CastType, Expression,
};
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{
    Value, from_bool, from_float, from_int, from_string,
    from_timestamp,
};
use crate::prelude::Result;
use crate::internal::s3select::sql::funceval::err_handle::{err_unimplemented_cast, float_cast, int_cast};
use crate::internal::s3select::sql::funceval::string_cast::{bool_cast, string_cast, timestamp_cast};

impl Expression {
pub(crate) fn cast_to(&self, record: Option<&dyn Record>, cast_type: CastType, table_alias: &str) -> Result<Box<Value>> {
        let value = self.eval_node(record, table_alias)?;

        match cast_type {
            CastType::Int => Ok(from_int(int_cast(&value)?)),
            CastType::Float => Ok(from_float(float_cast(&value)?)),
            CastType::String => Ok(from_string(&string_cast(&value)?)),
            CastType::Timestamp => Ok(from_timestamp(timestamp_cast(&value)?)),
            CastType::Bool => Ok(from_bool(bool_cast(&value)?)),
            CastType::Unimplemented => Err(err_unimplemented_cast()),
        }
    }
}
