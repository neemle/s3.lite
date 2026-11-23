use crate::internal::s3select::sql::parser::UnaryTerm;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{
    Value, err_arith_mismatched_types,
    infer_type_for_arith_op,
};
use crate::prelude::Result;

impl UnaryTerm {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        let mut value = self.term.eval_node(record, table_alias)?;
        if !self.negated {
            return Ok(value);
        }

        let _ = infer_type_for_arith_op(&mut value); // Go ignores the returned error
        value.negate();
        if value.is_numeric() {
            return Ok(value);
        }
        Err(err_arith_mismatched_types())
    }
}
