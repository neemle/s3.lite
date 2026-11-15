//! PORT OF go-src/internal/s3select/sql/aggregation.go (329 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Aggregation Function name constants
pub const aggFnAvg: &str = "AVG";
pub const aggFnCount: &str = "COUNT";
pub const aggFnMax: &str = "MAX";
pub const aggFnMin: &str = "MIN";
pub const aggFnSum: &str = "SUM";

pub fn errNonNumericArg(fnStr: &str) -> Error {
    anyhow!("{}() requires a numeric argument", fnStr)
}

pub fn errInvalidAggregation() -> Error { anyhow!("Invalid aggregation seen") }

#[derive(Debug, Clone, Default)]
pub struct aggVal {
    pub runningSum: Option<Box<Value>>,
    pub runningCount: i64,
    pub runningMax: Option<Box<Value>>,
    pub runningMin: Option<Box<Value>>,

    // Stores if at least one record has been seen
    pub seen: bool,
}

pub fn newAggVal(fn_: &str) -> aggVal {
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
    pub fn evalAggregationNode(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        // It is assumed that this function is called only when
        // `e` is an aggregation function.

        let mut val: Box<Value>;
        let funcName = self.getFunctionName();
        if aggFnCount == funcName {
            if self.Count.as_ref().unwrap().StarArg {
                // Handle COUNT(*)
                self.aggregate.borrow_mut().as_mut().unwrap().runningCount += 1;
                return Ok(());
            }

            val = self.Count.as_ref().unwrap().ExprArg.as_ref().unwrap().evalNode(r, tableAlias)?;
        } else {
            // Evaluate the (only) argument
            val = self.SFunc.as_ref().unwrap().ArgsList[0].evalNode(r, tableAlias)?;
        }

        if val.IsNull() {
            // E.g. the column or field does not exist in the
            // record - in all such cases the aggregation is not
            // updated.
            return Ok(());
        }

        let argVal = &mut val;
        if funcName != aggFnCount {
            // All aggregation functions, except COUNT require a
            // numeric argument.

            // Here, we diverge from Amazon S3 behavior by
            // inferring untyped values are numbers.
            if !argVal.isNumeric() {
                if let Some(i) = argVal.bytesToInt() {
                    argVal.setInt(i);
                } else if let Some(f) = argVal.bytesToFloat() {
                    argVal.setFloat(f);
                } else {
                    return Err(errNonNumericArg(&funcName));
                }
            }
        }

        let mut aggregate = self.aggregate.borrow_mut();
        let aggregate = aggregate.as_mut().unwrap();

        // Mark that we have seen one non-null value.
        let mut isFirstRow = false;
        if !aggregate.seen {
            aggregate.seen = true;
            isFirstRow = true;
        }

        let mut err: Result<()> = Ok(());
        match funcName.as_str() {
            aggFnCount => {
                // For all non-null values, the count is incremented.
                aggregate.runningCount += 1;
            }

            aggFnAvg | aggFnSum => {
                aggregate.runningCount += 1;
                // Convert to float.
                let f = match argVal.ToFloat() {
                    Some(f) => f,
                    None => {
                        return Err(anyhow!("Could not convert value {:?} ({}) to a number", argVal.value, argVal.GetTypeString()));
                    }
                };
                argVal.setFloat(f);
                err = aggregate.runningSum.as_mut().unwrap().arithOp(opPlus, argVal);
            }

            aggFnMin => {
                err = aggregate.runningMin.as_mut().unwrap().minmax(argVal, false, isFirstRow);
            }

            aggFnMax => {
                err = aggregate.runningMax.as_mut().unwrap().minmax(argVal, true, isFirstRow);
            }

            _ => {
                err = Err(errInvalidAggregation());
            }
        }

        err
    }
}

impl AliasedExpression {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        self.Expression.as_ref().unwrap().aggregateRow(r, tableAlias)
    }
}

impl Expression {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        for ex in self.And.iter() {
            ex.aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl ListExpr {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        for ex in self.Elements.iter() {
            ex.aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl AndCondition {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        for ex in self.Condition.iter() {
            ex.aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl Condition {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        if self.Operand.is_some() {
            return self.Operand.as_ref().unwrap().aggregateRow(r, tableAlias);
        }
        self.Not.as_ref().unwrap().aggregateRow(r, tableAlias)
    }
}

impl ConditionOperand {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        self.Operand.as_ref().unwrap().aggregateRow(r, tableAlias)?;

        if self.ConditionRHS.is_none() {
            return Ok(());
        }
        let rhs = self.ConditionRHS.as_ref().unwrap();

        if rhs.Compare.is_some() {
            return rhs.Compare.as_ref().unwrap().Operand.as_ref().unwrap().aggregateRow(r, tableAlias);
        } else if rhs.Between.is_some() {
            rhs.Between.as_ref().unwrap().Start.as_ref().unwrap().aggregateRow(r, tableAlias)?;
            return rhs.Between.as_ref().unwrap().End.as_ref().unwrap().aggregateRow(r, tableAlias);
        } else if rhs.In.is_some() {
            if rhs.In.as_ref().unwrap().ListExpr.is_some() {
                return rhs.In.as_ref().unwrap().ListExpr.as_ref().unwrap().aggregateRow(r, tableAlias);
            }
            return Ok(());
        } else if rhs.Like.is_some() {
            rhs.Like.as_ref().unwrap().Pattern.as_ref().unwrap().aggregateRow(r, tableAlias)?;
            // NOTE: Go would nil-deref here when there is no ESCAPE clause; guard instead.
            return match rhs.Like.as_ref().unwrap().EscapeChar.as_ref() {
                Some(ec) => ec.aggregateRow(r, tableAlias),
                None => Ok(()),
            };
        } else {
            return Err(errInvalidASTNode());
        }
    }
}

impl Operand {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        self.Left.as_ref().unwrap().aggregateRow(r, tableAlias)?;
        for rt in self.Right.iter() {
            rt.Right.as_ref().unwrap().aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl MultOp {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        self.Left.as_ref().unwrap().aggregateRow(r, tableAlias)?;
        for rt in self.Right.iter() {
            rt.Right.as_ref().unwrap().aggregateRow(r, tableAlias)?;
        }
        Ok(())
    }
}

impl UnaryTerm {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
        if self.Negated.is_some() {
            return self.Negated.as_ref().unwrap().Term.as_ref().unwrap().aggregateRow(r, tableAlias);
        }
        self.Primary.as_ref().unwrap().aggregateRow(r, tableAlias)
    }
}

impl PrimaryTerm {
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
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
    pub fn aggregateRow(&self, r: Option<&dyn Record>, tableAlias: &str) -> Result<()> {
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
    pub fn getAggregate(&self) -> Result<Box<Value>> {
        let mut aggregate = self.aggregate.borrow_mut();
        let aggregate = aggregate.as_mut().unwrap();
        match self.getFunctionName().as_str() {
            aggFnCount => {
                return Ok(FromInt(aggregate.runningCount));
            }

            aggFnAvg => {
                if aggregate.runningCount == 0 {
                    // No rows were seen by AVG.
                    return Ok(FromNull());
                }
                let err = aggregate.runningSum.as_mut().unwrap().arithOp(opDivide, &mut FromInt(aggregate.runningCount));
                err?;
                return Ok(aggregate.runningSum.clone().unwrap());
            }

            aggFnMin => {
                if !aggregate.seen {
                    // No rows were seen by MIN
                    return Ok(FromNull());
                }
                return Ok(aggregate.runningMin.clone().unwrap());
            }

            aggFnMax => {
                if !aggregate.seen {
                    // No rows were seen by MAX
                    return Ok(FromNull());
                }
                return Ok(aggregate.runningMax.clone().unwrap());
            }

            aggFnSum => {
                // TODO: check if returning 0 when no rows were seen
                // by SUM is expected behavior.
                return Ok(aggregate.runningSum.clone().unwrap());
            }

            _ => {
                // TODO:
            }
        }

        Err(errInvalidAggregation())
    }
}
