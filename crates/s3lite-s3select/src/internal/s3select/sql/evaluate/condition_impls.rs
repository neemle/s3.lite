use crate::internal::s3select::sql::parser::Condition;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{
    Value, from_bool,
};
use crate::prelude::Result;
use crate::internal::s3select::sql::evaluate::err_like::truth_of;

impl Condition {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        match self {
            // In this case, result does not have to be boolean
            Condition::Operand(operand) => operand.eval_node(record, table_alias),
            // Compute NOT of condition
            Condition::Not(condition) => {
                let truth = truth_of(&*condition.eval_node(record, table_alias)?)?;
                Ok(from_bool(!truth))
            }
        }
    }
}
