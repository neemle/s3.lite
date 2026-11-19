//! nodes.go / context.go / parser.go: parsing with lookahead branches and deepest-error tracking.
use super::build::{Conv, FieldRef, Grammar, Mode, Node, NodeId};
use super::stringer::stringer;
use crate::vendor::participle::lexer::Token;
use super::goquote::{check_float, parse_int_base0, quote};
use std::collections::HashSet;

/// A value flowing out of a node; only its presence / token text matters to the recognizer.
#[derive(Clone, Debug)]
enum Val {
    Tok(String),
    Other,
}

type Out = Option<Vec<Val>>;

/// An error of the parse; `tok` is the token whose position is printed (None: no position).
#[derive(Clone, Debug)]
enum PErr {
    Unexpected { tok: usize, expected: String },
    Msg { msg: String, tok: Option<usize> },
}

type PR = (Out, Option<PErr>);

// the outcome of one iteration of a repeated group
enum Step {
    Next,
    Stop,
    Fail(PErr),
}

#[derive(Clone)]
struct PCtx<'a> {
    grammar: &'a Grammar,
    toks: &'a [Token],
    ci: &'a HashSet<String>,
    cursor: usize,
    deepest: Option<PErr>,
    deepest_depth: usize,
    apply: Vec<StdDeferred>,
}

#[derive(Clone)]
struct StdDeferred {
    field: FieldRef,
    values: Vec<String>,
}

const LOOKAHEAD: usize = 1;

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

fn append(out: &mut Out, source: &Out) {
    if let Some(items) = source
        && !items.is_empty() {
            out.get_or_insert_with(Vec::new).extend(items.iter().cloned());
        }
}

impl<'a> PCtx<'a> {
    fn n_real(&self) -> usize {
        self.toks.len() - 1
    }

    fn peek(&self) -> &Token {
        &self.toks[self.cursor.min(self.n_real())]
    }

    fn peek_idx(&self) -> usize {
        self.cursor.min(self.n_real())
    }

    fn next(&mut self) -> Token {
        let token = self.peek().clone();
        // (what is taken is a token that was matched: not the end of the input)
        self.cursor += 1;
        token
    }

    fn unexpected(&self) -> PErr {
        PErr::Unexpected { tok: self.peek_idx(), expected: String::new() }
    }

    fn render(&self, parse_error: &PErr) -> String {
        match parse_error {
            PErr::Unexpected { tok, expected } => {
                let token = &self.toks[*tok];
                let shown = if token.eof() { "<EOF>".to_string() } else { token.value.clone() };
                let exp = if expected.is_empty() { String::new() } else { format!(" (expected {expected})") };
                format_error(Some(token), &format!("unexpected token {}{}", quote(&shown), exp))
            }
            PErr::Msg { msg, tok } => format_error(tok.map(|i| &self.toks[i]), msg),
        }
    }

    fn deepest_error(&self, error: PErr) -> PErr {
        if self.cursor >= self.deepest_depth {
            return error;
        }
        self.deepest.clone().unwrap_or(error)
    }

    fn branch(&self) -> PCtx<'a> {
        let mut fork = self.clone();
        fork.apply = Vec::new();
        fork
    }

    fn accept(&mut self, branch: PCtx<'a>) {
        self.apply.extend(branch.apply);
        self.cursor = branch.cursor;
        if branch.deepest_depth >= self.deepest_depth {
            self.deepest_depth = branch.deepest_depth;
            self.deepest = branch.deepest;
        }
    }

    fn maybe_update_error(&mut self, error: &PErr) {
        if self.cursor >= self.deepest_depth {
            self.deepest = Some(error.clone());
            self.deepest_depth = self.cursor;
        }
    }

    // Stop: true when the failed branch progressed further than the lookahead allows (the branch is then accepted).
    fn stop(&mut self, error: &PErr, branch: PCtx<'a>) -> bool {
        if branch.cursor >= self.deepest_depth {
            self.deepest = Some(error.clone());
            self.deepest_depth = branch.cursor.max(branch.deepest_depth);
        }
        if branch.cursor > self.cursor + LOOKAHEAD {
            self.accept(branch);
            return true;
        }
        false
    }

    fn defer(&mut self, field: FieldRef, parts: &[Val]) {
        if field.conv == Conv::None {
            return;
        }
        let values = parts.iter().filter_map(|x| if let Val::Tok(text) = x { Some(text.clone()) } else { None }).collect();
        self.apply.push(StdDeferred { field, values });
    }

    // Apply: setField of every deferred capture; the first error aborts without clearing the list.
    fn apply_all(&mut self) -> Option<PErr> {
        for deferred in &self.apply {
            if let Err(message) = set_field(&deferred.field, &deferred.values) {
                return Some(PErr::Msg { msg: message, tok: None });
            }
        }
        self.apply.clear();
        None
    }

    fn node(&mut self, id: NodeId) -> PR {
        let group = self.grammar;
        match &group.nodes[id] {
            Node::Strct { expr, .. } => self.strct(*expr),
            Node::Group { expr, mode } => self.group(id, *expr, *mode),
            Node::Disj(alts) => self.disjunction(alts),
            Node::Seq { .. } => self.sequence(id),
            Node::Capture { field, node } => self.capture(*field, *node),
            Node::Reference { typ } => self.reference(typ),
            Node::Literal { text, type_name } => self.literal(text, type_name.as_deref()),
        }
    }

    fn strct(&mut self, expr: NodeId) -> PR {
        let (out, error) = self.node(expr);
        if let Some(error) = error {
            let _ = self.apply_all();
            self.maybe_update_error(&error);
            return (Some(vec![Val::Other]), Some(error));
        }
        if out.is_none() {
            return (None, None);
        }
        (Some(vec![Val::Other]), self.apply_all())
    }

    fn capture(&mut self, field: FieldRef, node: Option<NodeId>) -> PR {
        let Some(node) = node else { return (None, None) };
        let (value, error) = self.node(node);
        if let Some(error) = error {
            if let Some(value) = &value {
                self.defer(field, value);
            }
            return (Some(vec![Val::Other]), Some(error));
        }
        match value {
            None => (None, None),
            Some(value) => {
                self.defer(field, &value);
                (Some(vec![Val::Other]), None)
            }
        }
    }

    fn reference(&mut self, typ: &str) -> PR {
        if self.peek().type_ != typ {
            return (None, None);
        }
        let token = self.next();
        (Some(vec![Val::Tok(token.value)]), None)
    }

    fn literal(&mut self, text: &str, token_type: Option<&str>) -> PR {
        let token = self.peek();
        let equal = if self.ci.contains(&token.type_) { equal_fold(&token.value, text) } else { token.value == text };
        if equal && token_type.is_none_or(|wanted| wanted == token.type_) {
            let token = self.next();
            return (Some(vec![Val::Tok(token.value)]), None);
        }
        (None, None)
    }

    fn sequence(&mut self, head: NodeId) -> PR {
        let group = self.grammar;
        let mut out: Out = None;
        let mut current = Some(head);
        while let Some(n) = current {
            let (node, next) = match &group.nodes[n] {
                Node::Seq { node, next } => (*node, *next),
                _ => return (out, None),
            };
            let (child, error) = self.node(node);
            append(&mut out, &child);
            if error.is_some() {
                return (out, error);
            }
            if child.is_none() {
                return self.seq_miss(head, n, out);
            }
            current = next;
        }
        (out, None)
    }

    // seq_miss - element `n` of the sequence starting at `head` did not match: the first element makes the whole sequence
    // not match, a later one is an unexpected token naming what was expected
    fn seq_miss(&self, head: NodeId, n: NodeId, out: Out) -> PR {
        if n == head {
            return (None, None);
        }
        (out, Some(PErr::Unexpected { tok: self.peek_idx(), expected: stringer(self.grammar, n) }))
    }

    fn disjunction(&mut self, alts: &[NodeId]) -> PR {
        let mut deepest = 0usize;
        let mut first: Option<(PErr, Out)> = None;
        for alternative in alts {
            let mut branch = self.branch();
            let (value, error) = branch.node(*alternative);
            if let Some(outcome) = self.alt_step(error, value, branch, (&mut deepest, &mut first)) {
                return outcome;
            }
        }
        match first {
            Some((error, value)) => {
                self.maybe_update_error(&error);
                (value, Some(error))
            }
            None => (None, None),
        }
    }

    // alt_step - one alternative of a disjunction: Some(result) ends the disjunction (an accepted branch, or an error that
    // went further than the lookahead allows), None tries the next alternative, remembering the closest error
    fn alt_step(&mut self, error: Option<PErr>, value: Out, branch: PCtx<'a>, closest: (&mut usize, &mut Option<(PErr, Out)>)) -> Option<PR> {
        if let Some(error) = error {
            let bcur = branch.cursor;
            if self.stop(&error, branch) {
                return Some((value, Some(error)));
            }
            if bcur >= *closest.0 {
                *closest.1 = Some((error, value));
                *closest.0 = bcur;
            }
            return None;
        }
        if value.is_some() {
            self.accept(branch);
            return Some((value, None));
        }
        None
    }

    fn group(&mut self, id: NodeId, expr: NodeId, mode: Mode) -> PR {
        let (min, max) = match mode {
            Mode::NonEmpty => return self.non_empty(id, expr),
            Mode::Once => return self.node(expr),
            Mode::ZeroOrOne => (0usize, 1usize),
            Mode::ZeroOrMore => (0, usize::MAX),
            Mode::OneOrMore => (1, usize::MAX),
        };
        let (mut out, matches, error) = self.repeat(expr, max);
        if error.is_some() {
            return (out, error);
        }
        if matches < min {
            let message = format!("sub-expression {} must match at least once", stringer(self.grammar, id));
            return (out, Some(PErr::Msg { msg: message, tok: Some(self.peek_idx()) }));
        }
        if min == 0 && out.is_none() {
            out = Some(Vec::new());
        }
        (out, None)
    }

    // repeat - the loop of group.Parse: up to `max` matches, each tried on a branch; an error that went further than the
    // lookahead allows stops the whole group
    fn repeat(&mut self, expr: NodeId, max: usize) -> (Out, usize, Option<PErr>) {
        let mut out: Out = None;
        let mut matches = 0usize;
        while matches < max {
            let mut branch = self.branch();
            let (value, error) = branch.node(expr);
            append(&mut out, &value);
            match self.repeat_step(error, value.is_some(), branch) {
                Step::Next => matches += 1,
                Step::Stop => break,
                Step::Fail(error) => return (out, matches, Some(error)),
            }
        }
        (out, matches, None)
    }

    fn repeat_step(&mut self, error: Option<PErr>, matched: bool, branch: PCtx<'a>) -> Step {
        if let Some(error) = error {
            self.maybe_update_error(&error);
            return if self.stop(&error, branch) { Step::Fail(error) } else { Step::Stop };
        }
        self.accept(branch);
        if matched {
            Step::Next
        } else {
            Step::Stop
        }
    }

    fn non_empty(&mut self, id: NodeId, expr: NodeId) -> PR {
        let (out, error) = self.node(expr);
        if error.is_some() {
            return (out, error);
        }
        if out.as_ref().is_none_or(std::vec::Vec::is_empty) {
            let message = format!("sub-expression {} cannot be empty", stringer(self.grammar, id));
            return (out, Some(PErr::Msg { msg: message, tok: Some(self.peek_idx()) }));
        }
        (out, None)
    }
}

// lexer.FormatError: "[line:col:] message"
fn format_error(tok: Option<&Token>, message: &str) -> String {
    match tok {
        Some(token) if token.line != 0 || token.column != 0 => format!("{}:{}: {}", token.line, token.column, message),
        _ => message.to_string(),
    }
}

// strings.EqualFold (simple folding of the characters keywords can contain)
fn equal_fold(left: &str, right: &str) -> bool {
    let fold = |character: char| match character {
        '\u{17F}' => 's',
        '\u{212A}' => 'k',
        character => character.to_lowercase().next().unwrap_or(character),
    };
    left.chars().count() == right.chars().count() && left.chars().zip(right.chars()).all(|(x, y)| x == y || fold(x) == fold(y))
}

// setField: only the conversions that can fail (ints and floats captured from tokens)
fn set_field(field: &FieldRef, values: &[String]) -> Result<(), String> {
    for value in values {
        let converted = match field.conv {
            Conv::Int => parse_int_base0(value).map(|_| ()),
            Conv::Float => check_float(value),
            Conv::None => Ok(()),
        };
        if let Err(error) = converted {
            return Err(format!("{}.{}: invalid integer {}: {}", field.strct, field.name, quote(value), error));
        }
    }
    Ok(())
}
