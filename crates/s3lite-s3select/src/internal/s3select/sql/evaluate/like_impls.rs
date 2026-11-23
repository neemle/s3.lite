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
use crate::internal::s3select::sql::evaluate::err_like::{err_like_invalid_escape, like_text};

impl Like {
pub(super) fn eval_like_node(&self, record: Option<&dyn Record>, arg: &mut Value, table_alias: &str) -> Result<Box<Value>> {
        let text = like_text(arg)?;

        let pattern = like_text(&mut *self.pattern.eval_node(record, table_alias)?)?;

        if let Some(escape) = self.escape_char.as_ref() {
            let escape = like_text(&mut *escape.eval_node(record, table_alias)?)?;
            if escape.chars().count() > 1 {
                let error = err_like_invalid_escape();
                return Err(err_like_invalid_inputs(error).into());
            }
        }

        // the escape character is evaluated and checked, but Go matches with the zero rune whatever it is
        let match_result = eval_sql_like(&text, &pattern, RUNE_ZERO)?;

        Ok(from_bool(match_result != self.not))
    }
}
