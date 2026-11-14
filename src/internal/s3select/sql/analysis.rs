//! PORT OF go-src/internal/s3select/sql/analysis.go (343 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// Query analysis - The query is analyzed to determine if it involves
// aggregation.
//
// Aggregation functions - An expression that involves aggregation of
// rows in some manner. Requires all input rows to be processed,
// before a result is returned.
//
// Row function - An expression that depends on a value in the
// row. They have an output for each input row.
//
// Some types of a queries are not valid. For example, an aggregation
// function combined with a row function is meaningless ("AVG(s.Age) +
// s.Salary"). Analysis determines if such a scenario exists so an
// error can be returned.

// Fatal error for query processing.
pub fn errNestedAggregation() -> Error { anyhow!("Cannot nest aggregations") }
pub fn errFunctionNotImplemented() -> Error { anyhow!("Function is not yet implemented") }
pub fn errUnexpectedInvalidNode() -> Error { anyhow!("Unexpected node value") }
pub fn errInvalidKeypath() -> Error { anyhow!("A provided keypath is invalid") }

// qProp contains analysis info about an SQL term.
#[derive(Debug, Default)]
pub struct qProp {
    pub isAggregation: bool,
    pub isRowFunc: bool,

    pub err: Option<Error>,
}

impl qProp {
    // `combine` combines a pair of `qProp`s, so that errors are
    // propagated correctly, and checks that an aggregation is not being
    // combined with a row-function term.
    pub fn combine(&mut self, q: qProp) {
        if self.err.is_some() {
            // Do nothing
        } else if q.err.is_some() {
            self.err = q.err;
        } else {
            self.isAggregation = self.isAggregation || q.isAggregation;
            self.isRowFunc = self.isRowFunc || q.isRowFunc;
            if self.isAggregation && self.isRowFunc {
                self.err = Some(errNestedAggregation());
            }
        }
    }
}

impl SelectExpression {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        if self.All {
            return qProp { isRowFunc: true, ..Default::default() };
        }

        for ex in self.Expressions.iter() {
            result.combine(ex.analyze(s));
        }
        result
    }
}

impl AliasedExpression {
    pub fn analyze(&self, s: &Select) -> qProp {
        self.Expression.as_ref().unwrap().analyze(s)
    }
}

impl Expression {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        for ac in self.And.iter() {
            result.combine(ac.analyze(s));
        }
        result
    }
}

impl AndCondition {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        for ac in self.Condition.iter() {
            result.combine(ac.analyze(s));
        }
        result
    }
}

impl Condition {
    pub fn analyze(&self, s: &Select) -> qProp {
        let result: qProp;
        if self.Operand.is_some() {
            result = self.Operand.as_ref().unwrap().analyze(s);
        } else {
            result = self.Not.as_ref().unwrap().analyze(s);
        }
        result
    }
}

impl ListExpr {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        for ac in self.Elements.iter() {
            result.combine(ac.analyze(s));
        }
        result
    }
}

impl ConditionOperand {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        if self.ConditionRHS.is_none() {
            result = self.Operand.as_ref().unwrap().analyze(s);
        } else {
            result.combine(self.Operand.as_ref().unwrap().analyze(s));
            result.combine(self.ConditionRHS.as_ref().unwrap().analyze(s));
        }
        result
    }
}

impl ConditionRHS {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        if self.Compare.is_some() {
            result = self.Compare.as_ref().unwrap().Operand.as_ref().unwrap().analyze(s);
        } else if self.Between.is_some() {
            result.combine(self.Between.as_ref().unwrap().Start.as_ref().unwrap().analyze(s));
            result.combine(self.Between.as_ref().unwrap().End.as_ref().unwrap().analyze(s));
        } else if self.In.is_some() {
            result.combine(self.In.as_ref().unwrap().analyze(s));
        } else if self.Like.is_some() {
            result.combine(self.Like.as_ref().unwrap().Pattern.as_ref().unwrap().analyze(s));
            if self.Like.as_ref().unwrap().EscapeChar.is_some() {
                result.combine(self.Like.as_ref().unwrap().EscapeChar.as_ref().unwrap().analyze(s));
            }
        } else {
            result = qProp { err: Some(errUnexpectedInvalidNode()), ..Default::default() };
        }
        result
    }
}

impl In {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        if self.JPathExpr.is_some() {
            let jp = self.JPathExpr.as_ref().unwrap();
            // Check if the path expression is valid
            if jp.PathExpr.len() > 0 {
                if jp.BaseKey.as_ref().unwrap().String() != s.From.as_ref().unwrap().As
                    && jp.BaseKey.as_ref().unwrap().String().to_lowercase() != baseTableName.to_lowercase()
                {
                    result = qProp { err: Some(errInvalidKeypath()), ..Default::default() };
                    return result;
                }
            }
            result = qProp { isRowFunc: true, ..Default::default() };
        } else if self.ListExpr.is_some() {
            result = self.ListExpr.as_ref().unwrap().analyze(s);
        } else {
            result = qProp { err: Some(errUnexpectedInvalidNode()), ..Default::default() };
        }
        result
    }
}

impl Operand {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        result.combine(self.Left.as_ref().unwrap().analyze(s));
        for r in self.Right.iter() {
            result.combine(r.Right.as_ref().unwrap().analyze(s));
        }
        result
    }
}

impl MultOp {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        result.combine(self.Left.as_ref().unwrap().analyze(s));
        for r in self.Right.iter() {
            result.combine(r.Right.as_ref().unwrap().analyze(s));
        }
        result
    }
}

impl UnaryTerm {
    pub fn analyze(&self, s: &Select) -> qProp {
        let result: qProp;
        if self.Negated.is_some() {
            result = self.Negated.as_ref().unwrap().Term.as_ref().unwrap().analyze(s);
        } else {
            result = self.Primary.as_ref().unwrap().analyze(s);
        }
        result
    }
}

impl PrimaryTerm {
    pub fn analyze(&self, s: &Select) -> qProp {
        let result: qProp;
        if self.Value.is_some() {
            result = qProp::default();
        } else if self.JPathExpr.is_some() {
            let jp = self.JPathExpr.as_ref().unwrap();
            // Check if the path expression is valid
            if jp.PathExpr.len() > 0 {
                if jp.BaseKey.as_ref().unwrap().String() != s.From.as_ref().unwrap().As
                    && jp.BaseKey.as_ref().unwrap().String().to_lowercase() != baseTableName.to_lowercase()
                {
                    return qProp { err: Some(errInvalidKeypath()), ..Default::default() };
                }
            }
            result = qProp { isRowFunc: true, ..Default::default() };
        } else if self.ListExpr.is_some() {
            result = self.ListExpr.as_ref().unwrap().analyze(s);
        } else if self.SubExpression.is_some() {
            result = self.SubExpression.as_ref().unwrap().analyze(s);
        } else if self.FuncCall.is_some() {
            result = self.FuncCall.as_ref().unwrap().analyze(s);
        } else {
            result = qProp { err: Some(errUnexpectedInvalidNode()), ..Default::default() };
        }
        result
    }
}

impl FuncExpr {
    pub fn analyze(&self, s: &Select) -> qProp {
        let mut result = qProp::default();
        let funcName = self.getFunctionName();

        match funcName.as_str() {
            sqlFnCast => {
                return self.Cast.as_ref().unwrap().Expr.as_ref().unwrap().analyze(s);
            }

            sqlFnExtract => {
                return self.Extract.as_ref().unwrap().From.as_ref().unwrap().analyze(s);
            }

            sqlFnDateAdd => {
                result.combine(self.DateAdd.as_ref().unwrap().Quantity.as_ref().unwrap().analyze(s));
                result.combine(self.DateAdd.as_ref().unwrap().Timestamp.as_ref().unwrap().analyze(s));
                return result;
            }

            sqlFnDateDiff => {
                result.combine(self.DateDiff.as_ref().unwrap().Timestamp1.as_ref().unwrap().analyze(s));
                result.combine(self.DateDiff.as_ref().unwrap().Timestamp2.as_ref().unwrap().analyze(s));
                return result;
            }

            // Handle aggregation function calls
            aggFnAvg | aggFnMax | aggFnMin | aggFnSum | aggFnCount => {
                // Initialize accumulator
                *self.aggregate.borrow_mut() = Some(newAggVal(&funcName));

                let exprA: qProp;
                if funcName == aggFnCount {
                    if self.Count.as_ref().unwrap().StarArg {
                        return qProp { isAggregation: true, ..Default::default() };
                    }

                    exprA = self.Count.as_ref().unwrap().ExprArg.as_ref().unwrap().analyze(s);
                } else {
                    if self.SFunc.as_ref().unwrap().ArgsList.len() != 1 {
                        return qProp { err: Some(anyhow!("{} takes exactly one argument", funcName)), ..Default::default() };
                    }
                    exprA = self.SFunc.as_ref().unwrap().ArgsList[0].analyze(s);
                }

                if exprA.err.is_some() {
                    return exprA;
                }
                if exprA.isAggregation {
                    return qProp { err: Some(errNestedAggregation()), ..Default::default() };
                }
                return qProp { isAggregation: true, ..Default::default() };
            }

            sqlFnCoalesce => {
                if self.SFunc.as_ref().unwrap().ArgsList.len() == 0 {
                    return qProp { err: Some(anyhow!("{} needs at least one argument", funcName)), ..Default::default() };
                }
                for arg in self.SFunc.as_ref().unwrap().ArgsList.iter() {
                    result.combine(arg.analyze(s));
                }
                return result;
            }

            sqlFnNullIf => {
                if self.SFunc.as_ref().unwrap().ArgsList.len() != 2 {
                    return qProp { err: Some(anyhow!("{} needs exactly 2 arguments", funcName)), ..Default::default() };
                }
                for arg in self.SFunc.as_ref().unwrap().ArgsList.iter() {
                    result.combine(arg.analyze(s));
                }
                return result;
            }

            sqlFnCharLength | sqlFnCharacterLength => {
                if self.SFunc.as_ref().unwrap().ArgsList.len() != 1 {
                    return qProp { err: Some(anyhow!("{} needs exactly 2 arguments", funcName)), ..Default::default() };
                }
                for arg in self.SFunc.as_ref().unwrap().ArgsList.iter() {
                    result.combine(arg.analyze(s));
                }
                return result;
            }

            sqlFnLower | sqlFnUpper => {
                if self.SFunc.as_ref().unwrap().ArgsList.len() != 1 {
                    return qProp { err: Some(anyhow!("{} needs exactly 2 arguments", funcName)), ..Default::default() };
                }
                for arg in self.SFunc.as_ref().unwrap().ArgsList.iter() {
                    result.combine(arg.analyze(s));
                }
                return result;
            }

            sqlFnTrim => {
                let trim = self.Trim.as_ref().unwrap();
                if trim.TrimChars.is_some() {
                    result.combine(trim.TrimChars.as_ref().unwrap().analyze(s));
                }
                if trim.TrimFrom.is_some() {
                    result.combine(trim.TrimFrom.as_ref().unwrap().analyze(s));
                }
                return result;
            }

            sqlFnSubstring => {
                let errVal = anyhow!("Invalid argument(s) to {}", funcName);
                let sub = self.Substring.as_ref().unwrap();
                result.combine(sub.Expr.as_ref().unwrap().analyze(s));
                if sub.From.is_some() {
                    result.combine(sub.From.as_ref().unwrap().analyze(s));
                    if sub.For.is_some() {
                        result.combine(sub.Expr.as_ref().unwrap().analyze(s));
                    }
                } else if sub.Arg2.is_some() {
                    result.combine(sub.Arg2.as_ref().unwrap().analyze(s));
                    if sub.Arg3.is_some() {
                        result.combine(sub.Arg3.as_ref().unwrap().analyze(s));
                    }
                } else {
                    result.err = Some(errVal);
                }
                return result;
            }

            sqlFnUTCNow => {
                if self.SFunc.as_ref().unwrap().ArgsList.len() != 0 {
                    result.err = Some(anyhow!("{}() takes no arguments", funcName));
                }
                return result;
            }

            _ => {}
        }

        // TODO: implement other functions
        qProp { err: Some(errFunctionNotImplemented()), ..Default::default() }
    }
}
