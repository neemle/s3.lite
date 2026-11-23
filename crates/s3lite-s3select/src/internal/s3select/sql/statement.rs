//! PORT OF go-src/internal/s3select/sql/statement.go (348 lines)
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::internal::s3select::sql::{evaluate, value};
use crate::internal::s3select::sql::errors::{
    err_bad_table_name, err_data_source, err_query_analysis_failure, err_query_parse_failure,
};
use crate::internal::s3select::sql::jsonpath::{PathNode, Shape, jsonpath_eval};
use crate::internal::s3select::sql::parser::{JSONPathElement, LitValue, SQL_PARSER, Select, TableExpression};
use crate::internal::s3select::sql::record::{Record, SELECT_FMT_JSON};
use crate::internal::s3select::sql::utils::get_last_keypath_component;
use crate::prelude::{Error, Result};
use std::sync::Arc;
use base64::Engine as _;

use crate::internal::s3select::json;
use crate::internal::s3select::jstream;

pub(crate) fn err_bad_limit_specified() -> Error { anyhow!("Limit value must be a positive integer") }

pub(crate) const BASE_TABLE_NAME: &str = "s3object";

// SelectStatement is the top level parsed and analyzed structure
#[derive(Debug, Clone)]
pub(crate) struct SelectStatement {
    select_ast: Select,

    // Analysis result of the statement: whether it aggregates the rows
    aggregated: bool,

    // Result of parsing the limit clause, if one is present
    limit: Option<i64>,

    // Count of rows that have been output.
    output_count: i64,

    // Table alias
    table_alias: String,
}

// ParseSelectStatement - parses a select query from the given string
// and analyzes it.
// (Go returns (stmt, err) - here the stmt is only returned on success.)
pub(crate) fn parse_select_statement(text: &str) -> Result<SelectStatement> {
    let mut select_ast = SQL_PARSER.parse_string(text).map_err(err_query_parse_failure)?;

    // Check if select is "SELECT s.* from S3Object s"
    if is_select_star_of_alias(&select_ast) {
        select_ast.expression.all = true;
    }

    // Check the parsed limit value
    let limit = parse_limit(select_ast.limit.as_ref()).map_err(err_query_analysis_failure)?;

    // Analyze where clause
    analyze_where_clause(&select_ast)?;

    // Validate table name
    validate_table_name(&select_ast.from)?;

    // Analyze main select expression
    let select_q_prop = select_ast.expression.analyze(&select_ast);
    if let Some(error) = select_q_prop.err {
        return Err(err_query_analysis_failure(error).into());
    }

    Ok(SelectStatement {
        table_alias: select_ast.from.as_.clone(),
        select_ast,
        aggregated: select_q_prop.is_aggregation,
        limit,
        output_count: 0,
    })
}

// isSelectStarOfAlias - true for "SELECT s.* from S3Object s".
fn is_select_star_of_alias(select_ast: &Select) -> bool {
    let [column] = select_ast.expression.expressions.as_slice() else { return false };
    column.expression.single_path().is_some_and(|path| path.string() == format!("{}.*", select_ast.from.as_))
}

fn analyze_where_clause(select_ast: &Select) -> Result<()> {
    let Some(where_clause) = select_ast.where_.as_ref() else { return Ok(()) };
    let where_q_prop = where_clause.analyze(select_ast);
    if let Some(werr) = where_q_prop.err {
        return Err(err_query_analysis_failure(anyhow!("Where clause error: {werr}")).into());
    }
    if where_q_prop.is_aggregation {
        return Err(err_query_analysis_failure(anyhow!("WHERE clause cannot have an aggregation")).into());
    }
    Ok(())
}

pub(crate) fn validate_table_name(from: &TableExpression) -> Result<()> {
    if from.table.base_key.0.to_lowercase() != BASE_TABLE_NAME {
        return Err(err_bad_table_name(anyhow!("table name must be `s3object`")).into());
    }

    if let Some(first) = from.table.path_expr.first() {
        if !matches!(**first, JSONPathElement::ArrayWildcard) {
            return Err(err_bad_table_name(anyhow!("keypath table name is invalid - please check the service documentation")).into());
        }
    }
    Ok(())
}

pub(crate) fn parse_limit(limit: Option<&LitValue>) -> Result<Option<i64>> {
    match limit {
        None => Ok(None),
        // Go: int64(float64) of an out of range value is the x86-64 "integer indefinite" (math.MinInt64), which is
        // refused like a negative limit (the literal has no sign: only that one is negative)
        Some(LitValue::Int(limit)) if *limit < 9.223372036854775808e18 => Ok(Some(*limit as i64)),
        Some(_) => Err(err_bad_limit_specified()),
    }
}

// the JSON record of the fields (a FROM path makes new rows out of the input record)
fn json_record(kvs: jstream::KVS) -> Box<dyn Record> {
    Box::new(json::Record { kvs, select_format: SELECT_FMT_JSON })
}

// fmt's %T of what a row of a FROM path cannot be made of
fn go_type_name(shape: &Shape) -> &'static str {
    match shape {
        // (an object is a row: it never gets here)
        Shape::Items(_) | Shape::Object(_) => "[]interface {}",
        Shape::Missing => "sql.Missing",
        Shape::Scalar(serde_json::Value::String(_)) => "string",
        Shape::Scalar(serde_json::Value::Bool(_)) => "bool",
        // (the JSON numbers are all floats, as in Go)
        Shape::Scalar(serde_json::Value::Number(_)) => "float64",
        Shape::Scalar(_) => "<nil>",
    }
}

// the row of an element of the array a FROM path found: elements must be objects
fn element_record(element: PathNode) -> Result<Box<dyn Record>> {
    match element.shape() {
        Shape::Object(kvs) => Ok(json_record(kvs)),
        other => Err(anyhow!("cannot replace internal data in json record with type {}", go_type_name(&other))),
    }
}

fn eval_from_kvs(root: &jstream::KVS, path: &[Arc<JSONPathElement>]) -> Result<Vec<Box<dyn Record>>> {
    let found = jsonpath_eval(path, PathNode::Record(root))?;

    Ok(match found.shape() {
        Shape::Object(kvs) => vec![json_record(kvs)],
        Shape::Items(items) => items.into_iter().map(element_record).collect::<Result<Vec<_>>>()?,
        // the value of a path that is not an object is the one column of the row
        Shape::Scalar(value) => vec![json_record(jstream::KVS(vec![jstream::KV { key: "_1".to_string(), value }]))],
        Shape::Missing => vec![json_record(jstream::KVS(vec![jstream::KV { key: "_1".to_string(), value: serde_json::json!({}) }]))],
    })
}

impl SelectStatement {
    // EvalFrom evaluates the From clause on the input record. It only
    // applies to JSON input data format (currently).
    pub(crate) fn eval_from(&self, input: Box<dyn Record>) -> Result<Vec<Box<dyn Record>>> {
        let from = &self.select_ast.from;
        if !from.has_keypath() {
            return Ok(vec![input]);
        }
        let Some(root) = input.json_kvs() else {
            return Err(err_data_source(anyhow!("path not supported")).into());
        };
        eval_from_kvs(root, &from.table.path_expr[1..])
    }

    // IsAggregated returns if the statement involves SQL aggregation
    pub(crate) fn is_aggregated(&self) -> bool {
        self.aggregated
    }

    // AggregateResult - returns the aggregated result after all input
    // records have been processed. Applies only to aggregation queries.
    // (Rust: the resulting record is returned since Set consumes the Box.)
    pub(crate) fn aggregate_result(&self, output: Box<dyn Record>) -> Result<Box<dyn Record>> {
        let mut output = output;
        for (i, expr) in self.select_ast.expression.expressions.iter().enumerate() {
            let value = expr.eval_node(None, &self.table_alias)?;
            if expr.as_.is_empty() {
                output = output.set(&format!("_{}", i + 1), value);
            } else {
                output = output.set(&expr.as_, value);
            }
        }
        Ok(output)
    }

    pub(crate) fn is_passing_where_clause(&self, input: &dyn Record) -> Result<bool> {
        let Some(where_clause) = self.select_ast.where_.as_ref() else { return Ok(true) };
        let value = where_clause.eval_node(Some(input), &self.table_alias)?;

        value.to_bool().ok_or_else(|| anyhow!("WHERE expression did not return bool"))
    }

    // AggregateRow - aggregates the input record. Applies only to
    // aggregation queries.
    pub(crate) fn aggregate_row(&self, input: &dyn Record) -> Result<()> {
        let ok = self.is_passing_where_clause(input)?;
        if !ok {
            return Ok(());
        }

        for expr in self.select_ast.expression.expressions.iter() {
            expr.aggregate_row(Some(input), &self.table_alias)?;
        }
        Ok(())
    }

    // Eval - evaluates the Select statement for the given record. It
    // applies only to non-aggregation queries.
    // The function returns whether the statement passed the WHERE clause and should be outputted.
    // (Ok(None) is Go's nil record.)
    pub fn evaluate(&mut self, input: &dyn Record, output: Box<dyn Record>) -> Result<Option<Box<dyn Record>>> {
        let mut output = output;
        let ok = self.is_passing_where_clause(input)?;
        if !ok {
            // Either error or row did not pass where clause
            return Ok(None);
        }

        if self.select_ast.expression.all {
            // Return the input record for `SELECT * FROM
            // .. WHERE ..`

            // Update count of records output.
            self.output_count += 1;

            return Ok(Some(input.duplicate(Some(output))));
        }

        for (i, expr) in self.select_ast.expression.expressions.iter().enumerate() {
            let value = expr.eval_node(Some(input), &self.table_alias)?;

            // Pick output column names
            let name = if !expr.as_.is_empty() {
                expr.as_.clone()
            } else {
                get_last_keypath_component(&expr.expression).unwrap_or_else(|| format!("_{}", i + 1))
            };
            output = output.set(&name, value);
        }

        // Update count of records output.
        self.output_count += 1;

        Ok(Some(output))
    }

    // LimitReached - returns true if the number of records output has
    // reached the value of the `LIMIT` clause.
    pub(crate) fn limit_reached(&self) -> bool {
        self.limit.is_some_and(|limit| self.output_count >= limit)
    }
}
