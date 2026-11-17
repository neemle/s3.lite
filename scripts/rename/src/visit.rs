//! The syn visitor that classifies every identifier by its syntactic role.  Two modes share the handlers:
//! collect (find the definitions that need a new name) and apply (turn every use of a collected name into edits).
//! Uses are resolved by role and by the group of definitions a name belongs to (functions, fields, locals, modules,
//! lifetimes, macros, constants, types), which is what makes a field `Error` and the type `Error` independent.

use crate::names::{self, Rule};
use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{BTreeSet, HashMap, HashSet};
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::*;

pub const FN: u8 = 1;
pub const FIELD: u8 = 2;
pub const VAR: u8 = 4;
pub const MOD: u8 = 8;
pub const LT: u8 = 16;
pub const MAC: u8 = 32;
pub const CONST: u8 = 64;
pub const TY: u8 = 128;
pub const ALL: [u8; 8] = [FN, FIELD, VAR, MOD, LT, MAC, CONST, TY];

pub fn gname(g: u8) -> &'static str {
    match g {
        FN => "fn",
        FIELD => "field",
        VAR => "var",
        MOD => "mod",
        LT => "lifetime",
        MAC => "macro",
        CONST => "const",
        TY => "type",
        _ => "?",
    }
}

pub fn convert(g: u8, old: &str) -> String {
    match g {
        CONST => names::upper(old),
        TY => names::camel(old),
        _ => names::snake(old),
    }
}

pub fn conforming(g: u8, name: &str) -> bool {
    match g {
        CONST => names::is_upper(name),
        TY => names::is_camel(name),
        _ => names::is_snake(name),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub end: usize,
    pub text: String,
}

#[derive(Default)]
pub struct Shared {
    /// name -> bit set of the groups that define it with a non conforming spelling
    pub d: HashMap<String, u8>,
    /// every type like name (struct, enum, trait, alias, variant, type parameter, external type import)
    pub type_names: HashSet<String>,
    /// names that can be used as a value without a path prefix: tuple and unit structs, enum variants, Some/None/Ok/Err
    pub ctor_names: HashSet<String>,
    /// file -> (byte offset, name) of the variables rustc flagged (tells bindings from constants and variants of the same spelling)
    pub var_pos: HashMap<String, Vec<(usize, String)>>,
    /// (group, old) -> new, from the overrides file and the collision resolution
    pub overrides: HashMap<(u8, String), String>,
    /// (group, old) -> number of renamed tokens
    pub stats: HashMap<(u8, String), usize>,
    pub amb: BTreeSet<String>,
    pub catchall: HashMap<String, usize>,
    pub pins: Vec<String>,
    pub notes: BTreeSet<String>,
    pub macro_stringify: BTreeSet<String>,
    pub fmt_inline: usize,
    pub unparsed_files: Vec<String>,
}

impl Shared {
    pub fn new_name(&self, g: u8, old: &str) -> String {
        if let Some(n) = self.overrides.get(&(g, old.to_string())) {
            return n.clone();
        }
        convert(g, old)
    }
}

/// macro name -> index of the format string argument
fn fmt_index(name: &str) -> Option<usize> {
    Some(match name {
        "format" | "print" | "println" | "eprint" | "eprintln" | "panic" | "unreachable" | "todo" | "unimplemented" | "format_args" | "anyhow" | "bail"
        | "error" | "warn" | "info" | "debug" | "trace" | "span" | "event" | "info_span" | "debug_span" | "warn_span" | "error_span" | "trace_span" => 0,
        "write" | "writeln" | "assert" | "debug_assert" | "ensure" => 1,
        "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => 2,
        _ => return None,
    })
}

const NO_TOUCH_MACROS: &[&str] = &["stringify", "concat", "include_str", "include_bytes", "include", "env", "option_env", "cfg", "line", "column", "file", "module_path", "compile_error"];

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}
fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

pub struct V<'s> {
    pub apply: bool,
    pub src: &'s str,
    pub file: String,
    pub file_is_modrs: bool,
    pub sh: &'s mut Shared,
    pub edits: Vec<Edit>,
    handled: HashSet<usize>,
    in_foreign: bool,
    fmt_ctx: bool,
    locals: Vec<HashSet<String>>,
}

fn nm(id: &Ident) -> String {
    let s = id.to_string();
    s.strip_prefix("r#").map(str::to_string).unwrap_or(s)
}

fn rg(id: &Ident) -> (usize, usize) {
    let r = id.span().byte_range();
    (r.start, r.end)
}

fn first_byte(n: &impl ToTokens) -> usize {
    n.to_token_stream().into_iter().next().map(|t| t.span().byte_range().start).unwrap_or(0)
}

pub fn has_attr(attrs: &[Attribute], name: &str) -> bool {
    attrs.iter().any(|a| a.path().is_ident(name))
}

#[derive(Default, Clone)]
struct SerdeAttr {
    rename_ser: Option<String>,
    rename_de: Option<String>,
    all_ser: Option<Rule>,
    all_de: Option<Rule>,
    all_fields_ser: Option<Rule>,
    all_fields_de: Option<Rule>,
    skip: bool,
    flatten: bool,
    transparent: bool,
    delegate: bool,
}

fn lit_str(e: &Expr) -> Option<String> {
    if let Expr::Lit(ExprLit { lit: Lit::Str(s), .. }) = e { Some(s.value()) } else { None }
}

fn parse_serde(attrs: &[Attribute]) -> SerdeAttr {
    let mut out = SerdeAttr::default();
    for a in attrs.iter().filter(|a| a.path().is_ident("serde")) {
        let Ok(items) = a.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) else { continue };
        for m in items {
            let key = m.path().get_ident().map(|i| i.to_string()).unwrap_or_default();
            match &m {
                Meta::Path(_) => match key.as_str() {
                    "skip" => out.skip = true,
                    "flatten" => out.flatten = true,
                    "transparent" => out.transparent = true,
                    _ => {}
                },
                Meta::NameValue(nv) => {
                    let v = lit_str(&nv.value);
                    match key.as_str() {
                        "rename" => {
                            out.rename_ser = v.clone();
                            out.rename_de = v;
                        }
                        "rename_all" => {
                            let r = v.as_deref().and_then(Rule::parse);
                            out.all_ser = r;
                            out.all_de = r;
                        }
                        "rename_all_fields" => {
                            let r = v.as_deref().and_then(Rule::parse);
                            out.all_fields_ser = r;
                            out.all_fields_de = r;
                        }
                        "into" | "from" | "try_from" => out.delegate = true,
                        _ => {}
                    }
                }
                Meta::List(l) => {
                    let Ok(inner) = Punctuated::<Meta, Token![,]>::parse_terminated.parse2(l.tokens.clone()) else { continue };
                    for im in inner {
                        let ik = im.path().get_ident().map(|i| i.to_string()).unwrap_or_default();
                        let Meta::NameValue(nv) = &im else { continue };
                        let v = lit_str(&nv.value);
                        match (key.as_str(), ik.as_str()) {
                            ("rename", "serialize") => out.rename_ser = v,
                            ("rename", "deserialize") => out.rename_de = v,
                            ("rename_all", "serialize") => out.all_ser = v.as_deref().and_then(Rule::parse),
                            ("rename_all", "deserialize") => out.all_de = v.as_deref().and_then(Rule::parse),
                            ("rename_all_fields", "serialize") => out.all_fields_ser = v.as_deref().and_then(Rule::parse),
                            ("rename_all_fields", "deserialize") => out.all_fields_de = v.as_deref().and_then(Rule::parse),
                            _ => {}
                        }
                    }
                }
            }
        }
    }
    out
}

fn derives_serde(attrs: &[Attribute]) -> bool {
    attrs.iter().filter(|a| a.path().is_ident("derive")).any(|a| {
        a.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)
            .map(|ps| ps.iter().any(|p| p.segments.last().is_some_and(|s| s.ident == "Serialize" || s.ident == "Deserialize")))
            .unwrap_or(false)
    })
}

impl<'s> V<'s> {
    pub fn new(apply: bool, src: &'s str, file: &str, sh: &'s mut Shared) -> Self {
        let file_is_modrs = matches!(std::path::Path::new(file).file_stem().and_then(|s| s.to_str()), Some("mod" | "lib" | "main"));
        V { apply, src, file: file.to_string(), file_is_modrs, sh, edits: Vec::new(), handled: HashSet::new(), in_foreign: false, fmt_ctx: false, locals: Vec::new() }
    }

    pub fn fallback_file(&mut self, ts: TokenStream) {
        self.fb(ts);
    }

    fn lookup(&self, g: u8, name: &str) -> Option<String> {
        let m = *self.sh.d.get(name)?;
        (m & g != 0).then(|| self.sh.new_name(g, name))
    }

    fn put(&mut self, s: usize, e: usize, old: &str, new: String, g: u8) {
        if self.src.get(s..e) != Some(old) {
            self.sh.notes.insert(format!("{}: span mismatch for `{old}` at {s}..{e}", self.file));
            return;
        }
        *self.sh.stats.entry((g, old.to_string())).or_default() += 1;
        self.edits.push(Edit { start: s, end: e, text: new });
    }

    /// A definition of group `g`.
    fn def(&mut self, id: &Ident, g: u8) {
        let name = nm(id);
        let (s, e) = rg(id);
        if !self.handled.insert(s) {
            return;
        }
        if g == TY {
            self.sh.type_names.insert(name.clone());
        }
        if self.in_foreign {
            return;
        }
        if !self.apply {
            let is_var_pascal = g == VAR && !name.starts_with(|c: char| c.is_lowercase() || c == '_');
            if !conforming(g, &name) && !is_var_pascal {
                *self.sh.d.entry(name).or_default() |= g;
            }
            return;
        }
        if let Some(new) = self.lookup(g, &name) {
            self.put(s, e, &name, new, g);
        }
    }

    fn mark(&mut self, id: &Ident) {
        self.handled.insert(rg(id).0);
    }

    /// A use of an identifier whose possible groups are `prefs` (most likely first).  `guard` keeps names that also are type
    /// names out of value positions (a tuple struct constructor and a function with the same spelling cannot be told apart).
    fn use_(&mut self, id: &Ident, prefs: &[u8], guard: bool) {
        let name = nm(id);
        let (s, e) = rg(id);
        if !self.handled.insert(s) || !self.apply {
            return;
        }
        let Some(&mask) = self.sh.d.get(&name) else { return };
        let Some(&g) = prefs.iter().find(|&&g| mask & g != 0) else { return };
        let new = self.sh.new_name(g, &name);
        if let Some(&g2) = prefs.iter().find(|&&g2| g2 != g && mask & g2 != 0 && self.sh.new_name(g2, &name) != new) {
            self.sh.amb.insert(format!("{name}: {} vs {} in {}", gname(g), gname(g2), self.file));
        }
        if guard && g != TY && self.sh.ctor_names.contains(&name) {
            self.sh.amb.insert(format!("{name}: value `{}` spelled like a type (left unchanged) in {}", gname(g), self.file));
            return;
        }
        self.put(s, e, &name, new, g);
    }

    fn path_walk(&mut self, p: &Path, qself_tail: bool, first: &[u8], mid: &[u8], last: &[u8], guard: bool) {
        let n = p.segments.len();
        for (i, seg) in p.segments.iter().enumerate() {
            let prefs: &[u8] = if n == 1 && !qself_tail {
                last
            } else if i + 1 == n {
                last
            } else if i == 0 && !first.is_empty() {
                first
            } else {
                mid
            };
            self.use_(&seg.ident, prefs, guard && i + 1 == n);
            self.visit_path_arguments(&seg.arguments);
        }
    }

    fn type_path(&mut self, p: &Path) {
        self.path_walk(p, false, &[MOD, TY], &[MOD, TY], &[TY], false);
    }

    fn is_local(&self, name: &str) -> bool {
        self.locals.last().is_some_and(|s| s.contains(name))
    }

    fn value_path(&mut self, p: &Path, qself_tail: bool, called: bool) {
        let single = p.segments.len() == 1 && !qself_tail;
        let last: &[u8] = if single && p.segments.first().is_some_and(|s| self.is_local(&nm(&s.ident))) {
            &[VAR]
        } else if called {
            &[FN, TY, CONST]
        } else {
            &[CONST, FN, TY]
        };
        self.path_walk(p, qself_tail, &[MOD, TY], &[MOD, TY], last, true);
    }

    /// Names bound in a function: patterns (syn), `let`/`mut`/`ref` tokens (also inside macros), and the variables rustc flagged in it.
    fn enter_fn(&mut self, node: &(impl ToTokens + syn::spanned::Spanned), sig: &Signature, block: Option<&Block>) {
        struct P(HashSet<String>);
        impl<'a> Visit<'a> for P {
            fn visit_pat_ident(&mut self, p: &'a PatIdent) {
                self.0.insert(nm(&p.ident));
                visit::visit_pat_ident(self, p);
            }
            fn visit_item_fn(&mut self, _: &'a ItemFn) {}
        }
        let mut pc = P(HashSet::new());
        for a in &sig.inputs {
            pc.visit_fn_arg(a);
        }
        if let Some(b) = block {
            pc.visit_block(b);
        }
        let mut set = pc.0;
        fn flat(ts: TokenStream, out: &mut Vec<TokenTree>) {
            for t in ts {
                match t {
                    TokenTree::Group(g) => flat(g.stream(), out),
                    t => out.push(t),
                }
            }
        }
        let mut toks: Vec<TokenTree> = Vec::new();
        flat(node.to_token_stream(), &mut toks);
        for (i, t) in toks.iter().enumerate() {
            if let (TokenTree::Ident(id), Some(TokenTree::Ident(p))) = (t, i.checked_sub(1).and_then(|j| toks.get(j))) {
                if matches!(p.to_string().as_str(), "let" | "mut" | "ref") {
                    set.insert(nm(id));
                }
            }
        }
        let r = node.span().byte_range();
        if let Some(vs) = self.sh.var_pos.get(&self.file) {
            for (pos, name) in vs {
                if r.contains(pos) {
                    set.insert(name.clone());
                }
            }
        }
        self.locals.push(set);
    }

    // ---- format strings -------------------------------------------------------------------------------------------------

    fn inline_args(&mut self, base: usize, text: &str, prefs: &[u8]) {
        if !self.apply {
            return;
        }
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'\\' => i += 2,
                b'{' if b.get(i + 1) == Some(&b'{') => i += 2,
                b'{' => {
                    let mut j = i + 1;
                    let st = j;
                    if j < b.len() && is_ident_start(b[j]) {
                        while j < b.len() && is_ident_cont(b[j]) {
                            j += 1;
                        }
                        self.inline_one(base + st, base + j, &text[st..j], prefs);
                    }
                    // width / precision arguments (`{:w$}`, `{:.p$}`) up to the closing brace
                    let mut k = j;
                    while k < b.len() && b[k] != b'}' {
                        if is_ident_start(b[k]) && (k == 0 || !is_ident_cont(b[k - 1])) {
                            let st2 = k;
                            while k < b.len() && is_ident_cont(b[k]) {
                                k += 1;
                            }
                            if b.get(k) == Some(&b'$') {
                                self.inline_one(base + st2, base + k, &text[st2..k], prefs);
                            }
                        } else {
                            k += 1;
                        }
                    }
                    i = k.max(i + 1);
                }
                _ => i += 1,
            }
        }
    }

    fn inline_one(&mut self, s: usize, e: usize, name: &str, prefs: &[u8]) {
        let Some(&mask) = self.sh.d.get(name) else { return };
        let Some(&g) = prefs.iter().find(|&&g| mask & g != 0) else { return };
        let new = self.sh.new_name(g, name);
        self.sh.fmt_inline += 1;
        self.put(s, e, name, new, g);
    }

    fn fmt_lit(&mut self, l: &LitStr, prefs: &[u8]) {
        let r = l.span().byte_range();
        if let Some(text) = self.src.get(r.start..r.end) {
            let text = text.to_string();
            self.inline_args(r.start, &text, prefs);
        }
    }

    // ---- token level fallback (macro bodies, macro arguments) -------------------------------------------------------------

    fn fb(&mut self, ts: TokenStream) {
        let toks: Vec<TokenTree> = ts.into_iter().collect();
        let punct = |i: isize, c: char| -> bool { i >= 0 && matches!(toks.get(i as usize), Some(TokenTree::Punct(p)) if p.as_char() == c) };
        let ident_at = |i: isize| -> Option<String> {
            if i < 0 {
                return None;
            }
            match toks.get(i as usize) {
                Some(TokenTree::Ident(id)) => Some(id.to_string()),
                _ => None,
            }
        };
        for idx in 0..toks.len() {
            let i = idx as isize;
            match &toks[idx] {
                TokenTree::Group(g) => {
                    let st = g.stream();
                    self.fb(st);
                }
                TokenTree::Literal(l) => {
                    if self.fmt_ctx && self.apply {
                        let r = l.span().byte_range();
                        if let Some(text) = self.src.get(r.start..r.end) {
                            if text.starts_with('"') || text.starts_with("r\"") || text.starts_with("r#") {
                                let text = text.to_string();
                                self.inline_args(r.start, &text, &[VAR, CONST]);
                            }
                        }
                    }
                }
                TokenTree::Ident(id) => {
                    if punct(i - 1, '$') {
                        self.mark(id);
                        continue;
                    }
                    let prev = ident_at(i - 1);
                    let prev2 = ident_at(i - 2);
                    let next = ident_at(i + 1);
                    let prev_dot = punct(i - 1, '.') && !punct(i - 2, '.');
                    let prev_sep = punct(i - 1, ':') && punct(i - 2, ':');
                    let next_sep = punct(i + 1, ':') && punct(i + 2, ':');
                    let next_colon = punct(i + 1, ':') && !next_sep;
                    let next_paren = matches!(toks.get(idx + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis);
                    let prev_lt = punct(i - 1, '\'');
                    let name = nm(id);
                    let pascal = name.starts_with(|c: char| c.is_uppercase());
                    let prefs: Vec<u8> = match prev.as_deref() {
                        Some("fn") => vec![FN],
                        Some("mut") if prev2.as_deref() == Some("static") => vec![CONST],
                        Some("let" | "mut" | "ref") => vec![VAR],
                        Some("struct" | "enum" | "trait" | "type" | "union") => vec![TY],
                        Some("mod") => vec![MOD],
                        Some("const" | "static") => vec![CONST],
                        Some("macro_rules") => vec![MAC],
                        Some("for") if next.as_deref() == Some("in") => vec![VAR],
                        _ if prev_lt => vec![LT],
                        _ if prev_dot => vec![FIELD, FN],
                        _ if prev_sep => {
                            if next_sep {
                                vec![MOD, TY]
                            } else if next_paren {
                                vec![FN, TY]
                            } else {
                                vec![CONST, FN, TY]
                            }
                        }
                        _ if next_sep => vec![MOD, TY],
                        _ if next_colon => vec![FIELD, VAR, CONST],
                        _ if next_paren => vec![FN, VAR, TY],
                        _ if pascal => vec![TY, CONST, VAR, FN, FIELD],
                        _ => vec![VAR, FN, CONST, FIELD, MOD, TY],
                    };
                    let defs = matches!(prev.as_deref(), Some("fn" | "let" | "mut" | "ref" | "struct" | "enum" | "trait" | "type" | "union" | "mod" | "const" | "static" | "macro_rules"));
                    if !self.apply {
                        if defs && prefs.len() == 1 {
                            self.def(id, prefs[0]);
                        } else if prefs[0] == TY && matches!(prev.as_deref(), Some("struct" | "enum" | "trait" | "type" | "union")) {
                            self.def(id, TY);
                        }
                        continue;
                    }
                    self.use_(id, &prefs, !defs && !prev_dot);
                }
                TokenTree::Punct(_) => {}
            }
        }
    }

    // ---- use trees --------------------------------------------------------------------------------------------------------

    fn use_tree(&mut self, t: &UseTree, ext: Option<bool>) {
        match t {
            UseTree::Path(p) => {
                let ext = ext.or_else(|| {
                    let n = nm(&p.ident);
                    Some(!matches!(n.as_str(), "crate" | "super" | "self") && !n.starts_with("s3lite"))
                });
                self.use_(&p.ident, &[MOD, TY], false);
                self.use_tree(&p.tree, ext);
            }
            UseTree::Name(n) => self.use_leaf(&n.ident, ext),
            UseTree::Rename(r) => {
                self.use_leaf(&r.ident, ext);
                self.use_(&r.rename, &[FN, CONST, TY, MOD], false);
            }
            UseTree::Glob(_) => {}
            UseTree::Group(g) => {
                for it in &g.items {
                    self.use_tree(it, ext);
                }
            }
        }
    }

    fn use_leaf(&mut self, id: &Ident, ext: Option<bool>) {
        let name = nm(id);
        if !self.apply {
            if ext == Some(true) && name.starts_with(|c: char| c.is_uppercase()) && name.chars().any(char::is_lowercase) {
                self.sh.type_names.insert(name);
            }
            self.mark(id);
            return;
        }
        self.use_(id, &[TY, FN, CONST, MOD, MAC], ext == Some(true));
    }

    // ---- serde wire pins --------------------------------------------------------------------------------------------------

    fn indent_insert(&self, at: usize, attr: &str) -> String {
        let ls = self.src[..at].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let before = &self.src[ls..at];
        if before.chars().all(|c| c == ' ' || c == '\t') { format!("{attr}\n{before}") } else { format!("{attr} ") }
    }

    fn pin_text(old_ser: &str, old_de: &str) -> String {
        if old_ser == old_de {
            format!("#[serde(rename = \"{old_ser}\")]")
        } else {
            format!("#[serde(rename(serialize = \"{old_ser}\", deserialize = \"{old_de}\"))]")
        }
    }

    fn pin_named_fields(&mut self, fields: &Fields, owner: &str, rule_ser: Option<Rule>, rule_de: Option<Rule>) {
        let Fields::Named(fnamed) = fields else { return };
        for f in &fnamed.named {
            let Some(id) = &f.ident else { continue };
            let name = nm(id);
            let Some(new) = self.lookup(FIELD, &name) else { continue };
            let fa = parse_serde(&f.attrs);
            if fa.skip || fa.flatten || fa.rename_ser.is_some() || fa.rename_de.is_some() {
                continue;
            }
            let eff = |r: Option<Rule>, n: &str| r.map(|r| r.field(n)).unwrap_or_else(|| n.to_string());
            let (os, od, ns, nd) = (eff(rule_ser, &name), eff(rule_de, &name), eff(rule_ser, &new), eff(rule_de, &new));
            if os == ns && od == nd {
                continue;
            }
            let at = first_byte(f);
            let text = self.indent_insert(at, &Self::pin_text(&os, &od));
            self.edits.push(Edit { start: at, end: at, text });
            self.sh.pins.push(format!("field\t{}\t{owner}\t{name}\t{new}\t{os}\t{od}", self.file));
        }
    }

    fn pin_container(&mut self, attrs: &[Attribute], ident: &Ident, node: &impl ToTokens) -> SerdeAttr {
        let ca = parse_serde(attrs);
        if !derives_serde(attrs) {
            return SerdeAttr { skip: true, ..ca };
        }
        let name = nm(ident);
        if self.lookup(TY, &name).is_some() && ca.rename_ser.is_none() && ca.rename_de.is_none() && !ca.transparent && !ca.delegate {
            let at = first_byte(node);
            let text = self.indent_insert(at, &Self::pin_text(&name, &name));
            self.edits.push(Edit { start: at, end: at, text });
            self.sh.pins.push(format!("type\t{}\t{name}\t-\t{}\t{name}\t{name}", self.file, self.sh.new_name(TY, &name)));
        }
        ca
    }

    // ---- attributes with identifiers inside strings -----------------------------------------------------------------------

    fn path_in_str(&mut self, l: &LitStr) {
        if !self.apply {
            return;
        }
        let r = l.span().byte_range();
        let Some(text) = self.src.get(r.start..r.end) else { return };
        let text = text.to_string();
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if is_ident_start(b[i]) && (i == 0 || !is_ident_cont(b[i - 1])) {
                let st = i;
                while i < b.len() && is_ident_cont(b[i]) {
                    i += 1;
                }
                let name = &text[st..i];
                let followed_by_sep = text[i..].starts_with("::");
                let prefs: &[u8] = if followed_by_sep { &[MOD, TY] } else { &[FN, CONST, TY, MOD] };
                if let Some(&mask) = self.sh.d.get(name) {
                    if let Some(&g) = prefs.iter().find(|&&g| mask & g != 0) {
                        let new = self.sh.new_name(g, name);
                        self.put(r.start + st, r.start + i, name, new, g);
                    }
                }
            } else {
                i += 1;
            }
        }
    }

    fn attr(&mut self, a: &Attribute) {
        let p = a.path();
        if p.is_ident("serde") {
            if let Ok(items) = a.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated) {
                for m in items {
                    if let Meta::NameValue(nv) = &m {
                        let key = nv.path.get_ident().map(|i| i.to_string()).unwrap_or_default();
                        if matches!(key.as_str(), "with" | "serialize_with" | "deserialize_with" | "skip_serializing_if" | "default" | "getter" | "into" | "from" | "try_from" | "remote") {
                            if let Expr::Lit(ExprLit { lit: Lit::Str(l), .. }) = &nv.value {
                                self.path_in_str(l);
                            }
                        }
                    }
                }
            }
        } else if p.is_ident("error") || p.is_ident("display") {
            if let Meta::List(l) = &a.meta {
                let was = std::mem::replace(&mut self.fmt_ctx, true);
                let ts = l.tokens.clone();
                let mut ok = false;
                if self.apply {
                    // `#[error("... {Field} ...")]`: inline arguments name fields
                    for t in ts.clone() {
                        if let TokenTree::Literal(lit) = t {
                            let r = lit.span().byte_range();
                            if let Some(text) = self.src.get(r.start..r.end) {
                                let text = text.to_string();
                                self.inline_args(r.start, &text, &[FIELD, VAR]);
                                ok = true;
                            }
                        }
                    }
                }
                let _ = ok;
                self.fmt_ctx = false;
                self.fb(ts);
                self.fmt_ctx = was;
            }
        }
    }
}

impl<'ast, 's> Visit<'ast> for V<'s> {
    fn visit_ident(&mut self, id: &'ast Ident) {
        // catch-all for identifiers no role handler claimed: renamed only when the name is unambiguous
        let (s, _) = rg(id);
        if self.handled.contains(&s) || !self.apply {
            return;
        }
        let name = nm(id);
        let Some(&mask) = self.sh.d.get(&name) else { return };
        let news: BTreeSet<String> = ALL.iter().filter(|&&g| mask & g != 0).map(|&g| self.sh.new_name(g, &name)).collect();
        if news.len() == 1 && !(self.sh.ctor_names.contains(&name) && mask & TY == 0) {
            let g = *ALL.iter().find(|&&g| mask & g != 0).unwrap();
            *self.sh.catchall.entry(name.clone()).or_default() += 1;
            self.handled.insert(s);
            let (s, e) = rg(id);
            let new = self.sh.new_name(g, &name);
            self.put(s, e, &name, new, g);
        } else {
            self.sh.amb.insert(format!("{name}: unclassified position in {}", self.file));
        }
    }

    fn visit_attribute(&mut self, a: &'ast Attribute) {
        self.attr(a);
    }

    fn visit_item_fn(&mut self, i: &'ast ItemFn) {
        if has_attr(&i.attrs, "no_mangle") || has_attr(&i.attrs, "export_name") {
            self.mark(&i.sig.ident);
            if self.apply && self.lookup(FN, &nm(&i.sig.ident)).is_some() {
                self.sh.notes.insert(format!("{}: exported symbol fn {} shares a spelling with a renamed name (left unchanged)", self.file, i.sig.ident));
            }
        } else {
            self.def(&i.sig.ident, FN);
        }
        self.enter_fn(i, &i.sig, Some(&i.block));
        visit::visit_item_fn(self, i);
        self.locals.pop();
    }
    fn visit_impl_item_fn(&mut self, i: &'ast ImplItemFn) {
        self.def(&i.sig.ident, FN);
        self.enter_fn(i, &i.sig, Some(&i.block));
        visit::visit_impl_item_fn(self, i);
        self.locals.pop();
    }
    fn visit_trait_item_fn(&mut self, i: &'ast TraitItemFn) {
        self.def(&i.sig.ident, FN);
        self.enter_fn(i, &i.sig, i.default.as_ref());
        visit::visit_trait_item_fn(self, i);
        self.locals.pop();
    }
    fn visit_item_foreign_mod(&mut self, i: &'ast ItemForeignMod) {
        let was = std::mem::replace(&mut self.in_foreign, true);
        visit::visit_item_foreign_mod(self, i);
        self.in_foreign = was;
    }
    fn visit_foreign_item_fn(&mut self, i: &'ast ForeignItemFn) {
        self.mark(&i.sig.ident);
        visit::visit_foreign_item_fn(self, i);
    }
    fn visit_foreign_item_static(&mut self, i: &'ast ForeignItemStatic) {
        self.mark(&i.ident);
        visit::visit_foreign_item_static(self, i);
    }
    fn visit_item_const(&mut self, i: &'ast ItemConst) {
        self.def(&i.ident, CONST);
        visit::visit_item_const(self, i);
    }
    fn visit_item_static(&mut self, i: &'ast ItemStatic) {
        self.def(&i.ident, CONST);
        visit::visit_item_static(self, i);
    }
    fn visit_impl_item_const(&mut self, i: &'ast ImplItemConst) {
        self.def(&i.ident, CONST);
        visit::visit_impl_item_const(self, i);
    }
    fn visit_trait_item_const(&mut self, i: &'ast TraitItemConst) {
        self.def(&i.ident, CONST);
        visit::visit_trait_item_const(self, i);
    }
    fn visit_item_type(&mut self, i: &'ast ItemType) {
        self.def(&i.ident, TY);
        visit::visit_item_type(self, i);
    }
    fn visit_impl_item_type(&mut self, i: &'ast ImplItemType) {
        self.def(&i.ident, TY);
        visit::visit_impl_item_type(self, i);
    }
    fn visit_trait_item_type(&mut self, i: &'ast TraitItemType) {
        self.def(&i.ident, TY);
        visit::visit_trait_item_type(self, i);
    }
    fn visit_item_trait(&mut self, i: &'ast ItemTrait) {
        self.def(&i.ident, TY);
        visit::visit_item_trait(self, i);
    }
    fn visit_item_union(&mut self, i: &'ast ItemUnion) {
        self.def(&i.ident, TY);
        visit::visit_item_union(self, i);
    }
    fn visit_item_struct(&mut self, i: &'ast ItemStruct) {
        if !self.apply && !matches!(i.fields, Fields::Named(_)) {
            self.sh.ctor_names.insert(nm(&i.ident));
        }
        if self.apply {
            let ca = self.pin_container(&i.attrs, &i.ident, i);
            if !ca.skip || ca.rename_ser.is_some() {
                self.pin_named_fields(&i.fields, &i.ident.to_string(), ca.all_ser, ca.all_de);
            }
        }
        self.def(&i.ident, TY);
        visit::visit_item_struct(self, i);
    }
    fn visit_item_enum(&mut self, i: &'ast ItemEnum) {
        if self.apply {
            let ca = self.pin_container(&i.attrs, &i.ident, i);
            if derives_serde(&i.attrs) {
                for v in &i.variants {
                    let va = parse_serde(&v.attrs);
                    let vname = nm(&v.ident);
                    if let Some(newv) = self.lookup(TY, &vname) {
                        if !va.skip && va.rename_ser.is_none() && va.rename_de.is_none() {
                            let eff = |r: Option<Rule>, n: &str| r.map(|r| r.variant(n)).unwrap_or_else(|| n.to_string());
                            let (os, od, ns, nd) = (eff(ca.all_ser, &vname), eff(ca.all_de, &vname), eff(ca.all_ser, &newv), eff(ca.all_de, &newv));
                            if os != ns || od != nd {
                                let at = first_byte(v);
                                let text = self.indent_insert(at, &Self::pin_text(&os, &od));
                                self.edits.push(Edit { start: at, end: at, text });
                                self.sh.pins.push(format!("variant\t{}\t{}\t{vname}\t{newv}\t{os}\t{od}", self.file, i.ident));
                            }
                        }
                    }
                    let (rs, rd) = (va.all_ser.or(ca.all_fields_ser), va.all_de.or(ca.all_fields_de));
                    self.pin_named_fields(&v.fields, &format!("{}::{}", i.ident, v.ident), rs, rd);
                }
            }
        }
        self.def(&i.ident, TY);
        visit::visit_item_enum(self, i);
    }
    fn visit_variant(&mut self, v: &'ast Variant) {
        if !self.apply {
            self.sh.ctor_names.insert(nm(&v.ident));
        }
        self.def(&v.ident, TY);
        visit::visit_variant(self, v);
    }
    fn visit_field(&mut self, f: &'ast Field) {
        if let Some(id) = &f.ident {
            self.def(id, FIELD);
        }
        visit::visit_field(self, f);
    }
    fn visit_type_param(&mut self, p: &'ast TypeParam) {
        self.def(&p.ident, TY);
        visit::visit_type_param(self, p);
    }
    fn visit_const_param(&mut self, p: &'ast ConstParam) {
        self.def(&p.ident, CONST);
        visit::visit_const_param(self, p);
    }
    fn visit_lifetime(&mut self, l: &'ast Lifetime) {
        let name = nm(&l.ident);
        if !self.apply {
            if self.handled.insert(rg(&l.ident).0) && !names::is_snake(&name) {
                *self.sh.d.entry(name).or_default() |= LT;
            }
        } else {
            self.use_(&l.ident, &[LT], false);
        }
    }
    fn visit_item_mod(&mut self, i: &'ast ItemMod) {
        let old = nm(&i.ident);
        if self.apply && i.content.is_none() && !has_attr(&i.attrs, "path") {
            if let Some(new) = self.lookup(MOD, &old) {
                self.sh.notes.insert(format!("{}: file module `{old}` -> `{new}` needs #[path] (added)", self.file));
                let at = first_byte(i);
                let dir = std::path::Path::new(&self.file).parent().map(|p| p.to_path_buf()).unwrap_or_default();
                let stem = std::path::Path::new(&self.file).file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
                let base = if self.file_is_modrs { String::new() } else { format!("{stem}/") };
                let flat = dir.join(if self.file_is_modrs { String::new() } else { stem.clone() }).join(format!("{old}.rs"));
                let tail = if flat.exists() || !dir.join(&old).join("mod.rs").exists() { format!("{old}.rs") } else { format!("{old}/mod.rs") };
                let text = self.indent_insert(at, &format!("#[path = \"{base}{tail}\"]"));
                self.edits.push(Edit { start: at, end: at, text });
            }
        }
        self.def(&i.ident, MOD);
        visit::visit_item_mod(self, i);
    }
    fn visit_item_macro(&mut self, i: &'ast ItemMacro) {
        if let Some(id) = &i.ident {
            self.def(id, MAC);
            if !self.apply && i.mac.tokens.to_string().contains("stringify") {
                self.sh.macro_stringify.insert(format!("{}: macro_rules! {} uses stringify!", self.file, id));
            }
        }
        for a in &i.attrs {
            self.visit_attribute(a);
        }
        self.visit_macro(&i.mac);
    }
    fn visit_item_use(&mut self, i: &'ast ItemUse) {
        self.use_tree(&i.tree, None);
    }
    fn visit_pat_ident(&mut self, p: &'ast PatIdent) {
        let name = nm(&p.ident);
        if !self.apply {
            if name.starts_with(|c: char| c.is_lowercase() || c == '_') {
                self.def(&p.ident, VAR);
            } else {
                self.mark(&p.ident);
            }
        } else {
            self.use_(&p.ident, &[VAR, CONST, TY], true);
        }
        visit::visit_pat_ident(self, p);
    }
    fn visit_field_pat(&mut self, f: &'ast FieldPat) {
        if let Member::Named(id) = &f.member {
            if f.colon_token.is_none() {
                // shorthand `Foo { name }`: field name and binding in one token
                self.shorthand(id);
                if let Pat::Ident(pi) = &*f.pat {
                    self.mark(&pi.ident);
                }
                return;
            }
            self.use_(id, &[FIELD], false);
        }
        visit::visit_field_pat(self, f);
    }
    fn visit_field_value(&mut self, f: &'ast FieldValue) {
        if let Member::Named(id) = &f.member {
            if f.colon_token.is_none() {
                self.shorthand(id);
                if let Expr::Path(ep) = &f.expr {
                    if let Some(s) = ep.path.segments.first() {
                        self.mark(&s.ident);
                    }
                }
                return;
            }
            self.use_(id, &[FIELD], false);
        }
        visit::visit_field_value(self, f);
    }
    fn visit_pat_struct(&mut self, p: &'ast PatStruct) {
        self.path_walk(&p.path, false, &[MOD, TY], &[MOD, TY], &[TY], false);
        for f in &p.fields {
            self.visit_field_pat(f);
        }
    }
    fn visit_pat_tuple_struct(&mut self, p: &'ast PatTupleStruct) {
        self.path_walk(&p.path, false, &[MOD, TY], &[MOD, TY], &[TY], false);
        for e in &p.elems {
            self.visit_pat(e);
        }
    }
    fn visit_pat(&mut self, p: &'ast Pat) {
        if let Pat::Path(pp) = p {
            if let Some(q) = &pp.qself {
                self.visit_type(&q.ty);
            }
            self.path_walk(&pp.path, pp.qself.is_some(), &[MOD, TY], &[MOD, TY], &[CONST, TY], false);
            return;
        }
        visit::visit_pat(self, p);
    }
    fn visit_expr_path(&mut self, p: &'ast ExprPath) {
        if let Some(q) = &p.qself {
            self.visit_type(&q.ty);
        }
        self.value_path(&p.path, p.qself.is_some(), false);
    }
    fn visit_expr_call(&mut self, e: &'ast ExprCall) {
        if let Expr::Path(p) = &*e.func {
            if let Some(q) = &p.qself {
                self.visit_type(&q.ty);
            }
            self.value_path(&p.path, p.qself.is_some(), true);
        } else {
            self.visit_expr(&e.func);
        }
        for a in &e.args {
            self.visit_expr(a);
        }
    }
    fn visit_expr_struct(&mut self, e: &'ast ExprStruct) {
        if let Some(q) = &e.qself {
            self.visit_type(&q.ty);
        }
        self.path_walk(&e.path, false, &[MOD, TY], &[MOD, TY], &[TY], false);
        for f in &e.fields {
            self.visit_field_value(f);
        }
        if let Some(r) = &e.rest {
            self.visit_expr(r);
        }
    }
    fn visit_expr_method_call(&mut self, e: &'ast ExprMethodCall) {
        self.visit_expr(&e.receiver);
        self.use_(&e.method, &[FN, FIELD], false);
        if let Some(t) = &e.turbofish {
            self.visit_angle_bracketed_generic_arguments(t);
        }
        for a in &e.args {
            self.visit_expr(a);
        }
    }
    fn visit_expr_field(&mut self, e: &'ast ExprField) {
        self.visit_expr(&e.base);
        if let Member::Named(id) = &e.member {
            self.use_(id, &[FIELD, FN], false);
        }
    }
    fn visit_path(&mut self, p: &'ast Path) {
        self.type_path(p);
    }
    fn visit_macro(&mut self, m: &'ast Macro) {
        let n = m.path.segments.len();
        for (i, seg) in m.path.segments.iter().enumerate() {
            self.use_(&seg.ident, if i + 1 == n { &[MAC] } else { &[MOD] }, false);
        }
        let name = m.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default();
        if NO_TOUCH_MACROS.contains(&name.as_str()) {
            return;
        }
        if name == "macro_rules" {
            let was = std::mem::replace(&mut self.fmt_ctx, true);
            self.fb(m.tokens.clone());
            self.fmt_ctx = was;
            return;
        }
        let parsed = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(m.tokens.clone());
        if let Ok(args) = parsed {
            let fi = fmt_index(&name);
            for (i, e) in args.iter().enumerate() {
                if let Expr::Lit(ExprLit { lit: Lit::Str(l), .. }) = e {
                    if fi.is_some_and(|f| i >= f) || (fi.is_none() && l.value().contains('{')) {
                        self.fmt_lit(l, &[VAR, CONST]);
                    }
                } else {
                    self.visit_expr(e);
                }
            }
        } else {
            let was = std::mem::replace(&mut self.fmt_ctx, fmt_index(&name).is_some() || !name.starts_with("stringify"));
            self.fb(m.tokens.clone());
            self.fmt_ctx = was;
        }
    }
}

impl<'s> V<'s> {
    fn shorthand(&mut self, id: &Ident) {
        let name = nm(id);
        let (s, e) = rg(id);
        if !self.handled.insert(s) || !self.apply {
            return;
        }
        let field = self.lookup(FIELD, &name);
        let local = self.lookup(VAR, &name).or_else(|| self.lookup(CONST, &name));
        match (field, local) {
            (Some(f), Some(l)) if f == l => self.put(s, e, &name, f, FIELD),
            (Some(f), Some(l)) => self.put(s, e, &name, format!("{f}: {l}"), FIELD),
            (Some(f), None) => self.put(s, e, &name, format!("{f}: {name}"), FIELD),
            (None, Some(l)) => self.put(s, e, &name, format!("{name}: {l}"), VAR),
            (None, None) => {}
        }
    }
}

/// Spacing is only needed to tell `::` from `:` and is carried by the punctuation tokens themselves.
#[allow(dead_code)]
fn _spacing(_: Spacing) {}
