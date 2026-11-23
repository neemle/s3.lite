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
use crate::vendor::participle::lexer::lexer;
use crate::vendor::participle::nesting_unquote::unquote;

// ---------------------------------------------------------------------------------------------
// Parse context + grammar
// ---------------------------------------------------------------------------------------------
pub struct Ctx<'a> {
    pub(super) toks: &'a [lexer::Token],
    pub(super) pos: usize,
    pub(super) ci: &'a HashSet<String>,
}

impl<'a> Ctx<'a> {
pub(super) fn peek(&self) -> &lexer::Token {
        &self.toks[self.pos.min(self.toks.len() - 1)]
    }

// run f; on failure restore the position (ordered-choice / optional / repetition branch).
    pub(super) fn attempt<T>(&mut self, f: impl FnOnce(&mut Self) -> Option<T>) -> Option<T> {
        let save = self.pos;
        let outcome = f(self);
        if outcome.is_none() {
            self.pos = save;
        }
        outcome
    }

pub(super) fn lit_eq(&self, token: &lexer::Token, text: &str) -> bool {
        if self.ci.contains(&token.type_) {
            token.value.to_lowercase() == text.to_lowercase()
        } else {
            token.value == text
        }
    }

// literal "s"; returns the original token text.
    pub(super) fn lit(&mut self, text: &str) -> Option<String> {
        let token = self.peek().clone();
        if !token.eof() && self.lit_eq(&token, text) {
            self.pos += 1;
            return Some(token.value);
        }
        None
    }

// @( "a" | "b" | ... ) -- first alternative that matches
    pub(super) fn lit_any(&mut self, alts: &[&str]) -> Option<String> {
        for alternative in alts {
            if let Some(value) = self.lit(alternative) {
                return Some(value);
            }
        }
        None
    }

// @TokenType
    pub(super) fn tok(&mut self, ty: &str) -> Option<String> {
        let token = self.peek().clone();
        if !token.eof() && token.type_ == ty {
            self.pos += 1;
            return Some(token.value);
        }
        None
    }

// ---- Select ------------------------------------------------------------------------------
    // "SELECT" @@ "FROM" @@ ( "WHERE" @@ )? ( "LIMIT" @@ )?
    pub(super) fn p_select(&mut self) -> Option<Select> {
        self.lit("SELECT").and_then(|_| self.p_select_expression()).and_then(|expression| {
            self.lit("FROM").and_then(|_| self.p_table_expression()).map(|from| {
                let where_ = self.attempt(|ctx| {
                    ctx.lit("WHERE")?;
                    ctx.p_expression()
                });
                let limit = self.attempt(|ctx| {
                    ctx.lit("LIMIT")?;
                    ctx.p_lit_value()
                });
                Select { expression, from, where_, limit }
            })
        })
    }

// @"*" | @@ { "," @@ }
    pub(super) fn p_select_expression(&mut self) -> Option<SelectExpression> {
        if self.attempt(|ctx| ctx.lit("*")).is_some() {
            return Some(SelectExpression { all: true, expressions: Vec::new() });
        }
        self.p_aliased_expression().map(|first| {
            let mut expressions = vec![first];
            while let Some(expression) = self.attempt(|ctx| {
                ctx.lit(",")?;
                ctx.p_aliased_expression()
            }) {
                expressions.push(expression);
            }
            SelectExpression { all: false, expressions }
        })
    }

// @@ ( "AS"? @Ident )?
    pub(super) fn p_table_expression(&mut self) -> Option<TableExpression> {
        self.p_json_path().map(|table| {
            let as_ = self.attempt(|ctx| {
                let _ = ctx.lit("AS");
                ctx.tok("Ident")
            });
            TableExpression { table, as_: as_.unwrap_or_default() }
        })
    }

// ---- JSON path ---------------------------------------------------------------------------
    // @@ (@@)*
    pub(super) fn p_json_path(&mut self) -> Option<JSONPath> {
        let base_key = self.p_identifier()?;
        let mut elements: Vec<StdArc<JSONPathElement>> = Vec::new();
        while let Some(element) = self.attempt(super::Ctx::p_json_path_element) {
            elements.push(StdArc::new(element));
        }
        Some(JSONPath::new(base_key, elements))
    }

//   @@ | "[" @Int "]" | @".*" | @"[*]"
    pub(super) fn p_json_path_element(&mut self) -> Option<JSONPathElement> {
        if let Some(key) = self.attempt(super::Ctx::p_object_key) {
            return Some(JSONPathElement::Key(key));
        }
        if let Some(index) = self.attempt(|ctx| {
            ctx.lit("[").and_then(|_| ctx.tok("Int")).and_then(|token| ctx.lit("]").and_then(|_| engine::parse_int_base0(&token).ok()))
        }) {
            return Some(JSONPathElement::Index(index));
        }
        if self.attempt(|ctx| ctx.lit(".*")).is_some() {
            return Some(JSONPathElement::ObjectWildcard);
        }
        self.attempt(|ctx| ctx.lit("[*]"))?;
        Some(JSONPathElement::ArrayWildcard)
    }

//   "[" @LitString "]" | "." @@
    pub(super) fn p_object_key(&mut self) -> Option<ObjectKey> {
        if let Some(string) = self.attempt(|ctx| ctx.lit("[").and_then(|_| ctx.tok("LitString")).and_then(|token| ctx.lit("]").map(|_| token))) {
            return Some(ObjectKey::Lit(unquote(&string, "'")));
        }
        let id = self.attempt(|ctx| {
            ctx.lit(".")?;
            ctx.p_identifier()
        })?;
        Some(ObjectKey::Id(id))
    }

// @@ [ "AS" @Ident | "AS" @LitString ]
    pub(super) fn p_aliased_expression(&mut self) -> Option<AliasedExpression> {
        self.p_expression().map(|expression| {
            let a1 = self.attempt(|ctx| {
                ctx.lit("AS")?;
                ctx.tok("Ident")
            });
            let as_ = match a1 {
                Some(alias) => Some(alias),
                None => self.attempt(|ctx| {
                    ctx.lit("AS")?;
                    ctx.tok("LitString")
                }),
            };
            AliasedExpression { expression, as_: as_.unwrap_or_default() }
        })
    }

//   @Ident | @QuotIdent
    pub(super) fn p_identifier(&mut self) -> Option<Identifier> {
        if let Some(token) = self.tok("Ident") {
            return Some(Identifier(token));
        }
        let token = self.tok("QuotIdent")?;
        Some(Identifier(unquote(&token, "\"")))
    }

// ---- conditions --------------------------------------------------------------------------
    // @@ ( "OR" @@ )*
    pub(super) fn p_expression(&mut self) -> Option<Expression> {
        let mut and = vec![self.p_and_condition()?];
        while let Some(term) = self.attempt(|ctx| {
            ctx.lit("OR")?;
            ctx.p_and_condition()
        }) {
            and.push(term);
        }
        Some(Expression { and })
    }

// "(" @@ ( "," @@ )* ")" | "[" @@ ( "," @@ )* "]"
    pub(super) fn p_list_expr(&mut self) -> Option<ListExpr> {
        for (open, close) in [("(", ")"), ("[", "]")] {
            if let Some(elements) = self.attempt(|ctx| ctx.p_bracketed_expressions(open, close)) {
                return Some(ListExpr { elements });
            }
        }
        None
    }

// open @@ ( "," @@ )* close
    pub(super) fn p_bracketed_expressions(&mut self, open: &str, close: &str) -> Option<Vec<Expression>> {
        self.lit(open).and_then(|_| self.p_expression()).and_then(|first| {
            let mut elements = vec![first];
            self.p_comma_expressions(&mut elements);
            self.lit(close).map(|_| elements)
        })
    }

// ( "," @@ )* appended to `destination`
    pub(super) fn p_comma_expressions(&mut self, destination: &mut Vec<Expression>) {
        while let Some(expression) = self.attempt(|ctx| {
            ctx.lit(",")?;
            ctx.p_expression()
        }) {
            destination.push(expression);
        }
    }

// @@ ( "AND" @@ )*
    pub(super) fn p_and_condition(&mut self) -> Option<AndCondition> {
        let mut condition = vec![self.p_condition()?];
        while let Some(next) = self.attempt(|ctx| {
            ctx.lit("AND")?;
            ctx.p_condition()
        }) {
            condition.push(next);
        }
        Some(AndCondition { condition })
    }

//   @@ | "NOT" @@
    pub(super) fn p_condition(&mut self) -> Option<Condition> {
        if let Some(operand) = self.attempt(super::Ctx::p_condition_operand) {
            return Some(Condition::Operand(operand));
        }
        let negated = self.attempt(|ctx| {
            ctx.lit("NOT")?;
            ctx.p_condition()
        })?;
        Some(Condition::Not(Box::new(negated)))
    }

// @@ @@?
    pub(super) fn p_condition_operand(&mut self) -> Option<ConditionOperand> {
        let operand = self.p_operand()?;
        let condition_rhs = self.attempt(super::Ctx::p_condition_rhs);
        Some(ConditionOperand { operand, condition_rhs })
    }
}
