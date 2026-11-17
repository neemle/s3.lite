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
    g: &'a Grammar,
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
pub fn parse(g: &Grammar, toks: &[Token], ci: &HashSet<String>) -> Result<(), String> {
    let mut ctx = PCtx { g, toks, ci, cursor: 0, deepest: None, deepest_depth: 0, apply: Vec::new() };
    let (out, err) = ctx.node(g.root);
    if let Some(e) = err {
        return Err(ctx.render(&e));
    }
    if out.is_none() {
        let e = ctx.deepest_error(ctx.unexpected());
        return Err(ctx.render(&e));
    }
    if !ctx.peek().EOF() {
        let e = ctx.deepest_error(ctx.unexpected());
        return Err(ctx.render(&e));
    }
    Ok(())
}

fn append(out: &mut Out, v: &Out) {
    if let Some(v) = v {
        if !v.is_empty() {
            out.get_or_insert_with(Vec::new).extend(v.iter().cloned());
        }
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
        let t = self.peek().clone();
        if self.cursor < self.n_real() {
            self.cursor += 1;
        }
        t
    }

    fn unexpected(&self) -> PErr {
        PErr::Unexpected { tok: self.peek_idx(), expected: String::new() }
    }

    fn render(&self, e: &PErr) -> String {
        match e {
            PErr::Unexpected { tok, expected } => {
                let t = &self.toks[*tok];
                let shown = if t.EOF() { "<EOF>".to_string() } else { t.Value.clone() };
                let exp = if expected.is_empty() { String::new() } else { format!(" (expected {})", expected) };
                format_error(Some(t), &format!("unexpected token {}{}", quote(&shown), exp))
            }
            PErr::Msg { msg, tok } => format_error(tok.map(|i| &self.toks[i]), msg),
        }
    }

    fn deepest_error(&self, err: PErr) -> PErr {
        if self.cursor >= self.deepest_depth {
            return err;
        }
        self.deepest.clone().unwrap_or(err)
    }

    fn branch(&self) -> PCtx<'a> {
        let mut b = self.clone();
        b.apply = Vec::new();
        b
    }

    fn accept(&mut self, branch: PCtx<'a>) {
        self.apply.extend(branch.apply);
        self.cursor = branch.cursor;
        if branch.deepest_depth >= self.deepest_depth {
            self.deepest_depth = branch.deepest_depth;
            self.deepest = branch.deepest;
        }
    }

    fn maybe_update_error(&mut self, err: &PErr) {
        if self.cursor >= self.deepest_depth {
            self.deepest = Some(err.clone());
            self.deepest_depth = self.cursor;
        }
    }

    // Stop: true when the failed branch progressed further than the lookahead allows (the branch is then accepted).
    fn stop(&mut self, err: &PErr, branch: PCtx<'a>) -> bool {
        if branch.cursor >= self.deepest_depth {
            self.deepest = Some(err.clone());
            self.deepest_depth = branch.cursor.max(branch.deepest_depth);
        }
        if branch.cursor > self.cursor + LOOKAHEAD {
            self.accept(branch);
            return true;
        }
        false
    }

    fn defer(&mut self, field: FieldRef, v: &[Val]) {
        if field.conv == Conv::None {
            return;
        }
        let values = v.iter().filter_map(|x| if let Val::Tok(s) = x { Some(s.clone()) } else { None }).collect();
        self.apply.push(StdDeferred { field, values });
    }

    // Apply: setField of every deferred capture; the first error aborts without clearing the list.
    fn apply_all(&mut self) -> Option<PErr> {
        for d in &self.apply {
            if let Err(msg) = set_field(&d.field, &d.values) {
                return Some(PErr::Msg { msg, tok: None });
            }
        }
        self.apply.clear();
        None
    }

    fn node(&mut self, id: NodeId) -> PR {
        let g = self.g;
        match &g.nodes[id] {
            Node::Strct { expr, .. } => self.strct(*expr),
            Node::Group { expr, mode } => self.group(id, *expr, *mode),
            Node::Disj(alts) => self.disjunction(alts),
            Node::Seq { .. } => self.sequence(id),
            Node::Capture { field, node } => self.capture(*field, *node),
            Node::Reference { typ } => self.reference(typ),
            Node::Literal { s, t } => self.literal(s, t.as_deref()),
        }
    }

    fn strct(&mut self, expr: NodeId) -> PR {
        let (out, err) = self.node(expr);
        if let Some(e) = err {
            let _ = self.apply_all();
            self.maybe_update_error(&e);
            return (Some(vec![Val::Other]), Some(e));
        }
        if out.is_none() {
            return (None, None);
        }
        (Some(vec![Val::Other]), self.apply_all())
    }

    fn capture(&mut self, field: FieldRef, node: Option<NodeId>) -> PR {
        let node = match node {
            Some(n) => n,
            None => return (None, None),
        };
        let (v, err) = self.node(node);
        if let Some(e) = err {
            if let Some(v) = &v {
                self.defer(field, v);
            }
            return (Some(vec![Val::Other]), Some(e));
        }
        match v {
            None => (None, None),
            Some(v) => {
                self.defer(field, &v);
                (Some(vec![Val::Other]), None)
            }
        }
    }

    fn reference(&mut self, typ: &str) -> PR {
        if self.peek().Type != typ {
            return (None, None);
        }
        let t = self.next();
        (Some(vec![Val::Tok(t.Value)]), None)
    }

    fn literal(&mut self, s: &str, t: Option<&str>) -> PR {
        let tok = self.peek();
        let equal = if self.ci.contains(&tok.Type) { equal_fold(&tok.Value, s) } else { tok.Value == s };
        if equal && t.map_or(true, |t| t == tok.Type) {
            let tok = self.next();
            return (Some(vec![Val::Tok(tok.Value)]), None);
        }
        (None, None)
    }

    fn sequence(&mut self, head: NodeId) -> PR {
        let g = self.g;
        let mut out: Out = None;
        let mut cur = Some(head);
        while let Some(n) = cur {
            let (node, next) = match &g.nodes[n] {
                Node::Seq { node, next } => (*node, *next),
                _ => return (out, None),
            };
            let (child, err) = self.node(node);
            append(&mut out, &child);
            if err.is_some() {
                return (out, err);
            }
            if child.is_none() {
                return self.seq_miss(head, n, out);
            }
            cur = next;
        }
        (out, None)
    }

    // seq_miss - element `n` of the sequence starting at `head` did not match: the first element makes the whole sequence
    // not match, a later one is an unexpected token naming what was expected
    fn seq_miss(&self, head: NodeId, n: NodeId, out: Out) -> PR {
        if n == head {
            return (None, None);
        }
        (out, Some(PErr::Unexpected { tok: self.peek_idx(), expected: stringer(self.g, n) }))
    }

    fn disjunction(&mut self, alts: &[NodeId]) -> PR {
        let mut deepest = 0usize;
        let mut first: Option<(PErr, Out)> = None;
        for a in alts {
            let mut branch = self.branch();
            let (value, err) = branch.node(*a);
            if let Some(r) = self.alt_step(err, value, branch, (&mut deepest, &mut first)) {
                return r;
            }
        }
        match first {
            Some((e, v)) => {
                self.maybe_update_error(&e);
                (v, Some(e))
            }
            None => (None, None),
        }
    }

    // alt_step - one alternative of a disjunction: Some(result) ends the disjunction (an accepted branch, or an error that
    // went further than the lookahead allows), None tries the next alternative, remembering the closest error
    fn alt_step(&mut self, err: Option<PErr>, value: Out, branch: PCtx<'a>, closest: (&mut usize, &mut Option<(PErr, Out)>)) -> Option<PR> {
        if let Some(e) = err {
            let bcur = branch.cursor;
            if self.stop(&e, branch) {
                return Some((value, Some(e)));
            }
            if bcur >= *closest.0 {
                *closest.1 = Some((e, value));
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
        let (mut out, matches, err) = self.repeat(expr, max);
        if err.is_some() {
            return (out, err);
        }
        if matches < min {
            let msg = format!("sub-expression {} must match at least once", stringer(self.g, id));
            return (out, Some(PErr::Msg { msg, tok: Some(self.peek_idx()) }));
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
            let (v, err) = branch.node(expr);
            append(&mut out, &v);
            match self.repeat_step(err, v.is_some(), branch) {
                Step::Next => matches += 1,
                Step::Stop => break,
                Step::Fail(e) => return (out, matches, Some(e)),
            }
        }
        (out, matches, None)
    }

    fn repeat_step(&mut self, err: Option<PErr>, matched: bool, branch: PCtx<'a>) -> Step {
        if let Some(e) = err {
            self.maybe_update_error(&e);
            return if self.stop(&e, branch) { Step::Fail(e) } else { Step::Stop };
        }
        self.accept(branch);
        if matched {
            Step::Next
        } else {
            Step::Stop
        }
    }

    fn non_empty(&mut self, id: NodeId, expr: NodeId) -> PR {
        let (out, err) = self.node(expr);
        if err.is_some() {
            return (out, err);
        }
        if out.as_ref().map_or(true, std::vec::Vec::is_empty) {
            let msg = format!("sub-expression {} cannot be empty", stringer(self.g, id));
            return (out, Some(PErr::Msg { msg, tok: Some(self.peek_idx()) }));
        }
        (out, None)
    }
}

// lexer.FormatError: "[line:col:] message"
fn format_error(tok: Option<&Token>, msg: &str) -> String {
    match tok {
        Some(t) if t.Line != 0 || t.Column != 0 => format!("{}:{}: {}", t.Line, t.Column, msg),
        _ => msg.to_string(),
    }
}

// strings.EqualFold (simple folding of the characters keywords can contain)
fn equal_fold(a: &str, b: &str) -> bool {
    let fold = |c: char| match c {
        '\u{17F}' => 's',
        '\u{212A}' => 'k',
        c => c.to_lowercase().next().unwrap_or(c),
    };
    a.chars().count() == b.chars().count() && a.chars().zip(b.chars()).all(|(x, y)| x == y || fold(x) == fold(y))
}

// setField: only the conversions that can fail (ints and floats captured from tokens)
fn set_field(field: &FieldRef, values: &[String]) -> Result<(), String> {
    for v in values {
        let r = match field.conv {
            Conv::Int => parse_int_base0(v).map(|_| ()),
            Conv::Float => check_float(v),
            Conv::None => Ok(()),
        };
        if let Err(e) = r {
            return Err(format!("{}.{}: invalid integer {}: {}", field.strct, field.name, quote(v), e));
        }
    }
    Ok(())
}
