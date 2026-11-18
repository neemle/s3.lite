//! PORT OF go-src/internal/s3select/sql/analysis.go (343 lines)
#![warn(unused_must_use)]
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
pub(crate) fn err_nested_aggregation() -> Error { anyhow!("Cannot nest aggregations") }
pub(crate) fn err_function_not_implemented() -> Error { anyhow!("Function is not yet implemented") }
pub(crate) fn err_unexpected_invalid_node() -> Error { anyhow!("Unexpected node value") }
pub(crate) fn err_invalid_keypath() -> Error { anyhow!("A provided keypath is invalid") }

// qProp contains analysis info about an SQL term.
#[derive(Debug, Default)]
pub(crate) struct QProp {
    pub is_aggregation: bool,
    pub is_row_func: bool,

    pub err: Option<Error>,
}

impl QProp {
    // `combine` combines a pair of `qProp`s, so that errors are
    // propagated correctly, and checks that an aggregation is not being
    // combined with a row-function term.
    pub fn combine(&mut self, other: QProp) {
        if self.err.is_some() {
            // Do nothing
        } else if other.err.is_some() {
            self.err = other.err;
        } else {
            self.is_aggregation = self.is_aggregation || other.is_aggregation;
            self.is_row_func = self.is_row_func || other.is_row_func;
            if self.is_aggregation && self.is_row_func {
                self.err = Some(err_nested_aggregation());
            }
        }
    }
}

impl SelectExpression {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        if self.all {
            return QProp { is_row_func: true, ..Default::default() };
        }

        for ex in self.expressions.iter() {
            result.combine(ex.analyze(select));
        }
        result
    }
}

impl AliasedExpression {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        self.expression.as_ref().unwrap().analyze(select)
    }
}

impl Expression {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        for ac in self.and.iter() {
            result.combine(ac.analyze(select));
        }
        result
    }
}

impl AndCondition {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        for ac in self.condition.iter() {
            result.combine(ac.analyze(select));
        }
        result
    }
}

impl Condition {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let result: QProp;
        if self.operand.is_some() {
            result = self.operand.as_ref().unwrap().analyze(select);
        } else {
            result = self.not.as_ref().unwrap().analyze(select);
        }
        result
    }
}

impl ListExpr {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        for ac in self.elements.iter() {
            result.combine(ac.analyze(select));
        }
        result
    }
}

impl ConditionOperand {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        if self.condition_rhs.is_none() {
            result = self.operand.as_ref().unwrap().analyze(select);
        } else {
            result.combine(self.operand.as_ref().unwrap().analyze(select));
            result.combine(self.condition_rhs.as_ref().unwrap().analyze(select));
        }
        result
    }
}

impl ConditionRHS {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        if self.compare.is_some() {
            result = self.compare.as_ref().unwrap().operand.as_ref().unwrap().analyze(select);
        } else if self.between.is_some() {
            result.combine(self.between.as_ref().unwrap().start.as_ref().unwrap().analyze(select));
            result.combine(self.between.as_ref().unwrap().end.as_ref().unwrap().analyze(select));
        } else if self.in_.is_some() {
            result.combine(self.in_.as_ref().unwrap().analyze(select));
        } else if self.like.is_some() {
            result.combine(self.like.as_ref().unwrap().pattern.as_ref().unwrap().analyze(select));
            if self.like.as_ref().unwrap().escape_char.is_some() {
                result.combine(self.like.as_ref().unwrap().escape_char.as_ref().unwrap().analyze(select));
            }
        } else {
            result = QProp { err: Some(err_unexpected_invalid_node()), ..Default::default() };
        }
        result
    }
}

impl In {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        if self.j_path_expr.is_some() {
            let jp = self.j_path_expr.as_ref().unwrap();
            // Check if the path expression is valid
            if !jp.path_expr.is_empty()
                && jp.base_key.as_ref().unwrap().string() != select.from.as_ref().unwrap().as_
                    && jp.base_key.as_ref().unwrap().string().to_lowercase() != BASE_TABLE_NAME.to_lowercase()
                {
                    return QProp { err: Some(err_invalid_keypath()), ..Default::default() };
                }
            QProp { is_row_func: true, ..Default::default() }
        } else if self.list_expr.is_some() {
            self.list_expr.as_ref().unwrap().analyze(select)
        } else {
            QProp { err: Some(err_unexpected_invalid_node()), ..Default::default() }
        }
    }
}

impl Operand {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        result.combine(self.left.as_ref().unwrap().analyze(select));
        for operand in self.right.iter() {
            result.combine(operand.right.as_ref().unwrap().analyze(select));
        }
        result
    }
}

impl MultOp {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let mut result = QProp::default();
        result.combine(self.left.as_ref().unwrap().analyze(select));
        for operand in self.right.iter() {
            result.combine(operand.right.as_ref().unwrap().analyze(select));
        }
        result
    }
}

impl UnaryTerm {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let result: QProp;
        if self.negated.is_some() {
            result = self.negated.as_ref().unwrap().term.as_ref().unwrap().analyze(select);
        } else {
            result = self.primary.as_ref().unwrap().analyze(select);
        }
        result
    }
}

impl PrimaryTerm {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let result: QProp;
        if self.value.is_some() {
            result = QProp::default();
        } else if self.j_path_expr.is_some() {
            let jp = self.j_path_expr.as_ref().unwrap();
            // Check if the path expression is valid
            if !jp.path_expr.is_empty()
                && jp.base_key.as_ref().unwrap().string() != select.from.as_ref().unwrap().as_
                    && jp.base_key.as_ref().unwrap().string().to_lowercase() != BASE_TABLE_NAME.to_lowercase()
                {
                    return QProp { err: Some(err_invalid_keypath()), ..Default::default() };
                }
            result = QProp { is_row_func: true, ..Default::default() };
        } else if self.list_expr.is_some() {
            result = self.list_expr.as_ref().unwrap().analyze(select);
        } else if self.sub_expression.is_some() {
            result = self.sub_expression.as_ref().unwrap().analyze(select);
        } else if self.func_call.is_some() {
            result = self.func_call.as_ref().unwrap().analyze(select);
        } else {
            result = QProp { err: Some(err_unexpected_invalid_node()), ..Default::default() };
        }
        result
    }
}

impl FuncExpr {
    pub(crate) fn analyze(&self, select: &Select) -> QProp {
        let func_name = self.get_function_name();
        match func_name.as_str() {
            SQL_FN_CAST => self.cast.as_ref().unwrap().expr.as_ref().unwrap().analyze(select),
            SQL_FN_EXTRACT => self.extract.as_ref().unwrap().from.as_ref().unwrap().analyze(select),
            SQL_FN_DATE_ADD => self.analyze_date_add(select),
            SQL_FN_DATE_DIFF => self.analyze_date_diff(select),
            // Handle aggregation function calls
            AGG_FN_AVG | AGG_FN_MAX | AGG_FN_MIN | AGG_FN_SUM | AGG_FN_COUNT => self.analyze_aggregation(&func_name, select),
            SQL_FN_COALESCE => self.analyze_args(select, &func_name, "needs at least one argument", |n| n != 0),
            SQL_FN_NULL_IF => self.analyze_args(select, &func_name, "needs exactly 2 arguments", |n| n == 2),
            SQL_FN_CHAR_LENGTH | SQL_FN_CHARACTER_LENGTH | SQL_FN_LOWER | SQL_FN_UPPER => {
                self.analyze_args(select, &func_name, "needs exactly 2 arguments", |n| n == 1)
            }
            SQL_FN_TRIM => self.analyze_trim(select),
            SQL_FN_SUBSTRING => self.analyze_substring(&func_name, select),
            SQL_FN_UTC_NOW => self.analyze_utc_now(&func_name),
            // TODO: implement other functions
            _ => QProp { err: Some(err_function_not_implemented()), ..Default::default() },
        }
    }

    fn analyze_date_add(&self, select: &Select) -> QProp {
        let date_add = self.date_add.as_ref().unwrap();
        let mut result = QProp::default();
        result.combine(date_add.quantity.as_ref().unwrap().analyze(select));
        result.combine(date_add.timestamp.as_ref().unwrap().analyze(select));
        result
    }

    fn analyze_date_diff(&self, select: &Select) -> QProp {
        let date_diff = self.date_diff.as_ref().unwrap();
        let mut result = QProp::default();
        result.combine(date_diff.timestamp1.as_ref().unwrap().analyze(select));
        result.combine(date_diff.timestamp2.as_ref().unwrap().analyze(select));
        result
    }

    fn analyze_utc_now(&self, func_name: &str) -> QProp {
        let mut result = QProp::default();
        if !self.s_func.as_ref().unwrap().args_list.is_empty() {
            result.err = Some(anyhow!("{func_name}() takes no arguments"));
        }
        result
    }

    // analyzeAggregation - an aggregation function call: AVG, MAX, MIN, SUM, COUNT.
    fn analyze_aggregation(&self, func_name: &str, select: &Select) -> QProp {
        // Initialize accumulator
        *self.aggregate.borrow_mut() = Some(new_agg_val(func_name));

        let expr_a = if func_name == AGG_FN_COUNT {
            let count = self.count.as_ref().unwrap();
            if count.star_arg {
                return QProp { is_aggregation: true, ..Default::default() };
            }
            count.expr_arg.as_ref().unwrap().analyze(select)
        } else {
            let args = &self.s_func.as_ref().unwrap().args_list;
            if args.len() != 1 {
                return QProp { err: Some(anyhow!("{func_name} takes exactly one argument")), ..Default::default() };
            }
            args[0].analyze(select)
        };

        if expr_a.err.is_some() {
            return expr_a;
        }
        if expr_a.is_aggregation {
            return QProp { err: Some(err_nested_aggregation()), ..Default::default() };
        }
        QProp { is_aggregation: true, ..Default::default() }
    }

    // analyzeArgs - analyzes all arguments of a function whose argument count must satisfy `countOk`.
    fn analyze_args(&self, select: &Select, func_name: &str, requirement: &str, count_ok: impl Fn(usize) -> bool) -> QProp {
        let args = &self.s_func.as_ref().unwrap().args_list;
        if !count_ok(args.len()) {
            return QProp { err: Some(anyhow!("{func_name} {requirement}")), ..Default::default() };
        }
        let mut result = QProp::default();
        for arg in args.iter() {
            result.combine(arg.analyze(select));
        }
        result
    }

    fn analyze_trim(&self, select: &Select) -> QProp {
        let trim = self.trim.as_ref().unwrap();
        let mut result = QProp::default();
        if let Some(chars) = trim.trim_chars.as_ref() {
            result.combine(chars.analyze(select));
        }
        if let Some(from) = trim.trim_from.as_ref() {
            result.combine(from.analyze(select));
        }
        result
    }

    fn analyze_substring(&self, func_name: &str, select: &Select) -> QProp {
        let sub = self.substring.as_ref().unwrap();
        let mut result = QProp::default();
        result.combine(sub.expr.as_ref().unwrap().analyze(select));
        if let Some(from) = sub.from.as_ref() {
            result.combine(from.analyze(select));
            if sub.for_.is_some() {
                result.combine(sub.expr.as_ref().unwrap().analyze(select));
            }
        } else if let Some(arg2) = sub.arg2.as_ref() {
            result.combine(arg2.analyze(select));
            if let Some(arg3) = sub.arg3.as_ref() {
                result.combine(arg3.analyze(select));
            }
        } else {
            result.err = Some(anyhow!("Invalid argument(s) to {func_name}"));
        }
        result
    }
}
