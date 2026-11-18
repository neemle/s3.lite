//! PORT OF go-src/internal/s3select/sql/statement.go (348 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::s3select::jstream;
use crate::vendor::simdjson;

pub(crate) fn err_bad_limit_specified() -> Error { anyhow!("Limit value must be a positive integer") }

pub(crate) const BASE_TABLE_NAME: &str = "s3object";

// SelectStatement is the top level parsed and analyzed structure
#[derive(Debug, Default)]
pub struct SelectStatement {
    pub select_ast: Option<Box<Select>>,

    // Analysis result of the statement
    pub(crate) select_q_prop: QProp,

    // Result of parsing the limit clause if one is present
    // (otherwise -1)
    pub limit_value: i64,

    // Count of rows that have been output.
    pub output_count: i64,

    // Table alias
    pub table_alias: String,
}

// ParseSelectStatement - parses a select query from the given string
// and analyzes it.
// (Go returns (stmt, err) - here the stmt is only returned on success.)
pub fn parse_select_statement(text: &str) -> Result<SelectStatement> {
    let mut stmt = SelectStatement::default();
    let mut select_ast = Select::default();
    if let Err(err) = SQL_PARSER.parse_string(text, &mut select_ast) {
        return Err(err_query_parse_failure(err).into());
    }

    // Check if select is "SELECT s.* from S3Object s"
    if is_select_star_of_alias(&select_ast) {
        select_ast.expression.as_mut().unwrap().all = true;
    }

    // Check the parsed limit value
    stmt.limit_value = match parse_limit(select_ast.limit.as_deref()) {
        Ok(value) => value,
        Err(err) => {
            return Err(err_query_analysis_failure(err).into());
        }
    };

    // Analyze where clause
    analyze_where_clause(&select_ast)?;

    // Validate table name
    validate_table_name(select_ast.from.as_ref().unwrap())?;

    // Analyze main select expression
    stmt.select_q_prop = select_ast.expression.as_ref().unwrap().analyze(&select_ast);
    let mut err: Option<Error> = None;
    if let Some(qerr) = stmt.select_q_prop.err.take() {
        err = Some(err_query_analysis_failure(qerr).into());
    }

    // Set table alias
    stmt.table_alias = select_ast.from.as_ref().unwrap().as_.clone();
    // Remove quotes from column aliases
    strip_alias_quotes(&mut select_ast);
    stmt.select_ast = Some(Box::new(select_ast));
    match err {
        Some(error) => Err(error),
        None => Ok(stmt),
    }
}

// selectStarPath returns the path of the only column of `SELECT <path> FROM ...`, if that is all the query selects.
fn select_star_path(select_ast: &Select) -> Option<String> {
    let sel = select_ast.expression.as_ref()?;
    if sel.all || sel.expressions.len() != 1 {
        return None;
    }
    let ex = sel.expressions[0].expression.as_ref()?;
    if ex.and.len() != 1 || ex.and[0].condition.len() != 1 {
        return None;
    }
    let jp = ex.and[0].condition[0]
        .operand.as_ref()?
        .operand.as_ref()?
        .left.as_ref()?
        .left.as_ref()?
        .primary.as_ref()?
        .j_path_expr.as_ref()?;
    Some(jp.string())
}

// isSelectStarOfAlias - true for "SELECT s.* from S3Object s".
fn is_select_star_of_alias(select_ast: &Select) -> bool {
    select_star_path(select_ast).is_some_and(|path| path == format!("{}.*", select_ast.from.as_ref().unwrap().as_))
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

fn strip_alias_quotes(select_ast: &mut Select) {
    let Some(expression) = select_ast.expression.as_mut() else { return };
    for exp in expression.expressions.iter_mut() {
        if exp.as_.ends_with('\'') && exp.as_.starts_with('\'') && exp.as_.len() >= 2 {
            exp.as_ = exp.as_[1..exp.as_.len() - 1].to_string();
        }
    }
}

pub(crate) fn validate_table_name(from: &TableExpression) -> Result<()> {
    if from.table.as_ref().unwrap().base_key.as_ref().unwrap().string().to_lowercase() != BASE_TABLE_NAME.to_lowercase() {
        return Err(err_bad_table_name(anyhow!("table name must be `s3object`")).into());
    }

    if !from.table.as_ref().unwrap().path_expr.is_empty()
        && !from.table.as_ref().unwrap().path_expr[0].array_wildcard {
            return Err(err_bad_table_name(anyhow!("keypath table name is invalid - please check the service documentation")).into());
        }
    Ok(())
}

pub(crate) fn parse_limit(limit: Option<&LitValue>) -> Result<i64> {
    match limit {
        None => Ok(-1),
        Some(limit) if limit.int.is_none() => Err(err_bad_limit_specified()),
        Some(limit) => {
            // Go: int64(float64) of an out of range value is the x86-64 "integer indefinite" (math.MinInt64)
            let f = limit.int.unwrap();
            let bounded = if (-9.223372036854775808e18..9.223372036854775808e18).contains(&f) { f as i64 } else { i64::MIN };
            if bounded < 0 {
                return Err(err_bad_limit_specified());
            }
            Ok(bounded)
        }
    }
}

// recordsFromArray makes one record per array element.
fn records_from_array(input: &dyn Record, arr: &[Any]) -> Result<Vec<Box<dyn Record>>> {
    let mut recs: Vec<Box<dyn Record>> = Vec::with_capacity(arr.len());
    for value in arr.iter() {
        let mut tmp_rec = input.duplicate(None);
        tmp_rec.replace(value.clone())?;
        recs.push(tmp_rec);
    }
    Ok(recs)
}

fn eval_from_kvs(mut input: Box<dyn Record>, path: &[Arc<JSONPathElement>], raw_val: &Any) -> Result<Vec<Box<dyn Record>>> {
    let (txed_rec, _) = jsonpath_eval(path, raw_val)?;

    let kvs = if let Some(found) = txed_rec.as_ref().and_then(|any| any.downcast_ref::<jstream::KVS>()) {
        found.clone()
    } else if let Some(found) = txed_rec.as_ref().and_then(|any| any.downcast_ref::<Vec<Any>>()) {
        return records_from_array(&*input, found);
    } else {
        let mut k = jstream::KVS::default();
        k.0.push(jstream::KV { key: "_1".to_string(), value: any_to_json(&txed_rec) });
        k
    };

    input.replace(Some(Arc::new(kvs)))?;
    Ok(vec![input])
}

fn eval_from_object(mut input: Box<dyn Record>, path: &[Arc<JSONPathElement>], raw_val: &Any) -> Result<Vec<Box<dyn Record>>> {
    let (txed_rec, _) = jsonpath_eval(path, raw_val)?;

    if txed_rec.as_ref().is_some_and(|any| any.downcast_ref::<simdjson::Object>().is_some()) {
        input.replace(txed_rec.clone())?;
    } else if let Some(found) = txed_rec.as_ref().and_then(|any| any.downcast_ref::<Vec<Any>>()) {
        return records_from_array(&*input, found);
    } else {
        input.reset();
        // Go: &Value{value: v}; here the dynamic value is converted via jsonToValue.
        input = input.set("_1", json_to_value(&txed_rec)?)?;
    }
    Ok(vec![input])
}

impl SelectStatement {
    // EvalFrom evaluates the From clause on the input record. It only
    // applies to JSON input data format (currently).
    pub(crate) fn eval_from(&self, format: &str, input: Box<dyn Record>) -> Result<Vec<Box<dyn Record>>> {
        let from = self.select_ast.as_ref().unwrap().from.as_ref().unwrap();
        if !from.has_keypath() {
            return Ok(vec![input]);
        }
        let (_, raw_val) = input.raw();

        if format != "json" {
            return Err(err_data_source(anyhow!("path not supported")).into());
        }
        let path_expr = &from.table.as_ref().unwrap().path_expr;
        let is_kvs = raw_val.as_ref().is_some_and(|any| any.downcast_ref::<jstream::KVS>().is_some());
        let is_obj = raw_val.as_ref().is_some_and(|any| any.downcast_ref::<simdjson::Object>().is_some());
        if is_kvs {
            eval_from_kvs(input, &path_expr[1..], &raw_val)
        } else if is_obj {
            eval_from_object(input, &path_expr[1..], &raw_val)
        } else {
            Err(err_data_source(anyhow!("unexpected non JSON input")).into())
        }
    }

    // IsAggregated returns if the statement involves SQL aggregation
    pub(crate) fn is_aggregated(&self) -> bool {
        self.select_q_prop.is_aggregation
    }

    // AggregateResult - returns the aggregated result after all input
    // records have been processed. Applies only to aggregation queries.
    // (Rust: the resulting record is returned since Set consumes the Box.)
    pub(crate) fn aggregate_result(&self, output: Box<dyn Record>) -> Result<Box<dyn Record>> {
        let mut output = output;
        for (i, expr) in self.select_ast.as_ref().unwrap().expression.as_ref().unwrap().expressions.iter().enumerate() {
            let value = expr.eval_node(None, &self.table_alias)?;
            if expr.as_ != "" {
                output = output.set(&expr.as_, value)?;
            } else {
                output = output.set(&format!("_{}", i + 1), value)?;
            }
        }
        Ok(output)
    }

    pub(crate) fn is_passing_where_clause(&self, input: &dyn Record) -> Result<bool> {
        if self.select_ast.as_ref().unwrap().where_.is_none() {
            return Ok(true);
        }
        let value = self.select_ast.as_ref().unwrap().where_.as_ref().unwrap().eval_node(Some(input), &self.table_alias)?;

        match value.to_bool() {
            Some(passing) => Ok(passing),
            None => Err(anyhow!("WHERE expression did not return bool")),
        }
    }

    // AggregateRow - aggregates the input record. Applies only to
    // aggregation queries.
    pub(crate) fn aggregate_row(&self, input: &dyn Record) -> Result<()> {
        let ok = self.is_passing_where_clause(input)?;
        if !ok {
            return Ok(());
        }

        for expr in self.select_ast.as_ref().unwrap().expression.as_ref().unwrap().expressions.iter() {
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

        if self.select_ast.as_ref().unwrap().expression.as_ref().unwrap().all {
            // Return the input record for `SELECT * FROM
            // .. WHERE ..`

            // Update count of records output.
            self.output_count += 1;

            return Ok(Some(input.duplicate(Some(output))));
        }

        for (i, expr) in self.select_ast.as_ref().unwrap().expression.as_ref().unwrap().expressions.iter().enumerate() {
            let value = expr.eval_node(Some(input), &self.table_alias)?;

            // Pick output column names
            let (comp, okc) = get_last_keypath_component(expr.expression.as_ref().unwrap());
            if expr.as_ != "" {
                output = output.set(&expr.as_, value)?;
            } else if okc {
                output = output.set(&comp, value)?;
            } else {
                output = output.set(&format!("_{}", i + 1), value)?;
            }
        }

        // Update count of records output.
        self.output_count += 1;

        Ok(Some(output))
    }

    // LimitReached - returns true if the number of records output has
    // reached the value of the `LIMIT` clause.
    pub(crate) fn limit_reached(&self) -> bool {
        if self.limit_value == -1 {
            return false;
        }
        self.output_count >= self.limit_value
    }
}
