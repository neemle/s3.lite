use crate::internal::s3select::sql::parser::Expression;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{
    Value, from_bool,
};
use crate::prelude::Result;
use crate::internal::s3select::sql::evaluate::err_like::truth_of;

impl Expression {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        if let [and] = self.and.as_slice() {
            // In this case, result is not required to be boolean
            // type.
            return and.eval_node(record, table_alias);
        }

        // Compute OR of conditions
        for ex in self.and.iter() {
            if truth_of(&*ex.eval_node(record, table_alias)?)? {
                return Ok(from_bool(true));
            }
        }
        Ok(from_bool(false))
    }
}
