use crate::vendor::participle::engine::build::{Conv, FieldRef, Grammar, Mode, Node, NodeId};
use crate::vendor::participle::engine::stringer::stringer;
use crate::vendor::participle::lexer::Token;
use crate::vendor::participle::engine::goquote::{check_float, parse_int_base0, quote};
use std::collections::HashSet;
use crate::vendor::participle::engine::run::out::Out;
use crate::vendor::participle::engine::run::p_ctx::PCtx;

/// parse - Parser.ParseString after lexing: Ok when `toks` (ending with the EOF token) form a Select, else the exact
/// error text of participle v0.7.1.
pub fn parse(grammar: &Grammar, toks: &[Token], ci: &HashSet<String>) -> Result<(), String> {
    let mut ctx = PCtx { grammar: grammar, toks, ci, cursor: 0, deepest: None, deepest_depth: 0, apply: Vec::new() };
    let (out, error) = ctx.node(grammar.root);
    if let Some(error) = error {
        return Err(ctx.render(&error));
    }
    if out.is_none() {
        let error = ctx.deepest_error(ctx.unexpected());
        return Err(ctx.render(&error));
    }
    if !ctx.peek().eof() {
        let error = ctx.deepest_error(ctx.unexpected());
        return Err(ctx.render(&error));
    }
    Ok(())
}

pub(super) fn append(out: &mut Out, source: &Out) {
    if let Some(items) = source
        && !items.is_empty() {
            out.get_or_insert_with(Vec::new).extend(items.iter().cloned());
        }
}

// lexer.FormatError: "[line:col:] message"
pub(super) fn format_error(tok: Option<&Token>, message: &str) -> String {
    match tok {
        Some(token) => format!("{}:{}: {}", token.line, token.column, message),
        None => message.to_string(),
    }
}

// strings.EqualFold (simple folding of the characters keywords can contain)
pub(super) fn equal_fold(left: &str, right: &str) -> bool {
    let fold = |character: char| match character {
        '\u{17F}' => 's',
        '\u{212A}' => 'k',
        character => character.to_lowercase().next().unwrap_or(character),
    };
    left.chars().count() == right.chars().count() && left.chars().zip(right.chars()).all(|(x, y)| x == y || fold(x) == fold(y))
}

// setField: only the conversions that can fail (ints and floats captured from tokens)
pub(super) fn set_field(field: &FieldRef, conv: Conv, values: &[String]) -> Result<(), String> {
    for value in values {
        let converted = match conv {
            Conv::Int => parse_int_base0(value).map(|_| ()),
            Conv::Float => check_float(value),
        };
        if let Err(error) = converted {
            return Err(format!("{}.{}: invalid integer {}: {}", field.strct, field.name, quote(value), error));
        }
    }
    Ok(())
}
