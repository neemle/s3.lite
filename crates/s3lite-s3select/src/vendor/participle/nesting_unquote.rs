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
use crate::vendor::participle::constants::{MAX_NESTING, MAX_NOT_RUN};

/// check_nesting rejects a token stream that nests deeper than the parser can recurse. Linear time, so the check
/// is also what keeps the backtracking parser away from pathological input.
pub(super) fn check_nesting(toks: &[lexer::Token]) -> Result<()> {
    let (mut depth, mut not_run) = (0usize, 0usize);
    for token in toks {
        match token.value.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            _ => {}
        }
        not_run = if token.value.eq_ignore_ascii_case("not") { not_run + 1 } else { 0 };
        if depth > MAX_NESTING || not_run > MAX_NOT_RUN {
            return Err(anyhow!("{}:{}: expression is nested too deeply", token.line, token.column));
        }
    }
    Ok(())
}

// unquote removes the enclosing quote characters of a literal token and translates the doubled quotes inside.
pub(super) fn unquote(token: &str, quote: &str) -> String {
    token[1..token.len() - 1].replace(&format!("{quote}{quote}"), quote)
}

// the function of a name of the simple argument functions (the aggregations have their own state)
pub(super) fn simple_function(name: &str, args: Vec<Expression>) -> FuncExpr {
    let simple = match name.to_uppercase().as_str() {
        "AVG" => return FuncExpr::Aggregate(Aggregate::avg(args)),
        "MAX" => return FuncExpr::Aggregate(Aggregate::max(args)),
        "MIN" => return FuncExpr::Aggregate(Aggregate::min(args)),
        "SUM" => return FuncExpr::Aggregate(Aggregate::sum(args)),
        "COALESCE" => SimpleFunc::Coalesce,
        "NULLIF" => SimpleFunc::NullIf,
        "TO_STRING" => SimpleFunc::ToString,
        "TO_TIMESTAMP" => SimpleFunc::ToTimestamp,
        "UTCNOW" => SimpleFunc::UtcNow,
        "CHAR_LENGTH" => SimpleFunc::CharLength,
        "CHARACTER_LENGTH" => SimpleFunc::CharacterLength,
        "LOWER" => SimpleFunc::Lower,
        _ => SimpleFunc::Upper,
    };
    FuncExpr::Simple(simple, args)
}

// the unit of the time word of EXTRACT, DATE_ADD and DATE_DIFF (upper case)
pub(super) fn time_part(word: &str) -> TimePart {
    match word {
        "YEAR" => TimePart::Year,
        "MONTH" => TimePart::Month,
        "DAY" => TimePart::Day,
        "HOUR" => TimePart::Hour,
        "MINUTE" => TimePart::Minute,
        _ => TimePart::Second,
    }
}
