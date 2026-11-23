use crate::internal::s3select::sql::parser::AndCondition;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{
    Value, from_bool,
};
use crate::prelude::Result;
use crate::internal::s3select::sql::evaluate::err_like::truth_of;

impl AndCondition {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        if let [condition] = self.condition.as_slice() {
            // In this case, result does not have to be boolean
            return condition.eval_node(record, table_alias);
        }

        // Compute AND of conditions
        for ex in self.condition.iter() {
            if !truth_of(&*ex.eval_node(record, table_alias)?)? {
                return Ok(from_bool(false));
            }
        }
        Ok(from_bool(true))
    }
}
