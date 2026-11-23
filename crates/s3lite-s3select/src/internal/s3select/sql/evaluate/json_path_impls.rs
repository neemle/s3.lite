use crate::internal::s3select::sql::analysis::err_invalid_keypath;
use crate::internal::s3select::sql::errors::err_like_invalid_inputs;
use crate::internal::s3select::sql::jsonpath::{PathNode, Shape, jsonpath_eval};
use crate::internal::s3select::sql::parser::{
    AliasedExpression, AndCondition, Between, Condition, ConditionOperand, ConditionRHS,
    Expression, In, JSONPath, JSONPathElement, Like, ListExpr, LitValue, MultOp, ObjectKey,
    Operand, PrimaryTerm, UnaryTerm,
};
use crate::internal::s3select::sql::record::{Fields, Record};
use crate::internal::s3select::sql::statement::BASE_TABLE_NAME;
use crate::internal::s3select::sql::stringfuncs::{RUNE_ZERO, eval_sql_like};
use crate::internal::s3select::sql::value::{
    CmpOp, Value, ValueData, err_arith_mismatched_types, from_array, from_bool, from_bytes,
    from_float, from_int, from_missing, from_null, from_string, infer_type_as_string,
    infer_type_for_arith_op, infer_types_for_cmp,
};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::sql::evaluate::err_like::json_to_value;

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
                // Go indexes the last element of the path: a path of nothing but the table name is a runtime panic
                let Some(last) = path_expr.last() else {
                    return Err(Error::new(crate::internal::s3select::GoPanic("runtime error: index out of range [-1]".to_string())));
                };
                let JSONPathElement::Key(key) = &**last else { return Err(err_invalid_keypath()) };
                columns.get_value(key.key_string())
            }
        }
    }
}
