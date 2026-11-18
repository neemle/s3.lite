//! Grammar compilation (grammar.go / struct.go): struct tags -> node graph.
use super::tags::{lex_tag, Tk};
use std::collections::HashMap;

pub(crate) type NodeId = usize;

/// Conv - how setField converts the captured token (the only conversions that can fail).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Conv {
    None,
    Int,
    Float,
}

/// FieldDef - one tagged struct field: Go name, tag text, struct type behind `@@`, token conversion.
pub struct FieldDef {
    pub name: &'static str,
    pub tag: &'static str,
    pub target: Option<&'static str>,
    pub conv: Conv,
}

/// StructDef - a Go struct of the grammar.
pub struct StructDef {
    pub name: &'static str,
    pub fields: &'static [FieldDef],
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct FieldRef {
    pub strct: &'static str,
    pub name: &'static str,
    pub conv: Conv,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Mode {
    Once,
    ZeroOrOne,
    ZeroOrMore,
    OneOrMore,
    NonEmpty,
}

#[derive(Debug)]
pub enum Node {
    Strct { name: &'static str, expr: NodeId },
    Group { expr: NodeId, mode: Mode },
    Disj(Vec<NodeId>),
    Seq { node: NodeId, next: Option<NodeId> },
    Capture { field: FieldRef, node: Option<NodeId> },
    Reference { typ: String },
    Literal { text: String, type_name: Option<String> },
}

#[derive(Debug)]
pub struct Grammar {
    pub(super) nodes: Vec<Node>,
    pub(super) root: NodeId,
}

struct SLex {
    toks: Vec<(Tk, usize)>,
    pos: usize,
    last_field: usize,
}

impl SLex {
    fn new(def: &StructDef) -> Result<SLex, String> {
        let mut toks = Vec::new();
        for (i, f) in def.fields.iter().enumerate() {
            for token in lex_tag(f.tag)? {
                toks.push((token, i));
            }
        }
        Ok(SLex { toks, pos: 0, last_field: 0 })
    }

    fn peek(&self) -> Option<&Tk> {
        self.toks.get(self.pos).map(|token| &token.0)
    }

    fn next(&mut self) -> Option<Tk> {
        let token = self.toks.get(self.pos)?.clone();
        self.pos += 1;
        self.last_field = token.1;
        Some(token.0)
    }

    fn is_ch(&self, character: char) -> bool {
        self.peek() == Some(&Tk::Ch(character))
    }
}

struct Builder<'a> {
    defs: &'a [StructDef],
    nodes: Vec<Node>,
    memo: HashMap<&'static str, NodeId>,
    symbols: &'a [&'a str],
}

impl Grammar {
    /// build - compiles the struct `root` of `defs`; `symbols` are the lexer's token type names.
    pub fn build(root: &'static str, defs: &[StructDef], symbols: &[&str]) -> Result<Grammar, String> {
        let mut builder = Builder { defs, nodes: Vec::new(), memo: HashMap::new(), symbols };
        let root = builder.parse_type(root)?;
        Ok(Grammar { nodes: builder.nodes, root })
    }
}

impl<'a> Builder<'a> {
    fn push(&mut self, n: Node) -> NodeId {
        self.nodes.push(n);
        self.nodes.len() - 1
    }

    fn def(&self, name: &str) -> Result<&'a StructDef, String> {
        self.defs.iter().find(|definition| definition.name == name).ok_or_else(|| format!("unknown struct {name}"))
    }

    fn parse_type(&mut self, name: &str) -> Result<NodeId, String> {
        let def = self.def(name)?;
        if let Some(id) = self.memo.get(def.name) {
            return Ok(*id);
        }
        let mut sl = SLex::new(def)?;
        let id = self.push(Node::Strct { name: def.name, expr: usize::MAX });
        self.memo.insert(def.name, id);
        let error = self.parse_disjunction(&mut sl, def)?.ok_or_else(|| format!("no grammar found in {name}"))?;
        if sl.peek().is_some() {
            return Err(format!("unexpected input in {name}"));
        }
        self.nodes[id] = Node::Strct { name: def.name, expr: error };
        Ok(id)
    }

    fn parse_disjunction(&mut self, sl: &mut SLex, def: &'a StructDef) -> Result<Option<NodeId>, String> {
        let mut alts = Vec::new();
        loop {
            let n = self.parse_sequence(sl, def)?.ok_or("alternative expression cannot be empty")?;
            alts.push(n);
            if !sl.is_ch('|') {
                break;
            }
            sl.next();
        }
        if alts.len() == 1 {
            return Ok(Some(alts[0]));
        }
        Ok(Some(self.push(Node::Disj(alts))))
    }

    fn parse_sequence(&mut self, sl: &mut SLex, def: &'a StructDef) -> Result<Option<NodeId>, String> {
        let mut terms = Vec::new();
        while sl.peek().is_some() {
            match self.parse_term(sl, def)? {
                Some(token) => terms.push(token),
                None => break,
            }
        }
        if terms.is_empty() {
            return Ok(None);
        }
        let mut next: Option<NodeId> = None;
        let mut head = 0;
        for token in terms.iter().rev() {
            head = self.push(Node::Seq { node: *token, next });
            next = Some(head);
        }
        // a single element is the node itself (grammar.go parseSequence)
        Ok(Some(if terms.len() == 1 { terms[0] } else { head }))
    }

    fn parse_term(&mut self, sl: &mut SLex, def: &'a StructDef) -> Result<Option<NodeId>, String> {
        let token = self.parse_term_no_modifiers(sl, def)?;
        let mode = match sl.peek() {
            Some(Tk::Ch('!')) => Mode::NonEmpty,
            Some(Tk::Ch('+')) => Mode::OneOrMore,
            Some(Tk::Ch('*')) => Mode::ZeroOrMore,
            Some(Tk::Ch('?')) => Mode::ZeroOrOne,
            _ => return Ok(token),
        };
        sl.next();
        let expr = token.ok_or("modifier without a term")?;
        Ok(Some(self.push(Node::Group { expr, mode })))
    }

    fn parse_term_no_modifiers(&mut self, sl: &mut SLex, def: &'a StructDef) -> Result<Option<NodeId>, String> {
        match sl.peek().cloned() {
            Some(Tk::Ch('@')) => self.parse_capture(sl, def).map(Some),
            Some(Tk::Str(_)) => self.parse_literal(sl).map(Some),
            Some(Tk::Ch('[')) => self.parse_bracketed(sl, def, ']', Mode::ZeroOrOne).map(Some),
            Some(Tk::Ch('{')) => self.parse_bracketed(sl, def, '}', Mode::ZeroOrMore).map(Some),
            Some(Tk::Ch('(')) => self.parse_bracketed(sl, def, ')', Mode::Once).map(Some),
            Some(Tk::Ident(_)) => self.parse_reference(sl).map(Some),
            Some(Tk::Ch('!')) => Err("negation is not supported".to_string()),
            _ => Ok(None),
        }
    }

    fn parse_bracketed(&mut self, sl: &mut SLex, def: &'a StructDef, close: char, mode: Mode) -> Result<NodeId, String> {
        sl.next();
        let expr = self.parse_disjunction(sl, def)?.ok_or("empty group")?;
        if sl.next() != Some(Tk::Ch(close)) {
            return Err(format!("expected {close}"));
        }
        Ok(self.push(Node::Group { expr, mode }))
    }

    fn parse_capture(&mut self, sl: &mut SLex, def: &'a StructDef) -> Result<NodeId, String> {
        sl.next();
        let fd = &def.fields[sl.last_field];
        let field = FieldRef { strct: def.name, name: fd.name, conv: fd.conv };
        if sl.is_ch('@') {
            sl.next();
            let target = fd.target.ok_or_else(|| format!("{}.{}: @@ without a target", def.name, fd.name))?;
            let n = self.parse_type(target)?;
            return Ok(self.push(Node::Capture { field, node: Some(n) }));
        }
        let node = self.parse_term_no_modifiers(sl, def)?;
        Ok(self.push(Node::Capture { field, node }))
    }

    fn parse_reference(&mut self, sl: &mut SLex) -> Result<NodeId, String> {
        let name = match sl.next() {
            Some(Tk::Ident(n)) => n,
            other => return Err(format!("expected identifier but got {other:?}")),
        };
        if !self.symbols.contains(&name.as_str()) {
            return Err(format!("unknown token type {name:?}"));
        }
        Ok(self.push(Node::Reference { typ: name }))
    }

    fn parse_literal(&mut self, sl: &mut SLex) -> Result<NodeId, String> {
        let text = match sl.next() {
            Some(Tk::Str(text)) => text,
            other => return Err(format!("expected quoted string but got {other:?}")),
        };
        let mut token = None;
        if sl.is_ch(':') {
            sl.next();
            match sl.next() {
                Some(Tk::Ident(n)) if self.symbols.contains(&n.as_str()) => token = Some(n),
                other => return Err(format!("bad literal type constraint {other:?}")),
            }
        }
        Ok(self.push(Node::Literal { text, type_name: token }))
    }
}
