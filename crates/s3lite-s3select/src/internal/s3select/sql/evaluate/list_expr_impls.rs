use crate::internal::s3select::sql::parser::ListExpr;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{
    Value, from_array,
};
use crate::prelude::Result;

impl ListExpr {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        if let [element] = self.elements.as_slice() {
            // If length 1, treat as single value.
            return element.eval_node(record, table_alias);
        }
        let mut res: Vec<Value> = Vec::with_capacity(self.elements.len());
        for elt in self.elements.iter() {
            res.push(*elt.eval_node(record, table_alias)?);
        }
        Ok(from_array(res))
    }
}
