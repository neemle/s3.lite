//! PORT OF go-src/internal/s3select/sql/statement.go (348 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

use crate::internal::s3select::jstream;
use crate::vendor::simdjson;

pub fn errBadLimitSpecified() -> Error { anyhow!("Limit value must be a positive integer") }

pub const baseTableName: &str = "s3object";

// SelectStatement is the top level parsed and analyzed structure
#[derive(Debug, Default)]
pub struct SelectStatement {
    pub selectAST: Option<Box<Select>>,

    // Analysis result of the statement
    pub selectQProp: qProp,

    // Result of parsing the limit clause if one is present
    // (otherwise -1)
    pub limitValue: i64,

    // Count of rows that have been output.
    pub outputCount: i64,

    // Table alias
    pub tableAlias: String,
}

// ParseSelectStatement - parses a select query from the given string
// and analyzes it.
// (Go returns (stmt, err) - here the stmt is only returned on success.)
pub fn ParseSelectStatement(s: &str) -> Result<SelectStatement> {
    let mut stmt = SelectStatement::default();
    let mut selectAST = Select::default();
    if let Err(err) = SQLParser.ParseString(s, &mut selectAST) {
        return Err(errQueryParseFailure(err).into());
    }

    // Check if select is "SELECT s.* from S3Object s"
    let selStar: bool = (|| -> Option<bool> {
        let sel = selectAST.Expression.as_ref()?;
        if !sel.All && sel.Expressions.len() == 1 {
            let ex = sel.Expressions[0].Expression.as_ref()?;
            if ex.And.len() == 1 && ex.And[0].Condition.len() == 1 {
                let jp = ex.And[0].Condition[0]
                    .Operand.as_ref()?
                    .Operand.as_ref()?
                    .Left.as_ref()?
                    .Left.as_ref()?
                    .Primary.as_ref()?
                    .JPathExpr.as_ref()?;
                if jp.String() == format!("{}.*", selectAST.From.as_ref().unwrap().As) {
                    return Some(true);
                }
            }
        }
        Some(false)
    })()
    .unwrap_or(false);
    if selStar {
        selectAST.Expression.as_mut().unwrap().All = true;
    }

    // Check the parsed limit value
    stmt.limitValue = match parseLimit(selectAST.Limit.as_deref()) {
        Ok(v) => v,
        Err(err) => {
            return Err(errQueryAnalysisFailure(err).into());
        }
    };

    // Analyze where clause
    if selectAST.Where.is_some() {
        let whereQProp = selectAST.Where.as_ref().unwrap().analyze(&selectAST);
        if whereQProp.err.is_some() {
            let err = errQueryAnalysisFailure(anyhow!("Where clause error: {}", whereQProp.err.unwrap()));
            return Err(err.into());
        }

        if whereQProp.isAggregation {
            let err = errQueryAnalysisFailure(anyhow!("WHERE clause cannot have an aggregation"));
            return Err(err.into());
        }
    }

    // Validate table name
    validateTableName(selectAST.From.as_ref().unwrap())?;

    // Analyze main select expression
    stmt.selectQProp = selectAST.Expression.as_ref().unwrap().analyze(&selectAST);
    let mut err: Option<Error> = None;
    if stmt.selectQProp.err.is_some() {
        // err = stmt.selectQProp.err (the Error is not Clone: re-create from its message)
        err = Some(errQueryAnalysisFailure(crate::internal::ioutil::OwnedError(stmt.selectQProp.err.as_ref().unwrap())).into());
    }

    // Set table alias
    stmt.tableAlias = selectAST.From.as_ref().unwrap().As.clone();
    // Remove quotes from column aliases
    if selectAST.Expression.is_some() {
        for exp in selectAST.Expression.as_mut().unwrap().Expressions.iter_mut() {
            if exp.As.ends_with('\'') && exp.As.starts_with('\'') && exp.As.len() >= 2 {
                exp.As = exp.As[1..exp.As.len() - 1].to_string();
            }
        }
    }
    stmt.selectAST = Some(Box::new(selectAST));
    match err {
        Some(e) => Err(e),
        None => Ok(stmt),
    }
}

pub fn validateTableName(from: &TableExpression) -> Result<()> {
    if from.Table.as_ref().unwrap().BaseKey.as_ref().unwrap().String().to_lowercase() != baseTableName.to_lowercase() {
        return Err(errBadTableName(anyhow!("table name must be `s3object`")).into());
    }

    if from.Table.as_ref().unwrap().PathExpr.len() > 0 {
        if !from.Table.as_ref().unwrap().PathExpr[0].ArrayWildcard {
            return Err(errBadTableName(anyhow!("keypath table name is invalid - please check the service documentation")).into());
        }
    }
    Ok(())
}

pub fn parseLimit(v: Option<&LitValue>) -> Result<i64> {
    match v {
        None => Ok(-1),
        Some(v) if v.Int.is_none() => Err(errBadLimitSpecified()),
        Some(v) => {
            // Go: int64(float64) of an out of range value is the x86-64 "integer indefinite" (math.MinInt64)
            let f = v.Int.unwrap();
            let r = if f >= -9.223372036854775808e18 && f < 9.223372036854775808e18 { f as i64 } else { i64::MIN };
            if r < 0 {
                return Err(errBadLimitSpecified());
            }
            Ok(r)
        }
    }
}

impl SelectStatement {
    // EvalFrom evaluates the From clause on the input record. It only
    // applies to JSON input data format (currently).
    pub fn EvalFrom(&self, format: &str, input: Box<dyn Record>) -> Result<Vec<Box<dyn Record>>> {
        let mut input = input;
        let from = self.selectAST.as_ref().unwrap().From.as_ref().unwrap();
        if !from.HasKeypath() {
            return Ok(vec![input]);
        }
        let (_, rawVal) = input.Raw();

        if format != "json" {
            return Err(errDataSource(anyhow!("path not supported")).into());
        }
        let pathExpr = &from.Table.as_ref().unwrap().PathExpr;
        let isKVS = rawVal.as_ref().map(|a| a.downcast_ref::<jstream::KVS>().is_some()).unwrap_or(false);
        let isObj = rawVal.as_ref().map(|a| a.downcast_ref::<simdjson::Object>().is_some()).unwrap_or(false);
        if isKVS {
            let (txedRec, _) = jsonpathEval(&pathExpr[1..], &rawVal)?;

            let kvs: jstream::KVS;
            let txed = txedRec.clone();
            if let Some(v) = txed.as_ref().and_then(|a| a.downcast_ref::<jstream::KVS>()) {
                kvs = v.clone();
            } else if let Some(v) = txed.as_ref().and_then(|a| a.downcast_ref::<Vec<any>>()) {
                let mut recs: Vec<Box<dyn Record>> = Vec::with_capacity(v.len());
                for val in v.iter() {
                    let mut tmpRec = input.Clone(None);
                    tmpRec.Replace(val.clone())?;
                    recs.push(tmpRec);
                }
                return Ok(recs);
            } else {
                let mut k = jstream::KVS::default();
                k.0.push(jstream::KV { Key: "_1".to_string(), Value: AnyToJSON(&txedRec) });
                kvs = k;
            }

            input.Replace(Some(Arc::new(kvs)))?;

            return Ok(vec![input]);
        } else if isObj {
            let (txedRec, _) = jsonpathEval(&pathExpr[1..], &rawVal)?;

            let txed = txedRec.clone();
            if let Some(v) = txed.as_ref().and_then(|a| a.downcast_ref::<simdjson::Object>()) {
                input.Replace(txedRec.clone())?;
            } else if let Some(v) = txed.as_ref().and_then(|a| a.downcast_ref::<Vec<any>>()) {
                let mut recs: Vec<Box<dyn Record>> = Vec::with_capacity(v.len());
                for val in v.iter() {
                    let mut tmpRec = input.Clone(None);
                    tmpRec.Replace(val.clone())?;
                    recs.push(tmpRec);
                }
                return Ok(recs);
            } else {
                input.Reset();
                // Go: &Value{value: v}; here the dynamic value is converted via jsonToValue.
                input = input.Set("_1", jsonToValue(&txedRec)?)?;
            }
            return Ok(vec![input]);
        }
        Err(errDataSource(anyhow!("unexpected non JSON input")).into())
    }

    // IsAggregated returns if the statement involves SQL aggregation
    pub fn IsAggregated(&self) -> bool {
        self.selectQProp.isAggregation
    }

    // AggregateResult - returns the aggregated result after all input
    // records have been processed. Applies only to aggregation queries.
    // (Rust: the resulting record is returned since Set consumes the Box.)
    pub fn AggregateResult(&self, output: Box<dyn Record>) -> Result<Box<dyn Record>> {
        let mut output = output;
        for (i, expr) in self.selectAST.as_ref().unwrap().Expression.as_ref().unwrap().Expressions.iter().enumerate() {
            let v = expr.evalNode(None, &self.tableAlias)?;
            if expr.As != "" {
                output = output.Set(&expr.As, v)?;
            } else {
                output = output.Set(&format!("_{}", i + 1), v)?;
            }
        }
        Ok(output)
    }

    pub fn isPassingWhereClause(&self, input: &dyn Record) -> Result<bool> {
        if self.selectAST.as_ref().unwrap().Where.is_none() {
            return Ok(true);
        }
        let value = self.selectAST.as_ref().unwrap().Where.as_ref().unwrap().evalNode(Some(input), &self.tableAlias)?;

        match value.ToBool() {
            Some(b) => Ok(b),
            None => Err(anyhow!("WHERE expression did not return bool")),
        }
    }

    // AggregateRow - aggregates the input record. Applies only to
    // aggregation queries.
    pub fn AggregateRow(&self, input: &dyn Record) -> Result<()> {
        let ok = self.isPassingWhereClause(input)?;
        if !ok {
            return Ok(());
        }

        for expr in self.selectAST.as_ref().unwrap().Expression.as_ref().unwrap().Expressions.iter() {
            expr.aggregateRow(Some(input), &self.tableAlias)?;
        }
        Ok(())
    }

    // Eval - evaluates the Select statement for the given record. It
    // applies only to non-aggregation queries.
    // The function returns whether the statement passed the WHERE clause and should be outputted.
    // (Ok(None) is Go's nil record.)
    pub fn Eval(&mut self, input: &dyn Record, output: Box<dyn Record>) -> Result<Option<Box<dyn Record>>> {
        let mut output = output;
        let ok = self.isPassingWhereClause(input)?;
        if !ok {
            // Either error or row did not pass where clause
            return Ok(None);
        }

        if self.selectAST.as_ref().unwrap().Expression.as_ref().unwrap().All {
            // Return the input record for `SELECT * FROM
            // .. WHERE ..`

            // Update count of records output.
            self.outputCount += 1;

            return Ok(Some(input.Clone(Some(output))));
        }

        for (i, expr) in self.selectAST.as_ref().unwrap().Expression.as_ref().unwrap().Expressions.iter().enumerate() {
            let v = expr.evalNode(Some(input), &self.tableAlias)?;

            // Pick output column names
            let (comp, okc) = getLastKeypathComponent(expr.Expression.as_ref().unwrap());
            if expr.As != "" {
                output = output.Set(&expr.As, v)?;
            } else if okc {
                output = output.Set(&comp, v)?;
            } else {
                output = output.Set(&format!("_{}", i + 1), v)?;
            }
        }

        // Update count of records output.
        self.outputCount += 1;

        Ok(Some(output))
    }

    // LimitReached - returns true if the number of records output has
    // reached the value of the `LIMIT` clause.
    pub fn LimitReached(&self) -> bool {
        if self.limitValue == -1 {
            return false;
        }
        self.outputCount >= self.limitValue
    }
}
