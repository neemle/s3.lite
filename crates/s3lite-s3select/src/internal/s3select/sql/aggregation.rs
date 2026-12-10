#![warn(unused_must_use)]
use crate::internal::s3select::sql::parser::{
    AliasedExpression, Condition, ConditionOperand, ConditionRHS, Expression, FuncExpr, In,
    ListExpr, MultOp, Operand, PrimaryTerm,
};
use crate::internal::s3select::sql::record::Record;
use crate::internal::s3select::sql::value::{Value, from_float, from_int, from_null};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::cell::RefCell;

pub(crate) fn err_non_numeric_arg(fn_str: &str) -> Error {
    anyhow!("{fn_str}() requires a numeric argument")
}

// AggKind is the aggregation function of an `Aggregate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AggKind {
    Avg,
    Max,
    Min,
    Sum,
}

impl AggKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            AggKind::Avg => "AVG",
            AggKind::Max => "MAX",
            AggKind::Min => "MIN",
            AggKind::Sum => "SUM",
        }
    }
}

// AggVal is the running state of an aggregation.
#[derive(Debug, Clone)]
pub(crate) enum AggVal {
    // the sum of the values (AVG divides it by the number of them)
    Sum { sum: f64, count: i64 },
    // the minimum or the maximum of the values and whether there was one at all
    Extreme { value: Box<Value>, seen: bool },
}

// Aggregate is the call of an aggregation function with its running state.
#[derive(Debug, Clone)]
pub(crate) struct Aggregate {
    pub kind: AggKind,
    // the arguments of the call (the analysis checks that there is exactly one)
    pub args: Vec<Expression>,
    pub state: RefCell<AggVal>,
}

impl Aggregate {
    fn new(kind: AggKind, args: Vec<Expression>) -> Aggregate {
        let state = match kind {
            AggKind::Avg | AggKind::Sum => AggVal::Sum { sum: 0.0, count: 0 },
            AggKind::Min | AggKind::Max => AggVal::Extreme { value: from_int(0), seen: false },
        };
        Aggregate { kind, args, state: RefCell::new(state) }
    }

    pub(crate) fn avg(args: Vec<Expression>) -> Aggregate {
        Aggregate::new(AggKind::Avg, args)
    }

    pub(crate) fn max(args: Vec<Expression>) -> Aggregate {
        Aggregate::new(AggKind::Max, args)
    }

    pub(crate) fn min(args: Vec<Expression>) -> Aggregate {
        Aggregate::new(AggKind::Min, args)
    }

    pub(crate) fn sum(args: Vec<Expression>) -> Aggregate {
        Aggregate::new(AggKind::Sum, args)
    }

    // evalAggregationNode - performs partial computation using the
    // current row and stores the result.
    fn eval_aggregation_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        // Evaluate the (only) argument. E.g. the column or field does not exist in the record - in all such
        // cases the aggregation is not updated.
        let mut arg_val = self.args[0].eval_node(record, table_alias)?;
        if arg_val.is_null() {
            return Ok(());
        }
        // All aggregation functions, except COUNT require a numeric argument.
        // Here, we diverge from Amazon S3 behavior by inferring untyped values are numbers.
        self.infer_numeric_arg(&mut arg_val)?;
        match &mut *self.state.borrow_mut() {
            AggVal::Sum { sum, count } => {
                *count += 1;
                // Convert to float.
                *sum += arg_val.to_float().unwrap_or(0.0);
            }
            AggVal::Extreme { value, seen } => {
                // Mark that we have seen one non-null value.
                let is_first_row = !std::mem::replace(seen, true);
                value.minmax(&arg_val, self.kind == AggKind::Max, is_first_row);
            }
        }
        Ok(())
    }

    fn infer_numeric_arg(&self, arg_val: &mut Value) -> Result<()> {
        if arg_val.is_numeric() {
            return Ok(());
        }
        if let Some(i) = arg_val.bytes_to_int() {
            arg_val.set_int(i);
        } else if let Some(f) = arg_val.bytes_to_float() {
            arg_val.set_float(f);
        } else {
            return Err(err_non_numeric_arg(self.kind.name()));
        }
        Ok(())
    }

    // getAggregate - called after calling aggregateRow() on each input row, to calculate the final aggregate result.
    pub(crate) fn get_aggregate(&self) -> Box<Value> {
        match &*self.state.borrow() {
            // No rows were seen by AVG.
            AggVal::Sum { count: 0, .. } if self.kind == AggKind::Avg => from_null(),
            AggVal::Sum { sum, count } if self.kind == AggKind::Avg => from_float(sum / *count as f64),
            // TODO: check if returning 0 when no rows were seen by SUM is expected behavior.
            AggVal::Sum { sum, .. } => from_float(*sum),
            // No rows seen by MIN/MAX yields null.
            AggVal::Extreme { value, seen } => if *seen { value.clone() } else { from_null() },
        }
    }
}

impl AliasedExpression {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.expression.aggregate_row(record, table_alias)
    }
}

impl Expression {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        for and in self.and.iter() {
            for condition in and.condition.iter() {
                condition.aggregate_row(record, table_alias)?;
            }
        }
        Ok(())
    }
}

impl ListExpr {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.elements.iter().try_for_each(|element| element.aggregate_row(record, table_alias))
    }
}

impl Condition {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        match self {
            Condition::Operand(operand) => operand.aggregate_row(record, table_alias),
            Condition::Not(condition) => condition.aggregate_row(record, table_alias),
        }
    }
}

impl ConditionOperand {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.operand.aggregate_row(record, table_alias).and_then(|()| match &self.condition_rhs {
            // (a path in a statement that aggregates is refused by the analysis)
            None | Some(ConditionRHS::In(In::Path(_))) => Ok(()),
            Some(ConditionRHS::Compare(compare)) => compare.operand.aggregate_row(record, table_alias),
            Some(ConditionRHS::Between(between)) => between.start.aggregate_row(record, table_alias).and_then(|()| between.end.aggregate_row(record, table_alias)),
            Some(ConditionRHS::In(In::List(list))) => list.aggregate_row(record, table_alias),
            Some(ConditionRHS::Like(like)) => like.pattern.aggregate_row(record, table_alias).and_then(|()| match &like.escape_char {
                Some(escape) => escape.aggregate_row(record, table_alias),
                None => Ok(()),
            }),
        })
    }
}

impl Operand {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.left.aggregate_row(record, table_alias).and_then(|()| self.right.iter().try_for_each(|(_, term)| term.aggregate_row(record, table_alias)))
    }
}

impl MultOp {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.left.term.aggregate_row(record, table_alias).and_then(|()| self.right.iter().try_for_each(|(_, term)| term.term.aggregate_row(record, table_alias)))
    }
}

impl PrimaryTerm {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        match self {
            PrimaryTerm::Value(_) | PrimaryTerm::Path(_) => Ok(()),
            PrimaryTerm::List(list) => list.aggregate_row(record, table_alias),
            PrimaryTerm::Func(function) => function.aggregate_row(record, table_alias),
        }
    }
}

fn count_present(argument: &Expression, count: &RefCell<i64>, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
    // the rows with a value (e.g. the column or field does not exist in the record - in all such cases
    // the aggregation is not updated)
    if !argument.eval_node(record, table_alias)?.is_null() {
        *count.borrow_mut() += 1;
    }
    Ok(())
}

impl FuncExpr {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        let primary = |term: &PrimaryTerm| term.aggregate_row(record, table_alias);
        let operand = |operand: &Operand| operand.aggregate_row(record, table_alias);
        let expression = |expression: &Expression| expression.aggregate_row(record, table_alias);
        match self {
            FuncExpr::CountStar(count) => {
                *count.borrow_mut() += 1;
                Ok(())
            }
            FuncExpr::Count(argument, count) => count_present(argument, count, record, table_alias),
            FuncExpr::Aggregate(aggregate) => aggregate.eval_aggregation_node(record, table_alias),
            FuncExpr::Simple(_, arguments) => arguments.iter().try_for_each(expression),
            FuncExpr::Cast(cast) => expression(&cast.expr),
            FuncExpr::Extract(extract) => primary(&extract.from),
            FuncExpr::Trim(trim) => trim.trim_chars.iter().chain([&trim.trim_from]).try_for_each(primary),
            FuncExpr::Substring(substring) => primary(&substring.expr)
                .and_then(|()| std::iter::once(&substring.start).chain(&substring.length).try_for_each(operand)),
            FuncExpr::DateAdd(date_add) => operand(&date_add.quantity).and_then(|()| primary(&date_add.timestamp)),
            FuncExpr::DateDiff(date_diff) => [&date_diff.timestamp1, &date_diff.timestamp2].into_iter().try_for_each(primary),
        }
    }
}
