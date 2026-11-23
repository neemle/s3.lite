use crate::internal::s3select::sql::parser::In;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{
    Value, ValueData, from_bool,
};
use crate::prelude::Result;
use crate::internal::s3select::sql::evaluate::err_like::in_element_equals;

impl In {
pub(super) fn eval_in_node(&self, record: Option<&dyn Record>, lhs: &mut Value, table_alias: &str) -> Result<Box<Value>> {
        let rhs: Value = match self {
            In::Path(path) => *path.eval_node(record, table_alias)?,
            In::List(list) => *list.eval_node(record, table_alias)?,
        };

        // If RHS is array compare each element.
        if let ValueData::Array(elements) = rhs.value {
            // If we have an array we are on the wrong level.
            return Ok(from_bool(elements.into_iter().any(|element| in_element_equals(element, lhs.clone()))));
        }

        Ok(from_bool(in_element_equals(rhs, lhs.clone())))
    }
}
