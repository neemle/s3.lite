//! PORT OF go-src/internal/s3select/sql/aggregation.go (329 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use std::cell::RefCell;

pub(crate) fn err_non_numeric_arg(fn_str: &str) -> Error {
    anyhow!("{fn_str}() requires a numeric argument")
}

// AggKind is the aggregation function of an `Aggregate`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AggKind {
    Avg,
    Count,
    Max,
    Min,
    Sum,
}

impl AggKind {
    pub(crate) fn name(self) -> &'static str {
        match self {
            AggKind::Avg => "AVG",
            AggKind::Count => "COUNT",
            AggKind::Max => "MAX",
            AggKind::Min => "MIN",
            AggKind::Sum => "SUM",
        }
    }
}

// AggVal is the running state of an aggregation.
#[derive(Debug, Clone)]
pub(crate) enum AggVal {
    // the number of the rows with a value
    Count(i64),
    // the sum of the values (AVG divides it by the number of them)
    Sum { sum: Box<Value>, count: i64 },
    // the minimum or the maximum of the values and whether there was one at all
    Extreme { value: Box<Value>, seen: bool },
}

// Aggregate is the call of an aggregation function with its running state.
#[derive(Debug)]
pub(crate) struct Aggregate {
    pub kind: AggKind,
    // the arguments of the call (the analysis checks that there is exactly one)
    pub args: Vec<Expression>,
    pub state: RefCell<AggVal>,
}

impl Aggregate {
    fn new(kind: AggKind, args: Vec<Expression>) -> Aggregate {
        let state = match kind {
            AggKind::Count => AggVal::Count(0),
            AggKind::Avg | AggKind::Sum => AggVal::Sum { sum: from_float(0.0), count: 0 },
            AggKind::Min | AggKind::Max => AggVal::Extreme { value: from_int(0), seen: false },
        };
        Aggregate { kind, args, state: RefCell::new(state) }
    }

    pub(crate) fn avg(args: Vec<Expression>) -> Aggregate {
        Aggregate::new(AggKind::Avg, args)
    }

    pub(crate) fn count(arg: Expression) -> Aggregate {
        Aggregate::new(AggKind::Count, vec![arg])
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
        if self.kind != AggKind::Count {
            self.infer_numeric_arg(&mut arg_val)?;
        }
        match &mut *self.state.borrow_mut() {
            // For all non-null values, the count is incremented.
            AggVal::Count(count) => *count += 1,
            AggVal::Sum { sum, count } => {
                *count += 1;
                // Convert to float.
                let value = arg_val.to_float().unwrap_or(0.0);
                arg_val.set_float(value);
                sum.arith_op(ArithOp::Plus, &mut arg_val)?;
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
    pub(crate) fn get_aggregate(&self) -> Result<Box<Value>> {
        match &*self.state.borrow() {
            AggVal::Count(count) => Ok(from_int(*count)),
            // No rows were seen by AVG.
            AggVal::Sum { count: 0, .. } if self.kind == AggKind::Avg => Ok(from_null()),
            AggVal::Sum { sum, count } if self.kind == AggKind::Avg => {
                let mut average = sum.clone();
                average.arith_op(ArithOp::Divide, &mut from_int(*count))?;
                Ok(average)
            }
            // TODO: check if returning 0 when no rows were seen by SUM is expected behavior.
            AggVal::Sum { sum, .. } => Ok(sum.clone()),
            // No rows seen by MIN/MAX yields null.
            AggVal::Extreme { value, seen } => Ok(if *seen { value.clone() } else { from_null() }),
        }
    }
}

impl AliasedExpression {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.expression.aggregate_row(record, table_alias)
    }
}

// aggregateRow of the expressions: Go traverses the nodes down to the function calls (the arguments of the
// functions are not traversed: an aggregation inside of another function is never updated).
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
        for element in self.elements.iter() {
            element.aggregate_row(record, table_alias)?;
        }
        Ok(())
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
        self.operand.aggregate_row(record, table_alias)?;
        match &self.condition_rhs {
            None => Ok(()),
            Some(ConditionRHS::Compare(compare)) => compare.operand.aggregate_row(record, table_alias),
            Some(ConditionRHS::Between(between)) => {
                between.start.aggregate_row(record, table_alias)?;
                between.end.aggregate_row(record, table_alias)
            }
            Some(ConditionRHS::In(In::List(list))) => list.aggregate_row(record, table_alias),
            Some(ConditionRHS::In(In::Path(_))) => Ok(()),
            Some(ConditionRHS::Like(like)) => {
                like.pattern.aggregate_row(record, table_alias)?;
                match &like.escape_char {
                    Some(escape) => escape.aggregate_row(record, table_alias),
                    None => Ok(()),
                }
            }
        }
    }
}

impl Operand {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.left.aggregate_row(record, table_alias)?;
        for (_, term) in self.right.iter() {
            term.aggregate_row(record, table_alias)?;
        }
        Ok(())
    }
}

impl MultOp {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.left.term.aggregate_row(record, table_alias)?;
        for (_, term) in self.right.iter() {
            term.term.aggregate_row(record, table_alias)?;
        }
        Ok(())
    }
}

impl PrimaryTerm {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        match self {
            PrimaryTerm::Value(_) | PrimaryTerm::Path(_) => Ok(()),
            PrimaryTerm::List(list) => list.aggregate_row(record, table_alias),
            PrimaryTerm::Sub(expression) => expression.aggregate_row(record, table_alias),
            PrimaryTerm::Func(function) => function.aggregate_row(record, table_alias),
        }
    }
}

impl FuncExpr {
    fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        match self {
            FuncExpr::CountStar(count) => {
                *count.borrow_mut() += 1;
                Ok(())
            }
            FuncExpr::Aggregate(aggregate) => aggregate.eval_aggregation_node(record, table_alias),
            // TODO: traverse arguments and call aggregateRow on them if they could be an ancestor of an aggregation.
            _ => Ok(()),
        }
    }
}
