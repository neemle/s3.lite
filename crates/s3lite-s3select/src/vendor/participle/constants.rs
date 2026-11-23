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

/// Deepest nesting of `(` / `[` (sub-expressions, function calls, lists) a statement may have. The recursive-descent
/// parser and the grammar engine use ~20 KiB of stack per level in a debug build; without a bound a query of a few
/// hundred parentheses aborts the whole process with a stack overflow. Real queries nest a handful of levels.
pub(crate) const MAX_NESTING: usize = 32;

/// Longest run of consecutive `NOT` keywords (`NOT NOT NOT x`), each one a recursion level of the condition grammar.
pub(crate) const MAX_NOT_RUN: usize = 200;
