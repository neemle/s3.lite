use crate::internal::s3select::sql::parser::PrimaryTerm;
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::Value;
use crate::prelude::Result;

impl PrimaryTerm {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        match self {
            PrimaryTerm::Value(value) => Ok(value.eval_node()),
            PrimaryTerm::Path(path) => path.eval_node(record, table_alias),
            PrimaryTerm::List(list) => list.eval_node(record, table_alias),
            PrimaryTerm::Func(function) => function.eval_node(record, table_alias),
        }
    }
}
