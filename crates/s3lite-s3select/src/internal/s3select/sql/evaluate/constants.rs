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

pub(crate) const FLOAT_CMP_TOLERANCE: f64 = 0.000001;
