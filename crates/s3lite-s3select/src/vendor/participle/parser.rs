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
use crate::vendor::participle::ctx::Ctx;
use crate::vendor::participle::nesting_unquote::check_nesting;

// ---------------------------------------------------------------------------------------------
// Parser / options
// ---------------------------------------------------------------------------------------------

/// participle.Parser
pub struct Parser {
    lexer: lexer::Definition,
    case_insensitive: HashSet<String>,
    engine: StdArc<engine::Grammar>,
}

impl Parser {
/// participle.MustBuild: the parser of a lexer and a compiled grammar; the token types in `case_insensitive` match
    /// their literals in any case.
    pub(crate) fn new(lexer: lexer::Definition, case_insensitive: &[&str], engine: engine::Grammar) -> Parser {
        Parser {
            lexer,
            case_insensitive: case_insensitive.iter().map(ToString::to_string).collect(),
            engine: StdArc::new(engine),
        }
    }

/// ParseString parses a SELECT statement.
    pub(crate) fn parse_string(&self, text: &str) -> Result<Select> {
        let toks = self.lexer.lex(text)?;
        check_nesting(&toks)?;
        engine::parse(&self.engine, &toks, &self.case_insensitive).map_err(|message| anyhow!("{message}"))?;
        let mut ctx = Ctx { toks: &toks, pos: 0, ci: &self.case_insensitive };
        // (the engine accepted the statement: the parser of the AST reads all of it)
        Ok(ctx.p_select().expect("the statement the engine accepted is parsed"))
    }
}
