//! PORT OF go-src/internal/s3select/sql/aggregation.go (329 lines)
#![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Aggregation Function name constants
pub(crate) const aggFnAvg: &str = "AVG";
pub(crate) const aggFnCount: &str = "COUNT";
pub(crate) const aggFnMax: &str = "MAX";
pub(crate) const aggFnMin: &str = "MIN";
pub(crate) const aggFnSum: &str = "SUM";

pub(crate) fn errNonNumericArg(fnStr: &str) -> Error {
    anyhow!("{fnStr}() requires a numeric argument")
}

pub(crate) fn errInvalidAggregation() -> Error { anyhow!("Invalid aggregation seen") }

#[derive(Debug, Clone, Default)]
pub(crate) struct aggVal {
    pub runningSum: Option<Box<Value>>,
    pub runningCount: i64,
    pub runningMax: Option<Box<Value>>,
    pub runningMin: Option<Box<Value>>,

    // Stores if at least one record has been seen
    pub seen: bool,
}

pub(crate) fn newAggVal(fn_: &str) -> aggVal {
    match fn_ {
        aggFnAvg | aggFnSum => aggVal { runningSum: Some(FromFloat(0.0)), ..Default::default() },
        aggFnMin => aggVal { runningMin: Some(FromInt(0)), ..Default::default() },
        aggFnMax => aggVal { runningMax: Some(FromInt(0)), ..Default::default() },
        _ => aggVal::default(),
    }
}

impl FuncExpr {
    // evalAggregationNode - performs partial computation using the
    // current row and stores the result.
    //
    // On success, it returns (nil, nil).
    pub(crate) fn evalAggregationNode(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        // It is assumed that this function is called only when
        // `e` is an aggregation function.
        let funcName = self.getFunctionName();
        let Some(mut argVal) = self.evalAggregationArg(&funcName, r, tableAlias)? else {
            return Ok(());
        };
        inferNumericAggArg(&funcName, &mut argVal)?;

        let mut aggregate = self.aggregate.borrow_mut();
        updateAggregate(aggregate.as_mut().unwrap(), &funcName, &mut argVal)
    }

    // evalAggregationArg - evaluates the argument of the aggregation. Returns None
    // when this row does not update the aggregation (COUNT(*) is counted here,
    // a null argument leaves the aggregation unchanged).
    fn evalAggregationArg(&self, funcName: &str, r: Option<&dyn Record>, tableAlias: &str) -> Result<Option<Box<Value>>> {
        let val = if aggFnCount == funcName {
            let count = self.Count.as_ref().unwrap();
            if count.StarArg {
                // Handle COUNT(*)
                self.aggregate.borrow_mut().as_mut().unwrap().runningCount += 1;
                return Ok(None);
            }
            count.ExprArg.as_ref().unwrap().evalNode(r, tableAlias)?
        } else {
            // Evaluate the (only) argument
            self.SFunc.as_ref().unwrap().ArgsList[0].evalNode(r, tableAlias)?
        };
        // E.g. the column or field does not exist in the record - in all such
        // cases the aggregation is not updated.
        Ok((!val.IsNull()).then_some(val))
    }
}

// All aggregation functions, except COUNT require a numeric argument.
// Here, we diverge from Amazon S3 behavior by inferring untyped values are numbers.
fn inferNumericAggArg(funcName: &str, argVal: &mut Value) -> Result<()> {
    if funcName == aggFnCount || argVal.isNumeric() {
        return Ok(());
    }
    if let Some(i) = argVal.bytesToInt() {
        argVal.setInt(i);
    } else if let Some(f) = argVal.bytesToFloat() {
        argVal.setFloat(f);
    } else {
        return Err(errNonNumericArg(funcName));
    }
    Ok(())
}

fn updateAggregate(aggregate: &mut aggVal, funcName: &str, argVal: &mut Box<Value>) -> Result<()> {
    // Mark that we have seen one non-null value.
    let isFirstRow = !std::mem::replace(&mut aggregate.seen, true);
    match funcName {
        // For all non-null values, the count is incremented.
        aggFnCount => {
            aggregate.runningCount += 1;
            Ok(())
        }
        aggFnAvg | aggFnSum => addToRunningSum(aggregate, argVal),
        aggFnMin => aggregate.runningMin.as_mut().unwrap().minmax(argVal, false, isFirstRow),
        aggFnMax => aggregate.runningMax.as_mut().unwrap().minmax(argVal, true, isFirstRow),
        _ => Err(errInvalidAggregation()),
    }
}

fn addToRunningSum(aggregate: &mut aggVal, argVal: &mut Box<Value>) -> Result<()> {
    aggregate.runningCount += 1;
    // Convert to float.
    let Some(f) = argVal.ToFloat() else {
        return Err(anyhow!("Could not convert value {:?} ({}) to a number", argVal.value, argVal.GetTypeString()));
    };
    argVal.setFloat(f);
    aggregate.runningSum.as_mut().unwrap().arithOp(opPlus, argVal)
}

impl AliasedExpression {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        self.Expression.as_ref().unwrap().aggregateRow(r, tableAlias)
    }
}

impl Expression {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        for ex in self.And.iter() {
            ex.aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl ListExpr {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        for ex in self.Elements.iter() {
            ex.aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl AndCondition {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        for ex in self.Condition.iter() {
            ex.aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl Condition {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        if self.Operand.is_some() {
            return self.Operand.as_ref().unwrap().aggregateRow(r, tableAlias);
        }
        self.Not.as_ref().unwrap().aggregateRow(r, tableAlias)
    }
}

impl ConditionOperand {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        self.Operand.as_ref().unwrap().aggregateRow(r, tableAlias)?;

        if self.ConditionRHS.is_none() {
            return Ok(());
        }
        let rhs = self.ConditionRHS.as_ref().unwrap();

        if rhs.Compare.is_some() {
            rhs.Compare.as_ref().unwrap().Operand.as_ref().unwrap().aggregateRow(r, tableAlias)
        } else if rhs.Between.is_some() {
            rhs.Between.as_ref().unwrap().Start.as_ref().unwrap().aggregateRow(r, tableAlias)?;
            rhs.Between.as_ref().unwrap().End.as_ref().unwrap().aggregateRow(r, tableAlias)
        } else if rhs.In.is_some() {
            if rhs.In.as_ref().unwrap().ListExpr.is_some() {
                return rhs.In.as_ref().unwrap().ListExpr.as_ref().unwrap().aggregateRow(r, tableAlias);
            }
            Ok(())
        } else if rhs.Like.is_some() {
            rhs.Like.as_ref().unwrap().Pattern.as_ref().unwrap().aggregateRow(r, tableAlias)?;
            // NOTE: Go would nil-deref here when there is no ESCAPE clause; guard instead.
            match rhs.Like.as_ref().unwrap().EscapeChar.as_ref() {
                Some(ec) => ec.aggregateRow(r, tableAlias),
                None => Ok(()),
            }
        } else {
            Err(errInvalidASTNode())
        }
    }
}

impl Operand {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        self.Left.as_ref().unwrap().aggregateRow(r, tableAlias)?;
        for rt in self.Right.iter() {
            rt.Right.as_ref().unwrap().aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl MultOp {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        self.Left.as_ref().unwrap().aggregateRow(r, tableAlias)?;
        for rt in self.Right.iter() {
            rt.Right.as_ref().unwrap().aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl UnaryTerm {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        if self.Negated.is_some() {
            return self.Negated.as_ref().unwrap().Term.as_ref().unwrap().aggregateRow(r, tableAlias);
        }
        self.Primary.as_ref().unwrap().aggregateRow(r, tableAlias)
    }
}

impl PrimaryTerm {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        if self.ListExpr.is_some() {
            return self.ListExpr.as_ref().unwrap().aggregateRow(r, tableAlias);
        } else if self.SubExpression.is_some() {
            return self.SubExpression.as_ref().unwrap().aggregateRow(r, tableAlias);
        } else if self.FuncCall.is_some() {
            return self.FuncCall.as_ref().unwrap().aggregateRow(r, tableAlias);
        }
        Ok(())
    }
}

impl FuncExpr {
    pub(crate) fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        match self.getFunctionName().as_str() {
            aggFnAvg | aggFnSum | aggFnMax | aggFnMin | aggFnCount => {
                return self.evalAggregationNode(r, tableAlias);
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
    pub(crate) fn getAggregate(&self) -> Result<Box<Value>> {
        let mut aggregate = self.aggregate.borrow_mut();
        let aggregate = aggregate.as_mut().unwrap();
        match self.getFunctionName().as_str() {
            aggFnCount => Ok(FromInt(aggregate.runningCount)),
            aggFnAvg => averageOf(aggregate),
            // No rows seen by MIN/MAX yields null.
            aggFnMin => Ok(if aggregate.seen { aggregate.runningMin.clone().unwrap() } else { FromNull() }),
            aggFnMax => Ok(if aggregate.seen { aggregate.runningMax.clone().unwrap() } else { FromNull() }),
            // TODO: check if returning 0 when no rows were seen
            // by SUM is expected behavior.
            aggFnSum => Ok(aggregate.runningSum.clone().unwrap()),
            _ => Err(errInvalidAggregation()),
        }
    }
}

fn averageOf(aggregate: &mut aggVal) -> Result<Box<Value>> {
    if aggregate.runningCount == 0 {
        // No rows were seen by AVG.
        return Ok(FromNull());
    }
    aggregate.runningSum.as_mut().unwrap().arithOp(opDivide, &mut FromInt(aggregate.runningCount))?;
    Ok(aggregate.runningSum.clone().unwrap())
}
