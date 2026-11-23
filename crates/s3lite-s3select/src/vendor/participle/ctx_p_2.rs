use std::sync::Arc as StdArc;
use anyhow::anyhow;
use crate::prelude::Result;
use std::collections::HashSet;
use crate::internal::s3select::sql::{
    Aggregate, AliasedExpression, AndCondition, ArithOp, Between, CastFunc, CastType, Compare,
    CompareOperator, Condition, ConditionOperand, ConditionRHS, DateAddFunc, DateDiffFunc,
    Expression, ExtractFunc, ExtractPart, FuncExpr, Identifier, In, JSONPath, JSONPathElement,
    Like, ListExpr, LitValue, MultOp, ObjectKey, Operand, PrimaryTerm, Select, SelectExpression,
    SimpleFunc, SubstringFunc, TableExpression, TimePart, TrimFunc, TrimWhere, UnaryTerm,
};
use crate::vendor::participle::engine;
use crate::vendor::participle::ctx::Ctx;
use crate::vendor::participle::nesting_unquote::{simple_function, time_part};

impl<'a> Ctx<'a> {
// @@ (@@)*
    pub(super) fn p_mult_op(&mut self) -> Option<MultOp> {
        let left = self.p_unary_term()?;
        let mut right: Vec<(ArithOp, UnaryTerm)> = Vec::new();
        while let Some(factor) = self.attempt(|ctx| {
            ctx.lit_any(&["*", "/", "%"]).and_then(|symbol| ctx.p_unary_term().map(|term| (ArithOp::from_symbol(&symbol), term)))
        }) {
            right.push(factor);
        }
        Some(MultOp { left, right })
    }

//   @@ | @@
    pub(super) fn p_unary_term(&mut self) -> Option<UnaryTerm> {
        if let Some(term) = self.attempt(|ctx| {
            ctx.lit("-")?;
            ctx.p_primary_term()
        }) {
            return Some(UnaryTerm { negated: true, term });
        }
        let term = self.attempt(super::Ctx::p_primary_term)?;
        Some(UnaryTerm { negated: false, term })
    }

//   @@ | @@ | @@ | "(" @@ ")" | @@
    pub(super) fn p_primary_term(&mut self) -> Option<PrimaryTerm> {
        if let Some(literal) = self.attempt(super::Ctx::p_lit_value) {
            return Some(PrimaryTerm::Value(literal));
        }
        if let Some(path) = self.attempt(super::Ctx::p_json_path) {
            return Some(PrimaryTerm::Path(path));
        }
        // ListExpr precedes the parenthesised sub-expression in the grammar and subsumes it.
        if let Some(list) = self.attempt(super::Ctx::p_list_expr) {
            return Some(PrimaryTerm::List(list));
        }
        let function = self.attempt(super::Ctx::p_func_expr)?;
        Some(PrimaryTerm::Func(Box::new(function)))
    }

// ---- functions ---------------------------------------------------------------------------
    pub(super) fn p_func_expr(&mut self) -> Option<FuncExpr> {
        if let Some(function) = self.attempt(super::Ctx::p_simple_arg_func) {
            return Some(function);
        }
        if let Some(function) = self.attempt(super::Ctx::p_count_func) {
            return Some(function);
        }
        if let Some(function) = self.attempt(super::Ctx::p_cast_func) {
            return Some(FuncExpr::Cast(function));
        }
        if let Some(function) = self.attempt(super::Ctx::p_substring_func) {
            return Some(FuncExpr::Substring(function));
        }
        if let Some(function) = self.attempt(super::Ctx::p_extract_func) {
            return Some(FuncExpr::Extract(function));
        }
        if let Some(function) = self.attempt(super::Ctx::p_trim_func) {
            return Some(FuncExpr::Trim(function));
        }
        if let Some(function) = self.attempt(super::Ctx::p_date_add_func) {
            return Some(FuncExpr::DateAdd(function));
        }
        let function = self.attempt(super::Ctx::p_date_diff_func)?;
        Some(FuncExpr::DateDiff(function))
    }

// @( "AVG" | ... ) "(" (@@ ("," @@)*)? ")"
    pub(super) fn p_simple_arg_func(&mut self) -> Option<FuncExpr> {
        let name = self.lit_any(&[
            "AVG", "MAX", "MIN", "SUM", "COALESCE", "NULLIF", "TO_STRING", "TO_TIMESTAMP", "UTCNOW",
            "CHAR_LENGTH", "CHARACTER_LENGTH", "LOWER", "UPPER",
        ])?;
        self.lit("(").and_then(|_| {
            let mut args: Vec<Expression> = Vec::new();
            if let Some(first) = self.attempt(super::Ctx::p_expression) {
                args.push(first);
                self.p_comma_expressions(&mut args);
            }
            self.lit(")").map(|_| simple_function(&name, args))
        })
    }

// "COUNT" "(" ( @"*"? @@? )! ")"
    pub(super) fn p_count_func(&mut self) -> Option<FuncExpr> {
        self.lit("COUNT")?;
        self.lit("(").and_then(|_| {
            let star = self.attempt(|ctx| ctx.lit("*")).is_some();
            let expression = self.attempt(super::Ctx::p_expression);
            // COUNT(* x) counts the rows: Go looks at the star first
            self.lit(")").map(|_| match expression {
                Some(expression) if !star => FuncExpr::Count(expression, std::cell::RefCell::new(0)),
                _ => FuncExpr::CountStar(std::cell::RefCell::new(0)),
            })
        })
    }

// "CAST" "(" @@ "AS" @( "BOOL" | ... ) ")"
    pub(super) fn p_cast_func(&mut self) -> Option<CastFunc> {
        self.lit("CAST")?;
        self.lit("(").and_then(|_| self.p_expression()).and_then(|expr| {
            let type_names = ["BOOL", "INT", "INTEGER", "STRING", "FLOAT", "DECIMAL", "NUMERIC", "TIMESTAMP"];
            self.lit("AS").and_then(|_| self.lit_any(&type_names)).and_then(|type_name| {
                self.lit(")").map(|_| {
                    let cast_type = match type_name.to_uppercase().as_str() {
                        "BOOL" => CastType::Bool,
                        "INT" | "INTEGER" => CastType::Int,
                        "STRING" => CastType::String,
                        "FLOAT" => CastType::Float,
                        "TIMESTAMP" => CastType::Timestamp,
                        _ => CastType::Unimplemented,
                    };
                    CastFunc { expr, cast_type }
                })
            })
        })
    }

// "SUBSTRING" "(" @@ ( "FROM" @@ ("FOR" @@)? ")" | "," @@ ("," @@)? ")" )
    pub(super) fn p_substring_func(&mut self) -> Option<SubstringFunc> {
        self.lit("SUBSTRING")?;
        self.lit("(").and_then(|_| self.p_primary_term()).and_then(|expr| match self.attempt(Self::p_substring_from_form) {
            Some((start, length)) => Some(SubstringFunc { expr, from_form: true, start, length }),
            None => self.attempt(Self::p_substring_args_form).map(|(start, length)| SubstringFunc { expr, from_form: false, start, length }),
        })
    }

// "FROM" @@ ("FOR" @@)? ")"
    pub(super) fn p_substring_from_form(&mut self) -> Option<(Operand, Option<Operand>)> {
        self.lit("FROM")?;
        self.p_operand().and_then(|from| {
            let for_ = self.attempt(|ctx| {
                ctx.lit("FOR")?;
                ctx.p_operand()
            });
            self.lit(")").map(|_| (from, for_))
        })
    }

// "," @@ ("," @@)? ")"
    pub(super) fn p_substring_args_form(&mut self) -> Option<(Operand, Option<Operand>)> {
        self.lit(",").and_then(|_| self.p_operand()).and_then(|a2| {
            let a3 = self.attempt(|ctx| {
                ctx.lit(",")?;
                ctx.p_operand()
            });
            self.lit(")").map(|_| (a2, a3))
        })
    }

// "EXTRACT" "(" @( "YEAR":Timeword | ... ) "FROM" @@ ")"
    pub(super) fn p_extract_func(&mut self) -> Option<ExtractFunc> {
        self.lit("EXTRACT")?;
        let words = ["YEAR", "MONTH", "DAY", "HOUR", "MINUTE", "SECOND", "TIMEZONE_HOUR", "TIMEZONE_MINUTE"];
        self.lit("(").and_then(|_| self.lit_any(&words)).and_then(|word| {
            self.lit("FROM").and_then(|_| self.p_primary_term()).and_then(|from| {
                self.lit(")").map(|_| {
                    let part = match word.to_uppercase().as_str() {
                        "TIMEZONE_HOUR" => ExtractPart::TimezoneHour,
                        "TIMEZONE_MINUTE" => ExtractPart::TimezoneMinute,
                        other => ExtractPart::Part(time_part(other)),
                    };
                    ExtractFunc { part, from }
                })
            })
        })
    }

// "TRIM" "(" ( @( "LEADING" | "TRAILING" | "BOTH" ) @@? "FROM" )? @@ ")"
    pub(super) fn p_trim_func(&mut self) -> Option<TrimFunc> {
        self.lit("TRIM")?;
        self.lit("(").and_then(|_| {
            let group = self.attempt(|ctx| {
                let word = ctx.lit_any(&["LEADING", "TRAILING", "BOTH"])?;
                let chars = ctx.attempt(super::Ctx::p_primary_term);
                ctx.lit("FROM").map(|_| (word, chars))
            });
            self.p_primary_term().and_then(|trim_from| {
                self.lit(")").map(|_| {
                    let (trim_where, trim_chars) = match group {
                        Some((word, chars)) => {
                            let side = match word.as_str() {
                                "LEADING" => TrimWhere::Leading,
                                "TRAILING" => TrimWhere::Trailing,
                                "BOTH" => TrimWhere::Both,
                                _ => TrimWhere::Misspelled,
                            };
                            (Some(side), chars)
                        }
                        None => (None, None),
                    };
                    TrimFunc { trim_where, trim_chars, trim_from }
                })
            })
        })
    }

// "DATE_ADD" "(" @( "YEAR":Timeword | ... ) "," @@ "," @@ ")"
    pub(super) fn p_date_add_func(&mut self) -> Option<DateAddFunc> {
        self.lit("DATE_ADD")?;
        let parts = ["YEAR", "MONTH", "DAY", "HOUR", "MINUTE", "SECOND"];
        self.lit("(").and_then(|_| self.lit_any(&parts)).and_then(|part| {
            self.lit(",").and_then(|_| self.p_operand()).and_then(|quantity| {
                self.lit(",").and_then(|_| self.p_primary_term()).and_then(|timestamp| {
                    self.lit(")").map(|_| DateAddFunc { date_part: time_part(&part.to_uppercase()), quantity, timestamp })
                })
            })
        })
    }

// "DATE_DIFF" "(" @( "YEAR":Timeword | ... ) "," @@ "," @@ ")"
    pub(super) fn p_date_diff_func(&mut self) -> Option<DateDiffFunc> {
        self.lit("DATE_DIFF")?;
        let parts = ["YEAR", "MONTH", "DAY", "HOUR", "MINUTE", "SECOND"];
        self.lit("(").and_then(|_| self.lit_any(&parts)).and_then(|part| {
            self.lit(",").and_then(|_| self.p_primary_term()).and_then(|timestamp1| {
                self.lit(",").and_then(|_| self.p_primary_term()).and_then(|timestamp2| {
                    self.lit(")").map(|_| DateDiffFunc { date_part: time_part(&part.to_uppercase()), timestamp1, timestamp2 })
                })
            })
        })
    }

// ---- literals ----------------------------------------------------------------------------
    // (  @Float | @Int | @LitString | @("TRUE" | "FALSE") | @"NULL" | @"MISSING")
    pub(super) fn p_lit_value(&mut self) -> Option<LitValue> {
        if let Some(token) = self.tok("Float") {
            return token.parse::<f64>().ok().map(LitValue::Float);
        }
        if let Some(token) = self.tok("Int") {
            return token.parse::<f64>().ok().map(LitValue::Int);
        }
        if let Some(token) = self.tok("LitString") {
            return Some(LitValue::String(super::unquote(&token, "'")));
        }
        if let Some(token) = self.lit_any(&["TRUE", "FALSE"]) {
            return Some(LitValue::Boolean(token.to_lowercase() == "true"));
        }
        if self.lit("NULL").is_some() {
            return Some(LitValue::Null);
        }
        self.lit("MISSING")?;
        Some(LitValue::Missing)
    }
}
