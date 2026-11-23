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

impl<'a> Ctx<'a> {
//   @@ | @@ | "IN" @@ | @@
    pub(super) fn p_condition_rhs(&mut self) -> Option<ConditionRHS> {
        if let Some(compare) = self.attempt(super::Ctx::p_compare) {
            return Some(ConditionRHS::Compare(compare));
        }
        if let Some(between) = self.attempt(super::Ctx::p_between) {
            return Some(ConditionRHS::Between(between));
        }
        if let Some(in_) = self.attempt(|ctx| {
            ctx.lit("IN")?;
            ctx.p_in()
        }) {
            return Some(ConditionRHS::In(in_));
        }
        let like = self.attempt(super::Ctx::p_like)?;
        Some(ConditionRHS::Like(like))
    }

// @( "<>" | "<=" | ">=" | "=" | "<" | ">" | "!=" | "IS" "NOT" | "IS" ) @@
    pub(super) fn p_compare(&mut self) -> Option<Compare> {
        let operator = if let Some(symbol) = self.lit_any(&["<>", "<=", ">=", "=", "<", ">", "!="]) {
            CompareOperator::from_symbol(&symbol)
        } else if self
            .attempt(|ctx| {
                ctx.lit("IS")?;
                ctx.lit("NOT")
            })
            .is_some()
        {
            CompareOperator::IsNot
        } else {
            self.lit("IS")?;
            CompareOperator::Is
        };
        self.p_operand().map(|operand| Compare { operator, operand })
    }

// "NOT"? "LIKE" @@ ( "ESCAPE" @@ )?
    pub(super) fn p_like(&mut self) -> Option<Like> {
        let not = self.attempt(|ctx| ctx.lit("NOT")).is_some();
        self.lit("LIKE")?;
        self.p_operand().map(|pattern| {
            let escape_char = self.attempt(|ctx| {
                ctx.lit("ESCAPE")?;
                ctx.p_operand()
            });
            Like { not, pattern, escape_char }
        })
    }

// "NOT"? "BETWEEN" @@ "AND" @@
    pub(super) fn p_between(&mut self) -> Option<Between> {
        let not = self.attempt(|ctx| ctx.lit("NOT")).is_some();
        self.lit("BETWEEN")?;
        self.p_operand().and_then(|start| self.lit("AND").and_then(|_| self.p_operand()).map(|end| Between { not, start, end }))
    }

//   @@ | @@
    pub(super) fn p_in(&mut self) -> Option<In> {
        if let Some(path) = self.attempt(super::Ctx::p_json_path) {
            return Some(In::Path(path));
        }
        self.attempt(super::Ctx::p_list_expr).map(In::List)
    }

// ---- operands ----------------------------------------------------------------------------
    // @@ (@@)*
    pub(super) fn p_operand(&mut self) -> Option<Operand> {
        let left = self.p_mult_op()?;
        let mut right: Vec<(ArithOp, MultOp)> = Vec::new();
        while let Some(factor) = self.attempt(|ctx| {
            ctx.lit_any(&["+", "-"]).and_then(|symbol| ctx.p_mult_op().map(|term| (ArithOp::from_symbol(&symbol), term)))
        }) {
            right.push(factor);
        }
        Some(Operand { left, right })
    }
}
