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
