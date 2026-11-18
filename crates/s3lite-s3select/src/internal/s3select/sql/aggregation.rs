//! PORT OF go-src/internal/s3select/sql/aggregation.go (329 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Aggregation Function name constants
pub(crate) const AGG_FN_AVG: &str = "AVG";
pub(crate) const AGG_FN_COUNT: &str = "COUNT";
pub(crate) const AGG_FN_MAX: &str = "MAX";
pub(crate) const AGG_FN_MIN: &str = "MIN";
pub(crate) const AGG_FN_SUM: &str = "SUM";

pub(crate) fn err_non_numeric_arg(fn_str: &str) -> Error {
    anyhow!("{fn_str}() requires a numeric argument")
}

pub(crate) fn err_invalid_aggregation() -> Error { anyhow!("Invalid aggregation seen") }

#[derive(Debug, Clone, Default)]
pub(crate) struct AggVal {
    pub running_sum: Option<Box<Value>>,
    pub running_count: i64,
    pub running_max: Option<Box<Value>>,
    pub running_min: Option<Box<Value>>,

    // Stores if at least one record has been seen
    pub seen: bool,
}

pub(crate) fn new_agg_val(fn_: &str) -> AggVal {
    match fn_ {
        AGG_FN_AVG | AGG_FN_SUM => AggVal { running_sum: Some(from_float(0.0)), ..Default::default() },
        AGG_FN_MIN => AggVal { running_min: Some(from_int(0)), ..Default::default() },
        AGG_FN_MAX => AggVal { running_max: Some(from_int(0)), ..Default::default() },
        _ => AggVal::default(),
    }
}

impl FuncExpr {
    // evalAggregationNode - performs partial computation using the
    // current row and stores the result.
    //
    // On success, it returns (nil, nil).
    pub(crate) fn eval_aggregation_node(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        // It is assumed that this function is called only when
        // `e` is an aggregation function.
        let func_name = self.get_function_name();
        let Some(mut arg_val) = self.eval_aggregation_arg(&func_name, record, table_alias)? else {
            return Ok(());
        };
        infer_numeric_agg_arg(&func_name, &mut arg_val)?;

        let mut aggregate = self.aggregate.borrow_mut();
        update_aggregate(aggregate.as_mut().unwrap(), &func_name, &mut arg_val)
    }

    // evalAggregationArg - evaluates the argument of the aggregation. Returns None
    // when this row does not update the aggregation (COUNT(*) is counted here,
    // a null argument leaves the aggregation unchanged).
    fn eval_aggregation_arg(&self, func_name: &str, record: Option<&dyn Record>, table_alias: &str) -> Result<Option<Box<Value>>> {
        let val = if AGG_FN_COUNT == func_name {
            let count = self.count.as_ref().unwrap();
            if count.star_arg {
                // Handle COUNT(*)
                self.aggregate.borrow_mut().as_mut().unwrap().running_count += 1;
                return Ok(None);
            }
            count.expr_arg.as_ref().unwrap().eval_node(record, table_alias)?
        } else {
            // Evaluate the (only) argument
            self.s_func.as_ref().unwrap().args_list[0].eval_node(record, table_alias)?
        };
        // E.g. the column or field does not exist in the record - in all such
        // cases the aggregation is not updated.
        Ok((!val.is_null()).then_some(val))
    }
}

// All aggregation functions, except COUNT require a numeric argument.
// Here, we diverge from Amazon S3 behavior by inferring untyped values are numbers.
fn infer_numeric_agg_arg(func_name: &str, arg_val: &mut Value) -> Result<()> {
    if func_name == AGG_FN_COUNT || arg_val.is_numeric() {
        return Ok(());
    }
    if let Some(i) = arg_val.bytes_to_int() {
        arg_val.set_int(i);
    } else if let Some(f) = arg_val.bytes_to_float() {
        arg_val.set_float(f);
    } else {
        return Err(err_non_numeric_arg(func_name));
    }
    Ok(())
}

fn update_aggregate(aggregate: &mut AggVal, func_name: &str, arg_val: &mut Box<Value>) -> Result<()> {
    // Mark that we have seen one non-null value.
    let is_first_row = !std::mem::replace(&mut aggregate.seen, true);
    match func_name {
        // For all non-null values, the count is incremented.
        AGG_FN_COUNT => {
            aggregate.running_count += 1;
            Ok(())
        }
        AGG_FN_AVG | AGG_FN_SUM => add_to_running_sum(aggregate, arg_val),
        AGG_FN_MIN => aggregate.running_min.as_mut().unwrap().minmax(arg_val, false, is_first_row),
        AGG_FN_MAX => aggregate.running_max.as_mut().unwrap().minmax(arg_val, true, is_first_row),
        _ => Err(err_invalid_aggregation()),
    }
}

fn add_to_running_sum(aggregate: &mut AggVal, arg_val: &mut Box<Value>) -> Result<()> {
    aggregate.running_count += 1;
    // Convert to float.
    let Some(f) = arg_val.to_float() else {
        return Err(anyhow!("Could not convert value {:?} ({}) to a number", arg_val.value, arg_val.get_type_string()));
    };
    arg_val.set_float(f);
    aggregate.running_sum.as_mut().unwrap().arith_op(OP_PLUS, arg_val)
}

impl AliasedExpression {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.expression.as_ref().unwrap().aggregate_row(record, table_alias)
    }
}

impl Expression {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        for ex in self.and.iter() {
            ex.aggregate_row(record, table_alias)?;
        }
        Ok(())
    }
}

impl ListExpr {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        for ex in self.elements.iter() {
            ex.aggregate_row(record, table_alias)?;
        }
        Ok(())
    }
}

impl AndCondition {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        for ex in self.condition.iter() {
            ex.aggregate_row(record, table_alias)?;
        }
        Ok(())
    }
}

impl Condition {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        if self.operand.is_some() {
            return self.operand.as_ref().unwrap().aggregate_row(record, table_alias);
        }
        self.not.as_ref().unwrap().aggregate_row(record, table_alias)
    }
}

impl ConditionOperand {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.operand.as_ref().unwrap().aggregate_row(record, table_alias)?;

        if self.condition_rhs.is_none() {
            return Ok(());
        }
        let rhs = self.condition_rhs.as_ref().unwrap();

        if rhs.compare.is_some() {
            rhs.compare.as_ref().unwrap().operand.as_ref().unwrap().aggregate_row(record, table_alias)
        } else if rhs.between.is_some() {
            rhs.between.as_ref().unwrap().start.as_ref().unwrap().aggregate_row(record, table_alias)?;
            rhs.between.as_ref().unwrap().end.as_ref().unwrap().aggregate_row(record, table_alias)
        } else if rhs.in_.is_some() {
            if rhs.in_.as_ref().unwrap().list_expr.is_some() {
                return rhs.in_.as_ref().unwrap().list_expr.as_ref().unwrap().aggregate_row(record, table_alias);
            }
            Ok(())
        } else if rhs.like.is_some() {
            rhs.like.as_ref().unwrap().pattern.as_ref().unwrap().aggregate_row(record, table_alias)?;
            // NOTE: Go would nil-deref here when there is no ESCAPE clause; guard instead.
            match rhs.like.as_ref().unwrap().escape_char.as_ref() {
                Some(ec) => ec.aggregate_row(record, table_alias),
                None => Ok(()),
            }
        } else {
            Err(err_invalid_ast_node())
        }
    }
}

impl Operand {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.left.as_ref().unwrap().aggregate_row(record, table_alias)?;
        for runtime in self.right.iter() {
            runtime.right.as_ref().unwrap().aggregate_row(record, table_alias)?;
        }
        Ok(())
    }
}

impl MultOp {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        self.left.as_ref().unwrap().aggregate_row(record, table_alias)?;
        for runtime in self.right.iter() {
            runtime.right.as_ref().unwrap().aggregate_row(record, table_alias)?;
        }
        Ok(())
    }
}

impl UnaryTerm {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        if self.negated.is_some() {
            return self.negated.as_ref().unwrap().term.as_ref().unwrap().aggregate_row(record, table_alias);
        }
        self.primary.as_ref().unwrap().aggregate_row(record, table_alias)
    }
}

impl PrimaryTerm {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        if self.list_expr.is_some() {
            return self.list_expr.as_ref().unwrap().aggregate_row(record, table_alias);
        } else if self.sub_expression.is_some() {
            return self.sub_expression.as_ref().unwrap().aggregate_row(record, table_alias);
        } else if self.func_call.is_some() {
            return self.func_call.as_ref().unwrap().aggregate_row(record, table_alias);
        }
        Ok(())
    }
}

impl FuncExpr {
    pub(crate) fn aggregate_row(&self, record: Option<&dyn Record>, table_alias: &str) -> Result<()> {
        match self.get_function_name().as_str() {
            AGG_FN_AVG | AGG_FN_SUM | AGG_FN_MAX | AGG_FN_MIN | AGG_FN_COUNT => {
                return self.eval_aggregation_node(record, table_alias);
            }
            _ => {
                // TODO: traverse arguments and call aggregateRow on
                // them if they could be an ancestor of an
                // aggregation.
            }
        }
        Ok(())
    }
}

// getAggregate() implementation for each AST node follows. This is
// called after calling aggregateRow() on each input row, to calculate
// the final aggregate result.

impl FuncExpr {
    pub(crate) fn get_aggregate(&self) -> Result<Box<Value>> {
        let mut aggregate = self.aggregate.borrow_mut();
        let aggregate = aggregate.as_mut().unwrap();
        match self.get_function_name().as_str() {
            AGG_FN_COUNT => Ok(from_int(aggregate.running_count)),
            AGG_FN_AVG => average_of(aggregate),
            // No rows seen by MIN/MAX yields null.
            AGG_FN_MIN => Ok(if aggregate.seen { aggregate.running_min.clone().unwrap() } else { from_null() }),
            AGG_FN_MAX => Ok(if aggregate.seen { aggregate.running_max.clone().unwrap() } else { from_null() }),
            // TODO: check if returning 0 when no rows were seen
            // by SUM is expected behavior.
            AGG_FN_SUM => Ok(aggregate.running_sum.clone().unwrap()),
            _ => Err(err_invalid_aggregation()),
        }
    }
}

fn average_of(aggregate: &mut AggVal) -> Result<Box<Value>> {
    if aggregate.running_count == 0 {
        // No rows were seen by AVG.
        return Ok(from_null());
    }
    aggregate.running_sum.as_mut().unwrap().arith_op(OP_DIVIDE, &mut from_int(aggregate.running_count))?;
    Ok(aggregate.running_sum.clone().unwrap())
}
