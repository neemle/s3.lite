use crate::internal::s3select::sql::analysis::err_invalid_keypath;
use crate::internal::s3select::sql::jsonpath::{PathNode, jsonpath_eval};
use crate::internal::s3select::sql::parser::{
    JSONPath, JSONPathElement, ObjectKey,
};
use crate::internal::s3select::sql::record::{Fields, Record};
use crate::internal::s3select::sql::statement::BASE_TABLE_NAME;
use crate::internal::s3select::sql::value::Value;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::sql::evaluate::json_to_value;

impl JSONPath {
pub(crate) fn eval_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<Box<Value>> {
        let alias = if table_alias.is_empty() { BASE_TABLE_NAME } else { table_alias };
        let path_expr = self.strip_table_alias(alias);
        // (aggregated results are evaluated without a record: they have no paths)
        let record = record.expect("a record is evaluated against a path");
        match record.fields() {
            Fields::Object(kvs) => {
                let path_expr = if path_expr.is_empty() {
                    vec![Arc::new(JSONPathElement::Key(ObjectKey::Id(self.base_key.clone())))]
                } else {
                    path_expr
                };

                let result = jsonpath_eval(&path_expr, PathNode::Record(kvs))?;

                Ok(json_to_value(result))
            }
            Fields::Columns(columns) => {
                // The reference indexes the last element of the path: a path of nothing but the table name is a
                // runtime panic
                let Some(last) = path_expr.last() else {
                    return Err(Error::new(crate::internal::s3select::RuntimeFault("runtime error: index out of range [-1]".to_string())));
                };
                let JSONPathElement::Key(key) = &**last else { return Err(err_invalid_keypath()) };
                columns.get_value(key.key_string())
            }
        }
    }
}
