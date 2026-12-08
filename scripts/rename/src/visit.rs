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
pub const VARIANT: u16 = 256;
/// slot marker of a macro fragment of kind `ty`: the argument is a type that the visitor walks
pub const TY_PIECE: u8 = 255;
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
    /// file -> start offsets of the variables / constants-in-patterns rustc flagged
    pub var_at: HashMap<String, HashSet<usize>>,
    pub const_pat_at: HashMap<String, HashSet<usize>>,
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
    /// names a position could not be tied to a workspace definition of (reported, left unchanged)
    pub unresolved: BTreeSet<String>,
    /// every definition with its scope: (group, scope key, name); input of the collision resolver
    pub scoped: Vec<(u8, String, String)>,
    /// (function scope key, old local name) -> new name, from the collision resolver
    pub local_ov: HashMap<(String, String), String>,
    /// (group, old) pairs set in the overrides file: never touched by the resolver
    pub user_overrides: HashSet<(u8, String)>,
    /// file -> paths of its glob imports (`use a::b::*` -> [a, b]), workspace paths only
    pub enum_names: HashSet<String>,
    /// crate -> workspace crates any of its files import from
    pub crate_imports: HashMap<String, HashSet<String>>,
    /// (crate, module path) -> the (crate, module path) pairs the module glob imports from other crates (`pub use s3lite_x::a::*;`)
    pub mod_globs: HashMap<(String, String), Vec<(String, String)>>,
    /// abbreviation phase: record parameter types, the identifiers of every function and the private/wire status of fields
    pub abbrev_on: bool,
    pub params: HashMap<(String, String), String>,
    pub fn_idents: HashMap<String, HashSet<String>>,
    /// field name -> (every definition is private, some definition is in a serde type or an enum variant)
    pub field_info: HashMap<String, (bool, bool)>,
    /// crates that `use` items of other workspace crates (their paths may lead into those crates)
    pub reexporting: HashSet<String>,
    /// (crate, module name) -> module paths of that name
    pub mods_named: HashMap<(String, String), Vec<String>>,
    /// (parent type / module name, name) -> groups, over all crates (a type imported from another crate)
    pub loc_any: HashMap<(String, String), u16>,
    /// macro_rules name -> arms: matcher pattern + the group of the item each `$x:ident` fragment names in the transcriber
    pub macro_arms: HashMap<String, Vec<MArm>>,
    /// macro_rules name -> groups of the items its `$x:ident` fragments (anywhere in the matcher) name
    pub macro_loose: HashMap<String, Vec<u8>>,
    /// `type A = B;` aliases (A -> B), to find the impls of one type under all its names
    pub aliases: HashMap<String, String>,
    /// self type -> traits implemented for it (resolver: an inherent method must not shadow a trait method of the same type)
    pub impl_traits: HashMap<String, BTreeSet<String>>,
    /// (crate, module path `a::b`, name) -> groups of the module level definitions of that module (own and glob re-exported)
    pub loc2: HashMap<(String, String, String), u16>,
    /// the same for the names a module only gets through glob imports (`use super::*`); the module's own definitions win
    pub loc3: HashMap<(String, String, String), u16>,
    /// (crate, module path) of every module (file or inline)
    pub mod_paths: HashSet<(String, String)>,
    /// (crate, bound name) -> workspace crate the name was imported from by `use s3lite_x::..::name` (a module of another crate seen through this one)
    pub mod_reexp: HashMap<(String, String), (String, String)>,
    /// file -> name -> groups of the module level definitions visible there (own definitions and glob imports, transitively)
    pub visible: HashMap<String, HashMap<String, u16>>,
    /// (module, bound name) -> (crate, original name) of the `use` imports of that module (re-exports are reachable as `module::name`)
    pub reexp: HashMap<(String, String, String), Vec<(String, String, String)>>,
    /// module -> crates it glob imports
    pub glob_reexp: HashMap<(String, String), Vec<String>>,
    /// macro_rules name -> arms -> slots (group of the item a `$x:ident` fragment names, repeated)
    /// (crate, alias) -> workspace crate of `use s3lite_x as alias`
    pub crate_alias: HashMap<(String, String), String>,
    pub globs_of: HashMap<String, Vec<Vec<String>>>,
    /// external crate names (Cargo dependencies other than the workspace crates, std, core, alloc): paths rooted in them are never renamed
    pub ext_crates: HashSet<String>,
    /// crate -> names of its modules (inline and file modules)
    pub mods_by_crate: HashMap<String, HashSet<String>>,
    /// (crate, name) -> groups (and VARIANT) of every module level definition, conforming or not
    pub items: HashMap<(String, String), u16>,
    /// (crate, name) -> groups of associated definitions (methods, associated consts and types, enum variants)
    pub assoc: HashMap<(String, String), u16>,
    /// (parent module / type / trait / enum, name) -> groups of the definitions directly inside it
    pub loc: HashMap<(String, String, String), u16>,
    /// name -> groups of module level / associated definitions in any crate (cross crate re-exports)
    pub items_any: HashMap<String, u16>,
    pub assoc_any: HashMap<String, u16>,
    /// crate -> non conforming type names defined in it
    pub tys_by_crate: HashMap<String, HashSet<String>>,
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

/// Names of the std prelude: a bare use is the prelude item, whatever a workspace function or method of the same spelling is.
const PRELUDE: &[&str] = &[
    "Some", "None", "Ok", "Err", "Option", "Result", "Vec", "String", "Box", "Default", "Drop", "Clone", "Copy", "Send", "Sync", "Sized", "Unpin", "Fn", "FnMut",
    "FnOnce", "From", "Into", "TryFrom", "TryInto", "AsRef", "AsMut", "Iterator", "IntoIterator", "DoubleEndedIterator", "ExactSizeIterator", "Extend", "ToString",
    "ToOwned", "PartialEq", "Eq", "PartialOrd", "Ord", "FromIterator", "Self",
];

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
    /// the crate this file belongs to (`crates/s3lite-foo/..` -> `s3lite_foo`)
    pub krate: String,
    /// names this file imports from external crates (`use std::io::Write;`) and aliases of workspace crates (`use s3lite_urlkit as url;`)
    ext_names: HashSet<String>,
    int_alias: HashSet<String>,
    /// stack of the parent names the definitions in scope belong to (file module, inline module, impl self type + trait, enum, trait)
    parents: Vec<Vec<String>>,
    /// leaf imports of this file: bound name -> (parent module/enum, original name, crate)
    binds: HashMap<String, Vec<(String, String, String)>>,
    /// parents of the glob imports of this file (`use Enum::*`, `use crate::x::*`)
    globs: Vec<String>,
    /// workspace crates this file imports from
    import_crates: Vec<String>,
    /// leaf imports of this file as module paths: bound name -> (crate, `a::b::name`) for paths rooted in `crate` / `s3lite_x`
    bind_mods: HashMap<String, Vec<(String, String)>>,
    /// which handler produced the edit (RENAME_TRACE=<name> prints every edit of that name)
    why: &'static str,
    /// start offsets of the calls `name(..)` inside the initializer of `let name = ..` (they call the function, not the new binding)
    shadow_calls: HashSet<usize>,
    /// token fallback: the tokens being scanned are the body of a `Path { .. }` group
    fb_struct: bool,
    in_json: bool,
    /// the inline module the `use` item being scanned is in
    use_mod: Option<String>,
    /// the file is a module of a library crate (`crates/<c>/src/..`); tests and examples are crate roots of their own
    in_src: bool,
    /// module path of the code being visited (file module + inline modules)
    mpath: Vec<String>,
    /// the segment after the identifier being resolved in a path (set with `prefix`)
    next_seg: Option<String>,
    /// the path segments before the identifier being resolved (set by path_walk and the use tree walker)
    prefix: Vec<String>,
    /// scope keys: file module, inline modules, impls, traits, enums, structs, functions (innermost last)
    scopes: Vec<String>,
}

/// (crate, module path) of a source file under `crates/<c>/src/`: `a/b.rs` and `a/b/mod.rs` are module `a::b`, `lib.rs` the root.
pub fn module_of_file(file: &str) -> Option<(String, Vec<String>)> {
    let rest = file.strip_prefix("crates/")?;
    let (krate, rest) = rest.split_once('/')?;
    let rest = rest.strip_prefix("src/")?;
    let rest = rest.strip_suffix(".rs")?;
    let mut segs: Vec<String> = rest.split('/').map(str::to_string).collect();
    if segs.last().is_some_and(|s| s == "mod") {
        segs.pop();
    } else if segs.len() == 1 && (segs[0] == "lib" || segs[0] == "main") {
        segs.clear();
    }
    Some((krate.replace('-', "_"), segs))
}

pub fn module_name(file: &str) -> String {
    let p = std::path::Path::new(file);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    if matches!(stem, "mod" | "lib" | "main") {
        p.parent().and_then(|d| d.file_name()).and_then(|s| s.to_str()).unwrap_or("").to_string()
    } else {
        stem.to_string()
    }
}

pub fn crate_of(file: &str) -> String {
    match file.strip_prefix("crates/").and_then(|r| r.split('/').next()) {
        Some(c) => c.replace('-', "_"),
        None => "root".to_string(),
    }
}

/// Last identifier of a type, references stripped (`&mut Foo<T>` -> `Foo`); `[]`, `()`, `impl`, `dyn`, `fn` for the others.
pub fn type_last(t: &Type) -> String {
    match t {
        Type::Reference(r) => type_last(&r.elem),
        Type::Paren(p) => type_last(&p.elem),
        Type::Group(g) => type_last(&g.elem),
        Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(),
        Type::Slice(_) => "[]".into(),
        Type::Array(_) => "[;]".into(),
        Type::Tuple(_) => "()".into(),
        Type::ImplTrait(_) => "impl".into(),
        Type::TraitObject(_) => "dyn".into(),
        Type::BareFn(_) => "fn".into(),
        _ => "?".into(),
    }
}

pub fn nm(id: &Ident) -> String {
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
pub struct SerdeAttr {
    pub rename_ser: Option<String>,
    pub rename_de: Option<String>,
    pub all_ser: Option<Rule>,
    pub all_de: Option<Rule>,
    pub all_fields_ser: Option<Rule>,
    pub all_fields_de: Option<Rule>,
    pub skip: bool,
    pub flatten: bool,
    pub transparent: bool,
    pub delegate: bool,
}

fn lit_str(e: &Expr) -> Option<String> {
    if let Expr::Lit(ExprLit { lit: Lit::Str(s), .. }) = e { Some(s.value()) } else { None }
}

pub fn parse_serde(attrs: &[Attribute]) -> SerdeAttr {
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

fn derive_names(attrs: &[Attribute]) -> Vec<String> {
    let mut out = Vec::new();
    for a in attrs.iter().filter(|a| a.path().is_ident("derive")) {
        if let Ok(ps) = a.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated) {
            out.extend(ps.iter().filter_map(|p| p.segments.last().map(|s| s.ident.to_string())));
        }
    }
    out
}

pub fn derives_serde(attrs: &[Attribute]) -> bool {
    attrs.iter().filter(|a| a.path().is_ident("derive")).any(|a| {
        a.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)
            .map(|ps| ps.iter().any(|p| p.segments.last().is_some_and(|s| s.ident == "Serialize" || s.ident == "Deserialize")))
            .unwrap_or(false)
    })
}

/// Group of the item that the fragment `$x` names in a transcriber (`struct $x` -> type, `fn $x` -> function ...).
fn transcriber_groups(ts: TokenStream, out: &mut HashMap<String, u8>) {
    fn flat(ts: TokenStream, v: &mut Vec<TokenTree>) {
        for t in ts {
            match t {
                TokenTree::Group(g) => flat(g.stream(), v),
                t => v.push(t),
            }
        }
    }
    let mut toks = Vec::new();
    flat(ts, &mut toks);
    for i in 1..toks.len().saturating_sub(1) {
        let (TokenTree::Punct(d), TokenTree::Ident(x)) = (&toks[i], &toks[i + 1]) else { continue };
        if d.as_char() != '$' {
            continue;
        }
        let next_sep = matches!((toks.get(i + 2), toks.get(i + 3)), (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b))) if a.as_char() == ':' && b.as_char() == ':');
        let Some(TokenTree::Ident(prev)) = toks.get(i - 1) else {
            if next_sep {
                out.entry(x.to_string()).or_insert(TY);
            }
            continue;
        };
        let g = match prev.to_string().as_str() {
            "struct" | "enum" | "union" | "trait" | "type" | "impl" | "for" | "dyn" => TY,
            "fn" => FN,
            "const" | "static" => CONST,
            "mod" => MOD,
            "mut" if i >= 2 && matches!(&toks[i - 2], TokenTree::Ident(p) if p == "static") => CONST,
            _ => continue,
        };
        out.entry(x.to_string()).or_insert(g);
    }
}

/// Fragment kinds of a macro matcher: `$x:ident` -> x: ident.
fn matcher_kinds(ts: TokenStream, out: &mut HashMap<String, String>) {
    let toks: Vec<TokenTree> = ts.into_iter().collect();
    for (i, t) in toks.iter().enumerate() {
        match t {
            TokenTree::Group(g) => matcher_kinds(g.stream(), out),
            TokenTree::Punct(d) if d.as_char() == '$' => {
                if let (Some(TokenTree::Ident(x)), Some(TokenTree::Punct(c)), Some(TokenTree::Ident(k))) = (toks.get(i + 1), toks.get(i + 2), toks.get(i + 3)) {
                    if c.as_char() == ':' {
                        out.insert(x.to_string(), k.to_string());
                    }
                }
            }
            _ => {}
        }
    }
}

/// The transcriber of a macro arm with its fragments replaced by placeholder identifiers (`$name` -> `__name`, `$vis` dropped,
/// `$( .. ),*` -> `..` once), so that syn can parse it as ordinary items or statements and the visitor sees the real roles.
/// Spans stay those of the original source.
fn placeholder_stream(ts: TokenStream, kinds: &HashMap<String, String>) -> TokenStream {
    use proc_macro2::{Group, Ident as PIdent, Punct};
    let toks: Vec<TokenTree> = ts.into_iter().collect();
    let mut out: Vec<TokenTree> = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            TokenTree::Punct(d) if d.as_char() == '$' => match toks.get(i + 1) {
                Some(TokenTree::Ident(x)) if x == "crate" => {
                    out.push(TokenTree::Ident(PIdent::new("crate", x.span())));
                    i += 2;
                }
                Some(TokenTree::Ident(x)) => {
                    match kinds.get(&x.to_string()).map(String::as_str) {
                        Some("vis") => {}
                        Some("lifetime") => {
                            out.push(TokenTree::Punct(Punct::new(char::from(39u8), Spacing::Joint)));
                            out.push(TokenTree::Ident(PIdent::new(&format!("__{x}"), x.span())));
                        }
                        _ => out.push(TokenTree::Ident(PIdent::new(&format!("__{x}"), x.span()))),
                    }
                    i += 2;
                }
                Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis => {
                    out.extend(placeholder_stream(g.stream(), kinds));
                    i += 2;
                    // separator and repetition operator
                    match toks.get(i) {
                        Some(TokenTree::Punct(p)) if matches!(p.as_char(), '*' | '+' | '?') => i += 1,
                        Some(_) => i += 2,
                        None => {}
                    }
                }
                _ => {
                    out.push(toks[i].clone());
                    i += 1;
                }
            },
            TokenTree::Group(g) => {
                let mut ng = Group::new(g.delimiter(), placeholder_stream(g.stream(), kinds));
                ng.set_span(g.span());
                out.push(TokenTree::Group(ng));
                i += 1;
            }
            t => {
                out.push(t.clone());
                i += 1;
            }
        }
    }
    out.into_iter().collect()
}

/// (matcher, transcriber) of every arm of a macro_rules body.
fn macro_arms(body: TokenStream) -> Vec<(proc_macro2::Group, proc_macro2::Group)> {
    let toks: Vec<TokenTree> = body.into_iter().collect();
    let mut arms = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        if let (TokenTree::Group(m), Some(TokenTree::Group(t))) = (&toks[i], toks.get(i + 3)) {
            arms.push((m.clone(), t.clone()));
            i += 4;
        } else {
            i += 1;
        }
    }
    arms
}

impl<'s> V<'s> {
    pub fn new(apply: bool, src: &'s str, file: &str, sh: &'s mut Shared) -> Self {
        let file_is_modrs = matches!(std::path::Path::new(file).file_stem().and_then(|s| s.to_str()), Some("mod" | "lib" | "main"));
        V { apply, src, file: file.to_string(), file_is_modrs, sh, edits: Vec::new(), handled: HashSet::new(), in_foreign: false, fmt_ctx: false, locals: Vec::new(), krate: crate_of(file), ext_names: HashSet::new(), int_alias: HashSet::new(), parents: vec![vec![module_name(file)]], binds: HashMap::new(), globs: Vec::new(), import_crates: Vec::new(), bind_mods: HashMap::new(), why: "", shadow_calls: HashSet::new(), fb_struct: false, in_json: false, use_mod: None, in_src: module_of_file(file).is_some(), mpath: module_of_file(file).map(|k| k.1).unwrap_or_default(), prefix: Vec::new(), next_seg: None, scopes: vec![format!("mod:{file}")] }
    }

    pub fn fallback_file(&mut self, ts: TokenStream) {
        self.fb(ts);
    }

    /// The new spelling of `old` in group `g` at this position: function local overrides first (variables), then the global ones.
    fn newname(&self, g: u8, old: &str) -> String {
        if g == VAR {
            if let Some(f) = self.scopes.iter().rev().find(|s| s.starts_with("fn:")) {
                if let Some(n) = self.sh.local_ov.get(&(f.clone(), old.to_string())) {
                    return n.clone();
                }
            }
        }
        self.sh.new_name(g, old)
    }

    fn lookup(&self, g: u8, name: &str) -> Option<String> {
        let m = *self.sh.d.get(name)?;
        (m & g != 0).then(|| self.newname(g, name))
    }

    /// A statement list outside any function (the body of a macro arm): its bindings are locals like those of a function.
    fn enter_stmts(&mut self, stmts: &[Stmt], start: usize) {
        struct P(HashSet<String>);
        impl<'a> Visit<'a> for P {
            fn visit_pat_ident(&mut self, p: &'a PatIdent) {
                self.0.insert(nm(&p.ident));
                visit::visit_pat_ident(self, p);
            }
            fn visit_item_fn(&mut self, _: &'a ItemFn) {}
            fn visit_item_const(&mut self, i: &'a ItemConst) {
                self.0.insert(format!("const:{}", nm(&i.ident)));
            }
        }
        let mut pc = P(HashSet::new());
        for st in stmts {
            pc.visit_stmt(st);
        }
        let mut set = pc.0;
        if let Some(outer) = self.locals.last() {
            set.extend(outer.iter().cloned());
        }
        self.locals.push(set);
        // a macro inside a function belongs to that function (its bindings and their overrides)
        let scope = self.scopes.iter().rev().find(|s| s.starts_with("fn:")).cloned().unwrap_or_else(|| format!("fn:{}:{start}", self.file));
        self.scopes.push(scope);
    }

    /// The initializer of a static or const may contain closures and blocks with bindings: treat it like a function body.
    fn with_init_locals(&mut self, e: &Expr, body: impl FnOnce(&mut Self)) {
        struct P(HashSet<String>);
        impl<'a> Visit<'a> for P {
            fn visit_pat_ident(&mut self, p: &'a PatIdent) {
                self.0.insert(nm(&p.ident));
                visit::visit_pat_ident(self, p);
            }
            fn visit_item_fn(&mut self, _: &'a ItemFn) {}
        }
        let mut pc = P(HashSet::new());
        pc.visit_expr(e);
        let mut set = pc.0;
        if let Some(outer) = self.locals.last() {
            set.extend(outer.iter().cloned());
        }
        self.locals.push(set);
        self.scopes.push(format!("fn:{}:{}", self.file, syn::spanned::Spanned::span(e).byte_range().start));
        body(self);
        self.leave_fn();
    }

    /// A function item of that name is visible from this file: `let rt = rt();` calls the function, not the binding that is
    /// introduced by the same statement.
    fn fn_item_visible(&self, name: &str) -> bool {
        self.sh.visible.get(&self.file).and_then(|v| v.get(name)).is_some_and(|m| m & FN as u16 != 0)
            || self.sh.items.get(&(self.krate.clone(), name.to_string())).is_some_and(|m| m & FN as u16 != 0)
    }

    fn leave_fn(&mut self) {
        self.locals.pop();
        self.scopes.pop();
    }

    fn put(&mut self, s: usize, e: usize, old: &str, new: String, g: u8) {
        // a raw identifier (`r#use`) is replaced as a whole
        if self.src.get(s..e) == Some(format!("r#{old}").as_str()) {
            *self.sh.stats.entry((g, old.to_string())).or_default() += 1;
            self.edits.push(Edit { start: s, end: e, text: new });
            return;
        }
        if self.src.get(s..e) != Some(old) {
            self.sh.notes.insert(format!("{}: span mismatch for `{old}` at {s}..{e}", self.file));
            return;
        }
        *self.sh.stats.entry((g, old.to_string())).or_default() += 1;
        if std::env::var("RENAME_TRACE").is_ok_and(|t| t == old) {
            eprintln!("trace {}:{s} {old} -> {new} ({}) by {}", self.file, gname(g), self.why);
        }
        self.edits.push(Edit { start: s, end: e, text: new });
    }

    /// A definition of group `g`.
    fn def(&mut self, id: &Ident, g: u8) {
        self.why = "def";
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
            if !matches!(g, LT | MAC) && !self.in_foreign {
                let scope = self.scopes.last().cloned().unwrap_or_default();
                if g == FN {
                    if let Some(t) = scope.strip_prefix("impl:").and_then(|r| r.split(':').next()) {
                        self.sh.scoped.push((g, format!("implall:{t}"), name.clone()));
                    }
                }
                self.sh.scoped.push((g, scope, name.clone()));
            }
            if g == MOD {
                self.sh.mods_by_crate.entry(self.krate.clone()).or_default().insert(name.clone());
            }
            if !conforming(g, &name) && !is_var_pascal {
                if g == TY {
                    self.sh.tys_by_crate.entry(self.krate.clone()).or_default().insert(name.clone());
                }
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

    /// A use of an identifier whose possible groups are `prefs` (most likely first).  `guard` marks a value position: a value
    /// spelled like a tuple struct / variant constructor is left alone, and a type (group TY) is only a value when it is a
    /// constructor (a unit or tuple struct, a variant).
    fn use_(&mut self, id: &Ident, prefs: &[u8], guard: bool) {
        self.why = "use_";
        let name = nm(id);
        let (s, e) = rg(id);
        if !self.handled.insert(s) || !self.apply {
            return;
        }
        let Some(&mask) = self.sh.d.get(&name) else { return };
        let ctor = self.sh.ctor_names.contains(&name);
        let Some(&g) = prefs.iter().find(|&&g| mask & g != 0 && !(guard && g == TY && !ctor)) else { return };
        let new = self.newname(g, &name);
        if let Some(&g2) = prefs.iter().find(|&&g2| g2 != g && mask & g2 != 0 && self.newname(g2, &name) != new) {
            self.sh.amb.insert(format!("{name}: {} vs {} in {}", gname(g), gname(g2), self.file));
        }
        if guard && g != TY && ctor {
            self.sh.amb.insert(format!("{name}: value `{}` spelled like a type (left unchanged) in {}", gname(g), self.file));
            return;
        }
        self.put(s, e, &name, new, g);
    }

    /// Record a definition (conforming or not) for the resolution tables of the collect pass.
    fn rec(&mut self, id: &Ident, g: u8, assoc: bool, variant: bool) {
        if self.apply || self.in_foreign {
            return;
        }
        let name = nm(id);
        let bits = g as u16 | if variant { VARIANT } else { 0 };
        let key = (self.krate.clone(), name.clone());
        if !assoc {
            *self.sh.loc2.entry((self.krate.clone(), self.mpath.join("::"), name.clone())).or_default() |= bits;
        }
        *(if assoc { &mut self.sh.assoc } else { &mut self.sh.items }).entry(key).or_default() |= bits;
        *(if assoc { &mut self.sh.assoc_any } else { &mut self.sh.items_any }).entry(name.clone()).or_default() |= bits;
        for p in self.parents.last().cloned().unwrap_or_default() {
            if variant {
                self.sh.enum_names.insert(p.clone());
            }
            *self.sh.loc_any.entry((p.clone(), name.clone())).or_default() |= bits;
            *self.sh.loc.entry((self.krate.clone(), p, name.clone())).or_default() |= bits;
        }
    }

    /// The module a name of this file stands for when the file imports it (`use crate::pkg::policy;` where `pkg` re-exports
    /// `crate::domain::policy` which re-exports `s3lite_policy::domain::policy`): (crate, module path) of the real module.
    fn file_mod_target(&self, name: &str) -> Option<(String, String)> {
        if let Some(bm) = self.bind_mods.get(name) {
            for (c, p) in bm {
                if let Some(t) = self.chase_mod(c, p, 0) {
                    return Some(t);
                }
            }
        }
        if let Some(bs) = self.binds.get(name) {
            for (par, orig, c) in bs {
                if let Some(t) = self.resolve_mod_chain(c, par, orig, 0) {
                    return Some(t);
                }
            }
        }
        None
    }

    /// `crate::internal::config::api` where `internal::config` is a re-export of a module of another crate: the real (crate, path).
    fn chase_mod(&self, c: &str, p: &str, depth: usize) -> Option<(String, String)> {
        if self.sh.mod_paths.contains(&(c.to_string(), p.to_string())) {
            return Some((c.to_string(), p.to_string()));
        }
        if depth > 4 {
            return None;
        }
        let segs: Vec<&str> = p.split("::").filter(|x| !x.is_empty()).collect();
        // a module that glob imports a module of another crate: the child may live there
        for i in 0..segs.len() {
            let prefix = segs[..i].join("::");
            if let Some(ts) = self.sh.mod_globs.get(&(c.to_string(), prefix)) {
                for (c2, p2) in ts {
                    let np = p2.split("::").filter(|x| !x.is_empty()).chain(segs[i..].iter().copied()).collect::<Vec<_>>().join("::");
                    if let Some(t) = self.chase_mod(c2, &np, depth + 1) {
                        return Some(t);
                    }
                }
            }
        }
        for i in 1..segs.len() {
            if let Some((c2, mp2)) = self.sh.mod_reexp.get(&(c.to_string(), segs[i - 1].to_string())) {
                if self.sh.mod_paths.contains(&(c2.clone(), mp2.clone())) {
                    let np = std::iter::once(mp2.as_str()).chain(segs[i..].iter().copied()).collect::<Vec<_>>().join("::");
                    return self.chase_mod(c2, &np, depth + 1);
                }
            }
        }
        None
    }

    fn resolve_mod_chain(&self, c: &str, parent: &str, name: &str, depth: usize) -> Option<(String, String)> {
        if depth > 6 {
            return None;
        }
        for (c2, orig, mp) in self.sh.reexp.get(&(c.to_string(), parent.to_string(), name.to_string()))? {
            if !mp.is_empty() && self.sh.mod_paths.contains(&(c2.clone(), mp.clone())) {
                return Some((c2.clone(), mp.clone()));
            }
            if let Some((rest, last)) = mp.rsplit_once("::") {
                if let Some(par2) = rest.rsplit("::").next() {
                    if let Some(t) = self.resolve_mod_chain(c2, par2, last, depth + 1) {
                        return Some(t);
                    }
                }
            } else if !mp.is_empty() {
                // a module of the crate root re-exported by name
                if let Some(t) = self.resolve_mod_chain(c2, "", orig, depth + 1) {
                    return Some(t);
                }
            }
        }
        None
    }

    /// The workspace crate whose module `name` is (see `file_mod_target`).
    fn reexp_crate(&self, name: &str) -> Option<String> {
        if let Some(t) = self.file_mod_target(name) {
            return Some(t.0);
        }
        // a module of another workspace crate that this crate re-exports under that name (`pub(crate) use s3lite_kernel::domain;`)
        let (c, mp) = self.sh.mod_reexp.get(&(self.krate.clone(), name.to_string()))?;
        self.sh.mod_paths.contains(&(c.clone(), mp.clone())).then(|| c.clone())
    }

    /// The module a path prefix (`super::super::scanner`, `crate::a::b`, `s3lite_x::m`) leads to, when every segment is a module.
    fn parent_path(&self) -> Option<(String, String)> {
        let segs = &self.prefix;
        let first = segs.first()?;
        if !self.in_src && !first.starts_with("s3lite_") && self.file_mod_target(first).is_none() {
            return None;
        }
        let (mut c, mut path): (String, Vec<String>) = match first.as_str() {
            "crate" => (self.krate.clone(), Vec::new()),
            "self" => (self.krate.clone(), self.mpath.clone()),
            "super" => {
                let mut p = self.mpath.clone();
                p.pop();
                (self.krate.clone(), p)
            }
            n if n.starts_with("s3lite_") => (n.to_string(), Vec::new()),
            n if self.sh.crate_alias.contains_key(&(self.krate.clone(), n.to_string())) => (self.sh.crate_alias[&(self.krate.clone(), n.to_string())].clone(), Vec::new()),
            n if self.file_mod_target(n).is_some() => {
                // a module this file imported (directly or through re-exports)
                let (c, p) = self.file_mod_target(n).unwrap();
                (c, p.split("::").filter(|x| !x.is_empty()).map(str::to_string).collect())
            }
            n => {
                let mut child = self.mpath.clone();
                child.push(n.to_string());
                if self.sh.mod_paths.contains(&(self.krate.clone(), child.join("::"))) {
                    (self.krate.clone(), child)
                } else if self.sh.mod_paths.contains(&(self.krate.clone(), n.to_string())) {
                    (self.krate.clone(), vec![n.to_string()])
                } else {
                    return None;
                }
            }
        };
        for seg in &segs[1..] {
            if seg == "super" {
                path.pop();
                continue;
            }
            if seg == "self" {
                continue;
            }
            path.push(seg.clone());
            if !self.sh.mod_paths.contains(&(c.clone(), path.join("::"))) {
                match self.sh.mod_reexp.get(&(c.clone(), seg.clone())) {
                    Some((c2, mp2)) if self.sh.mod_paths.contains(&(c2.clone(), mp2.clone())) => {
                        c = c2.clone();
                        path = mp2.split("::").filter(|x| !x.is_empty()).map(str::to_string).collect();
                    }
                    _ => return None,
                }
            }
        }
        self.sh.mod_paths.contains(&(c.clone(), path.join("::"))).then(|| (c, path.join("::")))
    }

    /// Can the identifier `name`, at a position with the given parent (previous path segment) and root crate, be a definition
    /// of group `g`?  This is what tells the type `Values` from the method `Values`, a variant `Decrypt` from the function
    /// `Decrypt`, and names that come from generated code or external crates from the workspace definitions.
    fn refers(&self, name: &str, g: u8, parent: Option<&str>, root: Option<&str>, qualified: bool, strict: bool) -> bool {
        let g16 = g as u16;
        let hit = |m: Option<&u16>| m.is_some_and(|m| m & g16 != 0);
        if std::env::var("RENAME_TRACE").is_ok_and(|t| t == name) {
            eprintln!("trace-refers {} {name} g={g} prefix={:?} pp={:?} visible={:?} binds={:?}", self.file, self.prefix, self.parent_path(), self.sh.visible.get(&self.file).and_then(|v| v.get(name)), self.binds.get(name));
        }
        if !self.prefix.is_empty() {
            if let Some((c, path)) = self.parent_path() {
                // the module is known: its own and glob re-exported definitions decide which group the name is
                if let Some(m) = self.sh.loc2.get(&(c.clone(), path.clone(), name.to_string())) {
                    return m & g16 != 0;
                }
                if let Some(m) = self.sh.loc3.get(&(c, path, name.to_string())) {
                    return m & g16 != 0;
                }
            }
        }
        if let Some(p) = parent {
            let p = if p == "Self" { self.parents.last().and_then(|v| v.first()).cloned().unwrap_or_default() } else { p.to_string() };
            // `use a::Schema as S;`: the parent is the type `Schema`
            let p = self.binds.get(&p).and_then(|v| v.first()).map(|(_, orig, _)| orig.clone()).unwrap_or(p);
            let mut pcs: Vec<String> = match root {
                Some(r) => vec![r.to_string()],
                None => std::iter::once(self.krate.clone()).chain(self.import_crates.iter().cloned()).collect(),
            };
            if let Some(a) = self.sh.crate_alias.get(&(self.krate.clone(), p.clone())) {
                pcs.push(a.clone());
            }
            let mut known = false;
            for c in &pcs {
                let key = (c.clone(), p.clone(), name.to_string());
                if let Some(m) = self.sh.loc.get(&key) {
                    known = true;
                    if m & g16 != 0 {
                        return true;
                    }
                }
                // names the module `p` imports (`pub use other::{name}`) are reachable through it
                if let Some(v) = self.sh.reexp.get(&key) {
                    known = true;
                    if v.iter().any(|(c, orig, mp)| {
                        let is_mod = !mp.is_empty() && self.sh.mod_paths.contains(&(c.clone(), mp.clone()));
                        if is_mod { g == MOD } else { g != MOD && hit(self.sh.items.get(&(c.clone(), orig.clone()))) }
                    }) {
                        return true;
                    }
                }
                if let Some(cs) = self.sh.glob_reexp.get(&(c.clone(), p.clone())) {
                    if cs.iter().any(|c| hit(self.sh.items.get(&(c.clone(), name.to_string())))) {
                        return true;
                    }
                }
            }
            if known {
                return false;
            }
            // a type of another crate: `Type::name` is looked up by the type's name in every crate
            if self.parent_path().is_none() {
                if let Some(m) = self.sh.loc_any.get(&(p, name.to_string())) {
                    return m & g16 != 0;
                }
            }
        }
        // explicit imports of the name come first
        if !qualified {
            if let Some(bs) = self.binds.get(name) {
                for (parent, orig, c) in bs {
                    if hit(self.sh.loc.get(&(c.clone(), parent.clone(), orig.clone()))) || hit(self.sh.items.get(&(c.clone(), orig.clone()))) {
                        return true;
                    }
                }
            }
        }
        let mut crates: Vec<&str> = match root {
            Some(r) => vec![r],
            None => vec![self.krate.as_str()],
        };
        if let Some(a) = parent.and_then(|p| self.sh.crate_alias.get(&(self.krate.clone(), p.to_string()))) {
            // `admin_types::LogMask` with `use s3lite_admin_types as admin_types;`: only that crate
            crates = vec![a.as_str()];
        }
        if root.is_none() {
            crates.extend(self.import_crates.iter().map(String::as_str));
        }
        if !qualified {
            if let Some(m) = self.sh.visible.get(&self.file).and_then(|v| v.get(name)) {
                return m & g16 != 0;
            }
        }
        let mut defined_here = false;
        for c in &crates {
            let k = (c.to_string(), name.to_string());
            if hit(self.sh.items.get(&k)) || (qualified && hit(self.sh.assoc.get(&k))) {
                return true;
            }
            defined_here |= self.sh.items.get(&k).is_some_and(|m| *m != 0);
        }
        if strict || defined_here {
            // the name means something else in this crate (a function `info` next to a constant `info` of another crate)
            return false;
        }
        if !qualified {
            for gp in &self.globs {
                if hit(self.sh.loc.get(&(self.krate.clone(), gp.clone(), name.to_string()))) {
                    return true;
                }
            }
        }
        // re-exported from another crate (`use crate::prelude::*` chains)
        (root.is_none() || root.is_some_and(|r| self.sh.reexporting.contains(r))) && (hit(self.sh.items_any.get(name)) || (qualified && hit(self.sh.assoc_any.get(name))))
    }

    /// `use_` for the last segment of a path: the candidate groups are also checked against the definitions the position can see.
    fn use_res(&mut self, id: &Ident, prefs: &[u8], guard: bool, parent: Option<&str>, root: Option<&str>, qualified: bool, strict: bool) {
        self.why = "use_res";
        let name = nm(id);
        let (s, e) = rg(id);
        if std::env::var("RENAME_TRACE").is_ok_and(|t| t == name) {
            eprintln!("trace-use_res {}:{s} {name} handled={} prefs={:?} parent={parent:?} root={root:?} q={qualified} strict={strict} mask={:?}", self.file, self.handled.contains(&s), prefs, self.sh.d.get(&name));
        }
        if !self.apply || self.handled.contains(&s) {
            return;
        }
        let Some(&mask) = self.sh.d.get(&name) else {
            self.handled.insert(s);
            return;
        };
        self.handled.insert(s);
        if self.in_json && name == "null" {
            return;
        }
        if !qualified && !prefs.contains(&FIELD) && PRELUDE.contains(&name.as_str()) && !self.binds.contains_key(&name) && !self.sh.items.get(&(self.krate.clone(), name.clone())).is_some_and(|m| *m != 0) {
            return;
        }
        // the group is the first one the position can see (conforming definitions count too: a variant `String` and a method
        // `String` under one type are two things); it is renamed only when that definition is non conforming
        let ok = |sh: &Self, g: u8| -> bool {
            if matches!(g, VAR | FIELD | LT) {
                mask & g != 0
            } else {
                sh.refers(&name, g, parent, root, qualified, strict) && !(guard && g == TY && !sh.sh.ctor_names.contains(&name))
            }
        };
        let Some(&g) = prefs.iter().find(|&&g| ok(self, g)) else {
            if prefs.iter().any(|&g| mask & g != 0) {
                self.sh.unresolved.insert(format!("{name}	{}", gname(prefs.iter().copied().find(|&g| mask & g != 0).unwrap())));
            }
            return;
        };
        if mask & g == 0 {
            return;
        }
        let new = self.newname(g, &name);
        self.put(s, e, &name, new, g);
    }

    /// Is the first segment of a path an external crate (or something imported from one)?
    fn is_ext_root(&self, first: &Ident, leading_colon: bool) -> bool {
        let n = nm(first);
        if matches!(n.as_str(), "crate" | "self" | "super" | "Self") || n.starts_with("s3lite") || self.int_alias.contains(&n) {
            return false;
        }
        if self.ext_names.contains(&n) {
            return true;
        }
        if !self.sh.ext_crates.contains(&n) {
            return false;
        }
        // a module of this crate that is spelled like a dependency wins (unless the path starts with `::`)
        leading_colon || !self.sh.mods_by_crate.get(&self.krate).is_some_and(|m| m.contains(&n))
    }

    /// The crate a path belongs to, by its first segment.
    fn path_crate(&self, first: &Ident) -> String {
        let n = nm(first);
        if n.starts_with("s3lite_") { n } else { self.krate.clone() }
    }

    /// A non final path segment: a module or a type (`node::new`, `Type::Variant`).  A name that is a module of the crate the
    /// path leads into stays unless that crate defines a type with the same spelling too.
    fn use_mid(&mut self, id: &Ident, pcrate: &str, in_use: bool) {
        let name = nm(id);
        let (s, e) = rg(id);
        if !self.handled.insert(s) || !self.apply {
            return;
        }
        let Some(&mask) = self.sh.d.get(&name) else { return };
        let (has_mod, has_ty) = (mask & MOD != 0, mask & TY != 0);
        let is_mod = self.sh.mods_by_crate.get(pcrate).is_some_and(|m| m.contains(&name));
        let is_ty = self.sh.tys_by_crate.get(pcrate).is_some_and(|m| m.contains(&name));
        // the module tree knows whether `<prefix>::name` is a module
        let known_mod: Option<bool> = {
            if self.prefix.is_empty() {
                if !self.in_src {
                    None
                } else {
                let mut child = self.mpath.clone();
                child.push(name.clone());
                let k = &self.krate;
                (self.sh.mod_paths.contains(&(k.clone(), child.join("::"))) || self.sh.mod_paths.contains(&(k.clone(), name.clone()))).then_some(true)
                }
            } else {
                self.parent_path().map(|(c, p)| {
                    let child = if p.is_empty() { name.clone() } else { format!("{p}::{name}") };
                    self.sh.mod_paths.contains(&(c, child))
                })
            }
        };
        // a module of that name that defines the next segment (`handlers::handlers` through `use super::*`)
        let known_mod = if known_mod != Some(true) {
            let next = self.next_seg.clone();
            let mut crates: Vec<String> = vec![self.krate.clone()];
            crates.extend(self.import_crates.iter().cloned());
            if let Some(cs) = self.sh.crate_imports.get(&self.krate) {
                crates.extend(cs.iter().cloned());
            }
            if pcrate != self.krate {
                crates.push(pcrate.to_string());
            }
            let found = next.is_some_and(|nx| {
                crates.iter().any(|c| {
                    self.sh.mods_named.get(&(c.clone(), name.clone())).is_some_and(|ps| {
                        ps.iter().any(|p| self.sh.loc2.contains_key(&(c.clone(), p.clone(), nx.clone())) || self.sh.loc3.contains_key(&(c.clone(), p.clone(), nx.clone())))
                    })
                })
            });
            if found { Some(true) } else { known_mod }
        } else {
            known_mod
        };
        let known_mod = if self.reexp_crate(&name).is_some() {
            Some(true)
        } else if let Some(bm) = self.bind_mods.get(&name).filter(|_| self.prefix.is_empty()) {
            // a name this file imported by `use s3lite_x::a::name;`: a module when that path is one
            if bm.iter().any(|(c, p)| self.sh.mod_paths.contains(&(c.clone(), p.clone()))) { Some(true) } else { known_mod }
        } else {
            known_mod
        };
        if known_mod == Some(true) && !has_mod {
            return;
        }
        if known_mod == Some(false) && has_ty && !has_mod {
            let new = self.newname(TY, &name);
            self.put(s, e, &name, new, TY);
            return;
        }
        // an enum is the only type a `use` path can go through (`use Algorithm::*`); a module of the same spelling wins otherwise
        let is_enum = self.sh.enum_names.contains(&name);
        let g = match (has_mod, has_ty) {
            (false, false) => return,
            (true, false) => MOD,
            (false, true) => {
                if is_mod && (!is_ty || (in_use && !is_enum)) {
                    return;
                }
                TY
            }
            (true, true) => {
                self.sh.amb.insert(format!("{name}: module vs type in {} (crate {pcrate})", self.file));
                if is_ty && !is_mod { TY } else { MOD }
            }
        };
        let new = self.newname(g, &name);
        self.put(s, e, &name, new, g);
    }

    fn path_walk(&mut self, p: &Path, qself_tail: bool, first: &[u8], mid: &[u8], last: &[u8], guard: bool) {
        let _ = mid;
        let n = p.segments.len();
        let Some(seg0) = p.segments.first() else { return };
        if self.is_ext_root(&seg0.ident, p.leading_colon.is_some()) {
            for seg in &p.segments {
                self.mark(&seg.ident);
                self.visit_path_arguments(&seg.arguments);
            }
            return;
        }
        let pcrate = self.path_crate(&seg0.ident);
        let _ = first;
        for (i, seg) in p.segments.iter().enumerate() {
            if i + 1 == n || (n == 1 && !qself_tail) {
                let parent = if i > 0 { Some(nm(&p.segments[i - 1].ident)) } else { None };
                let root = {
                    let r = nm(&seg0.ident);
                    let base = if n > 1 && (r == "crate" || r == "self" || r == "super") { Some(self.krate.clone()) } else if r.starts_with("s3lite_") { Some(r) } else { None };
                    // a module of another workspace crate re-exported by this one (`pub use s3lite_kernel::domain;`)
                    p.segments.iter().take(n - 1).find_map(|sg| self.reexp_crate(&nm(&sg.ident))).or(base)
                };
                self.prefix = p.segments.iter().take(i).map(|sg| nm(&sg.ident)).collect();
                self.use_res(&seg.ident, last, guard, parent.as_deref(), root.as_deref(), n > 1 || qself_tail, false);
                self.prefix.clear();
            } else {
                self.prefix = p.segments.iter().take(i).map(|sg| nm(&sg.ident)).collect();
                self.next_seg = p.segments.get(i + 1).map(|sg| nm(&sg.ident));
                self.use_mid(&seg.ident, &pcrate, false);
                self.prefix.clear();
                self.next_seg = None;
            }
            self.visit_path_arguments(&seg.arguments);
        }
    }

    fn type_path(&mut self, p: &Path) {
        self.path_walk(p, false, &[MOD, TY], &[MOD, TY], &[TY], false);
    }

    fn is_local(&self, name: &str) -> bool {
        self.locals.last().is_some_and(|s| s.contains(name) && !s.contains(&format!("const:{name}")))
    }

    /// A `const` / `static` item declared inside the current function.
    fn is_local_const(&self, name: &str) -> bool {
        self.locals.last().is_some_and(|s| s.contains(&format!("const:{name}")))
    }

    fn value_path(&mut self, p: &Path, qself_tail: bool, called: bool) {
        let single = p.segments.len() == 1 && !qself_tail;
        let last: &[u8] = if single && p.segments.first().is_some_and(|s| self.is_local_const(&nm(&s.ident))) {
            &[CONST]
        } else if single && p.segments.first().is_some_and(|s| self.is_local(&nm(&s.ident)) && !(called && self.shadow_calls.contains(&s.ident.span().byte_range().start))) {
            &[VAR]
        } else if called {
            &[FN, TY, CONST]
        } else {
            &[CONST, TY, FN]
        };
        self.path_walk(p, qself_tail, &[MOD, TY], &[MOD, TY], last, true);
    }

    /// Names bound in a function: patterns (syn), `let`/`mut`/`ref` tokens (also inside macros), and the variables rustc flagged in it.
    fn enter_fn(&mut self, node: &(impl ToTokens + syn::spanned::Spanned), sig: &Signature, block: Option<&Block>) {
        struct P(HashSet<String>, HashSet<usize>, HashSet<usize>);
        struct CallFinder<'n>(&'n str, Vec<usize>);
        impl<'a, 'n> Visit<'a> for CallFinder<'n> {
            fn visit_expr_call(&mut self, c: &'a ExprCall) {
                if let Expr::Path(p) = &*c.func {
                    if p.qself.is_none() && p.path.segments.len() == 1 && p.path.segments[0].ident == self.0 {
                        self.1.push(p.path.segments[0].ident.span().byte_range().start);
                    }
                }
                visit::visit_expr_call(self, c);
            }
            fn visit_expr_closure(&mut self, _: &'a ExprClosure) {}
        }
        impl<'a> Visit<'a> for P {
            fn visit_local(&mut self, l: &'a Local) {
                if let (Pat::Ident(pi), Some(init)) = (&l.pat, &l.init) {
                    let name = nm(&pi.ident);
                    let mut cf = CallFinder(name.as_str(), Vec::new());
                    cf.visit_expr(&init.expr);
                    self.2.extend(cf.1);
                }
                visit::visit_local(self, l);
            }
            fn visit_pat_ident(&mut self, p: &'a PatIdent) {
                // a constant used as a pattern is not a binding
                if !self.1.contains(&p.ident.span().byte_range().start) {
                    self.0.insert(nm(&p.ident));
                }
                visit::visit_pat_ident(self, p);
            }
            fn visit_item_fn(&mut self, _: &'a ItemFn) {}
            fn visit_item_const(&mut self, i: &'a ItemConst) {
                self.0.insert(format!("const:{}", nm(&i.ident)));
                visit::visit_item_const(self, i);
            }
            fn visit_item_static(&mut self, i: &'a ItemStatic) {
                self.0.insert(format!("const:{}", nm(&i.ident)));
                visit::visit_item_static(self, i);
            }
        }
        let mut pc = P(HashSet::new(), self.sh.const_pat_at.get(&self.file).cloned().unwrap_or_default(), HashSet::new());
        for a in &sig.inputs {
            pc.visit_fn_arg(a);
        }
        if let Some(b) = block {
            pc.visit_block(b);
        }
        self.shadow_calls.extend(pc.2.iter().copied());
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
                // `let x`, `ref x`, `mut x` (a pattern binding, not the `&mut x` of an expression)
                let borrow = matches!(i.checked_sub(2).and_then(|j| toks.get(j)), Some(TokenTree::Punct(q)) if q.as_char() == '&');
                let for_in = p == "for" && matches!(toks.get(i + 1), Some(TokenTree::Ident(n)) if n == "in");
                if matches!(p.to_string().as_str(), "let" | "ref") || (p == "mut" && !borrow) || for_in {
                    set.insert(nm(id));
                }
            }
        }
        // patterns of `let` / `if let` / `while let` inside macro tokens: `let Some(result) = ..`
        for (i, t) in toks.iter().enumerate() {
            if matches!(t, TokenTree::Ident(l) if l == "let") {
                let mut j = i + 1;
                while let Some(tj) = toks.get(j) {
                    match tj {
                        TokenTree::Punct(p) if matches!(p.as_char(), '=' | ';') => break,
                        // the type annotation of the binding is not part of the pattern
                        TokenTree::Punct(p) if p.as_char() == ':' && !matches!(toks.get(j + 1), Some(TokenTree::Punct(q)) if q.as_char() == ':') && !matches!(j.checked_sub(1).and_then(|k| toks.get(k)), Some(TokenTree::Punct(q)) if q.as_char() == ':') => break,
                        TokenTree::Ident(id) => {
                            let n = nm(id);
                            let next_path = matches!((toks.get(j + 1), toks.get(j + 2)), (Some(TokenTree::Punct(a)), Some(TokenTree::Punct(b))) if a.as_char() == ':' && b.as_char() == ':');
                            if n.starts_with(|c: char| c.is_lowercase() || c == '_') && !names::KEYWORDS.contains(&n.as_str()) && !next_path {
                                set.insert(n);
                            }
                        }
                        _ => {}
                    }
                    j += 1;
                    if j > i + 40 {
                        break;
                    }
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
        self.scopes.push(format!("fn:{}:{}", self.file, r.start));
        if self.sh.abbrev_on && !self.apply {
            let scope = self.scopes.last().cloned().unwrap_or_default();
            for a in &sig.inputs {
                if let FnArg::Typed(pt) = a {
                    let ty = type_last(&pt.ty);
                    let mut pc2 = P(HashSet::new(), HashSet::new(), HashSet::new());
                    pc2.visit_pat(&pt.pat);
                    for n in pc2.0 {
                        self.sh.params.insert((scope.clone(), n), ty.clone());
                    }
                }
            }
            let idents: HashSet<String> = toks.iter().filter_map(|t| if let TokenTree::Ident(id) = t { Some(nm(id)) } else { None }).collect();
            self.sh.fn_idents.insert(scope, idents);
        }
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
        self.why = "inline";
        let Some(&mask) = self.sh.d.get(name) else { return };
        let local = [VAR];
        let nonlocal = [CONST, VAR];
        let prefs = if self.is_local(name) && prefs.contains(&VAR) { &local[..] } else if prefs.contains(&VAR) && prefs.contains(&CONST) { &nonlocal[..] } else { prefs };
        let Some(&g) = prefs.iter().find(|&&g| mask & g != 0) else { return };
        let new = self.newname(g, name);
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
                    let was = self.fb_struct;
                    self.fb_struct = g.delimiter() == Delimiter::Brace && idx > 0 && matches!(&toks[idx - 1], TokenTree::Ident(p) if !names::KEYWORDS.contains(&p.to_string().as_str()));
                    self.fb(st);
                    self.fb_struct = was;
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
                    let next_sep = punct(i + 1, ':') && punct(i + 2, ':') && !punct(i + 3, '<');
                    let next_colon = punct(i + 1, ':') && !next_sep;
                    let next_paren = matches!(toks.get(idx + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis);
                    let next_brace = matches!(toks.get(idx + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace);
                    // `name { field: value, .. }` / `name {}`: the group looks like the body of a struct literal
                    let struct_body = match toks.get(idx + 1) {
                        Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Brace => {
                            let inner: Vec<TokenTree> = g.stream().into_iter().take(3).collect();
                            match &inner[..] {
                                [] => true,
                                [TokenTree::Ident(_), TokenTree::Punct(c), ..] => (c.as_char() == ':' && !matches!(inner.get(2), Some(TokenTree::Punct(d)) if d.as_char() == ':')) || c.as_char() == ',',
                                [TokenTree::Punct(a), TokenTree::Punct(b), ..] => a.as_char() == '.' && b.as_char() == '.',
                                _ => false,
                            }
                        }
                        _ => false,
                    };
                    let prev_lt = punct(i - 1, '\'');
                    let name = nm(id);
                    if names::KEYWORDS.contains(&name.as_str()) {
                        continue;
                    }
                    // `Foo { name, other }`: a shorthand field of a struct literal in unparsed tokens
                    if self.fb_struct && self.apply && (idx == 0 || punct(i - 1, ',')) && (idx + 1 == toks.len() || punct(i + 1, ',')) && !punct(i - 1, '$') {
                        self.shorthand(id, false, None);
                        continue;
                    }
                    if PRELUDE.contains(&name.as_str()) && !punct(i - 1, '.') && !punct(i + 1, ':') | (punct(i + 1, ':') && punct(i + 2, ':')) && !self.binds.contains_key(&name) {
                        continue;
                    }
                    // a path rooted in an external crate (`::core::default::Default`, `std::io::Write`) is not ours
                    {
                        let mut j = i;
                        while punct(j - 1, ':') && punct(j - 2, ':') && ident_at(j - 3).is_some_and(|k| !names::KEYWORDS.contains(&k.as_str()) || matches!(k.as_str(), "self" | "super" | "crate")) {
                            j -= 3;
                        }
                        let leading = punct(j - 1, ':') && punct(j - 2, ':');
                        if j != i || leading {
                            if let Some(root) = ident_at(j) {
                                if (self.sh.ext_crates.contains(&root) || self.ext_names.contains(&root)) && !root.starts_with("s3lite") && !self.int_alias.contains(&root) {
                                    continue;
                                }
                            }
                        }
                    }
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
                        _ if punct(i - 1, '<') && !punct(i - 2, '<') => vec![TY],
                        _ if matches!(toks.get(idx + 1), Some(TokenTree::Punct(p)) if p.as_char() == '!') && matches!(toks.get(idx + 2), Some(TokenTree::Group(_))) => vec![MAC],
                        _ if prev_dot && next_paren => vec![FN],
                        _ if prev_dot => vec![FIELD],
                        // `S::Error`: the segment before a generic parameter (one or two capitals) is a type, so is the last one
                        _ if prev_sep && ident_at(i - 3).is_some_and(|p| p.len() == 1 && p.chars().all(|c: char| c.is_uppercase())) => vec![TY],
                        _ if prev_sep => {
                            if next_sep {
                                vec![MOD, TY]
                            } else if next_paren {
                                vec![FN, TY]
                            } else {
                                vec![CONST, FN, TY]
                            }
                        }
                        _ if pascal && name.len() == 1 && name.chars().all(|c: char| c.is_uppercase()) => vec![TY],
                        _ if next_sep => vec![MOD, TY],
                        _ if next_brace && struct_body && !pascal && !punct(i - 1, '*') && !punct(i - 1, '&') && !matches!(prev.as_deref(), Some("if" | "while" | "match" | "in" | "for" | "loop")) => vec![TY],
                        _ if next_colon => vec![FIELD, VAR, CONST],
                        _ if next_paren => vec![FN, TY],
                        _ if pascal => vec![TY, CONST],
                        _ => vec![VAR, FN, CONST, TY],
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
                    let parent = if prev_sep { ident_at(i - 3) } else { None };
                    // a name bound in the enclosing function is that variable (a closure `goOffline(..)`); VAR otherwise only after
                    // `let` / `mut` / `ref`
                    let mut prefs = prefs;
                    if !defs && !prev_dot && !prev_sep && !next_sep && !next_colon && self.is_local(&name) {
                        prefs = vec![VAR];
                    } else if !defs {
                        prefs.retain(|&g| g != VAR);
                    }
                    let next_comma = matches!(toks.get(idx + 1), Some(TokenTree::Punct(p)) if matches!(p.as_char(), ',' | ';'));
                    let prev_comma = idx == 0 || matches!(&toks[idx - 1], TokenTree::Punct(p) if p.as_char() == ',');
                    let strict = !pascal && !prev_sep && !prev_dot && !defs && !next_colon && prev.is_none() && next_comma && prev_comma;
                    self.use_res(id, &prefs, false, parent.as_deref(), None, prev_sep || prev_dot, strict);
                }
                TokenTree::Punct(_) => {}
            }
        }
    }

    // ---- use trees --------------------------------------------------------------------------------------------------------

    /// Is the root of a `use` tree an external crate (or a name imported from one)?
    fn use_root_ext(&self, id: &Ident, leading_colon: bool) -> bool {
        self.is_ext_root(id, leading_colon)
    }

    /// The names an external `use` brings into the file (so that paths starting with them are left alone), and the aliases of
    /// workspace crates.
    fn scan_use(&mut self, t: &UseTree, ext: Option<bool>, colon: bool) {
        self.scan_use_in(t, ext, colon, None, None, Vec::new());
    }

    fn scan_use_in(&mut self, t: &UseTree, ext: Option<bool>, colon: bool, parent: Option<String>, root: Option<String>, path: Vec<String>) {
        match t {
            UseTree::Path(p) => {
                let ext = ext.or_else(|| Some(self.use_root_ext(&p.ident, colon)));
                let n = nm(&p.ident);
                let root = root.or_else(|| {
                    if matches!(n.as_str(), "crate" | "self" | "super") {
                        Some(self.krate.clone())
                    } else if n.starts_with("s3lite_") {
                        if !self.import_crates.contains(&n) {
                            self.import_crates.push(n.clone());
                        }
                        if !self.apply {
                            self.sh.crate_imports.entry(self.krate.clone()).or_default().insert(n.clone());
                        }
                        Some(n.clone())
                    } else {
                        Some(self.krate.clone())
                    }
                });
                let mut path = path;
                path.push(n.clone());
                self.scan_use_in(&p.tree, ext, colon, Some(n), root, path);
            }
            UseTree::Name(n) => {
                let ext = ext.unwrap_or_else(|| self.use_root_ext(&n.ident, colon));
                let name = nm(&n.ident);
                if name == "self" && !ext {
                    // `use a::b::{self}` binds the module `b`
                    if let (Some(first), Some(last)) = (path.first(), path.last()) {
                        let rest: Vec<&str> = path.iter().skip(1).map(String::as_str).collect();
                        if first == "crate" {
                            self.bind_mods.entry(last.clone()).or_default().push((self.krate.clone(), rest.join("::")));
                        } else if first.starts_with("s3lite_") {
                            self.bind_mods.entry(last.clone()).or_default().push((first.clone(), rest.join("::")));
                        }
                    }
                }
                if ext {
                    self.ext_names.insert(name);
                } else if let Some(par) = parent {
                    self.int_alias.insert(name.clone());
                    let c = root.unwrap_or_else(|| self.krate.clone());
                    if let Some(first) = path.first() {
                        let rest: Vec<&str> = path.iter().skip(1).map(String::as_str).chain(std::iter::once(name.as_str())).collect();
                        if first == "super" || first == "self" {
                            // relative to the module of this file
                            let mut base = self.mpath.clone();
                            let mut i = 0;
                            while path.get(i).is_some_and(|s| s == "super" || s == "self") {
                                if path[i] == "super" {
                                    base.pop();
                                }
                                i += 1;
                            }
                            base.extend(path.iter().skip(i).cloned());
                            base.push(name.clone());
                            self.bind_mods.entry(name.clone()).or_default().push((self.krate.clone(), base.join("::")));
                        } else if first == "crate" {
                            self.bind_mods.entry(name.clone()).or_default().push((self.krate.clone(), rest.join("::")));
                        } else if first.starts_with("s3lite_") {
                            self.bind_mods.entry(name.clone()).or_default().push((first.clone(), rest.join("::")));
                        }
                    }
                    if !self.apply {
                        let mp = match path.first() {
                            Some(f) if f == "crate" || f.starts_with("s3lite_") => path.iter().skip(1).map(String::as_str).chain(std::iter::once(name.as_str())).collect::<Vec<_>>().join("::"),
                            _ => String::new(),
                        };
                        if c != self.krate {
                            self.sh.reexporting.insert(self.krate.clone());
                        }
                        if c != self.krate && !mp.is_empty() {
                            self.sh.mod_reexp.insert((self.krate.clone(), name.clone()), (c.clone(), mp.clone()));
                        }
                        self.sh.reexp.entry((self.krate.clone(), self.use_mod.clone().unwrap_or_else(|| module_name(&self.file)), name.clone())).or_default().push((c.clone(), name.clone(), mp));
                    }
                    self.binds.entry(name.clone()).or_default().push((par, name, c));
                }
            }
            UseTree::Rename(r) => {
                let ext = ext.unwrap_or_else(|| self.use_root_ext(&r.ident, colon));
                if r.ident != "self" && !ext {
                    if let Some(first) = path.first() {
                        let rest: Vec<&str> = path.iter().skip(1).map(String::as_str).chain(std::iter::once(nm(&r.ident).leak() as &str)).collect();
                        if first == "crate" {
                            self.bind_mods.entry(nm(&r.rename)).or_default().push((self.krate.clone(), rest.join("::")));
                        } else if first.starts_with("s3lite_") {
                            self.bind_mods.entry(nm(&r.rename)).or_default().push((first.clone(), rest.join("::")));
                        }
                    }
                }
                if r.ident == "self" && !ext {
                    if let Some(first) = path.first() {
                        let rest: Vec<&str> = path.iter().skip(1).map(String::as_str).collect();
                        if first == "crate" {
                            self.bind_mods.entry(nm(&r.rename)).or_default().push((self.krate.clone(), rest.join("::")));
                        } else if first.starts_with("s3lite_") {
                            self.bind_mods.entry(nm(&r.rename)).or_default().push((first.clone(), rest.join("::")));
                        }
                    }
                }
                if !ext && nm(&r.ident) != "self" {
                    self.int_alias.insert(nm(&r.rename));
                }
                if ext {
                    self.ext_names.insert(nm(&r.rename));
                } else if nm(&r.ident).starts_with("s3lite") {
                    self.int_alias.insert(nm(&r.rename));
                    if !self.apply {
                        self.sh.crate_alias.insert((self.krate.clone(), nm(&r.rename)), nm(&r.ident));
                    }
                } else if let Some(par) = parent {
                    let c = root.unwrap_or_else(|| self.krate.clone());
                    if !self.apply {
                        let mp = match path.first() {
                            Some(f) if f == "crate" || f.starts_with("s3lite_") => path.iter().skip(1).map(String::as_str).chain(std::iter::once(nm(&r.ident).leak() as &str)).collect::<Vec<_>>().join("::"),
                            _ => String::new(),
                        };
                        if c != self.krate && !mp.is_empty() {
                            self.sh.reexporting.insert(self.krate.clone());
                            self.sh.mod_reexp.insert((self.krate.clone(), nm(&r.rename)), (c.clone(), mp.clone()));
                        }
                        self.sh.reexp.entry((self.krate.clone(), self.use_mod.clone().unwrap_or_else(|| module_name(&self.file)), nm(&r.rename))).or_default().push((c.clone(), nm(&r.ident), mp));
                        self.sh.aliases.insert(nm(&r.rename), nm(&r.ident));
                    }
                    self.binds.entry(nm(&r.rename)).or_default().push((par, nm(&r.ident), c));
                } else if !self.apply || true {
                    // `use Schema as S;` of an item of the current module
                    self.binds.entry(nm(&r.rename)).or_default().push((module_name(&self.file), nm(&r.ident), self.krate.clone()));
                }
            }
            UseTree::Glob(_) => {
                if ext != Some(true) {
                    if !self.apply {
                        self.sh.globs_of.entry(self.file.clone()).or_default().push(path);
                        if let Some(r) = &root {
                            self.sh.glob_reexp.entry((self.krate.clone(), self.use_mod.clone().unwrap_or_else(|| module_name(&self.file)))).or_default().push(r.clone());
                        }
                    }
                    if let Some(par) = parent {
                        self.globs.push(par);
                    }
                }
            }
            UseTree::Group(g) => {
                for it in &g.items {
                    self.scan_use_in(it, ext, colon, parent.clone(), root.clone(), path.clone());
                }
            }
        }
    }

    fn use_tree(&mut self, t: &UseTree, ext: Option<bool>, pcrate: Option<String>, colon: bool) {
        self.use_tree_in(t, ext, pcrate, colon, None, false, Vec::new());
    }

    fn use_tree_in(&mut self, t: &UseTree, ext: Option<bool>, pcrate: Option<String>, colon: bool, parent: Option<String>, in_group: bool, path: Vec<String>) {
        match t {
            UseTree::Path(p) => {
                let ext = ext.or_else(|| Some(self.use_root_ext(&p.ident, colon)));
                let pcrate = pcrate.unwrap_or_else(|| self.path_crate(&p.ident));
                let pcrate = self.reexp_crate(&nm(&p.ident)).unwrap_or(pcrate);
                if ext == Some(true) || matches!(nm(&p.ident).as_str(), "crate" | "self" | "super") || nm(&p.ident).starts_with("s3lite_") {
                    self.mark(&p.ident);
                } else {
                    self.prefix = path.clone();
                    self.next_seg = match &*p.tree {
                        UseTree::Name(n) => Some(nm(&n.ident)),
                        UseTree::Path(q) => Some(nm(&q.ident)),
                        UseTree::Rename(r) => Some(nm(&r.ident)),
                        _ => None,
                    };
                    self.use_mid(&p.ident, &pcrate, true);
                    self.prefix.clear();
                    self.next_seg = None;
                }
                let mut np = path.clone();
                np.push(nm(&p.ident));
                self.use_tree_in(&p.tree, ext, Some(pcrate), colon, Some(nm(&p.ident)), in_group, np);
            }
            UseTree::Name(n) => {
                self.prefix = path;
                self.use_leaf(&n.ident, ext, pcrate.as_deref(), parent.as_deref(), in_group, false);
                self.prefix.clear();
            }
            UseTree::Rename(r) => {
                self.prefix = path;
                self.use_leaf(&r.ident, ext, pcrate.as_deref(), parent.as_deref(), true, true);
                self.prefix.clear();
                self.mark(&r.rename);
            }
            UseTree::Glob(_) => {}
            UseTree::Group(g) => {
                for it in &g.items {
                    self.use_tree_in(it, ext, pcrate.clone(), colon, parent.clone(), true, path.clone());
                }
            }
        }
    }

    fn use_leaf(&mut self, id: &Ident, ext: Option<bool>, pcrate: Option<&str>, parent: Option<&str>, in_group: bool, single: bool) {
        let name = nm(id);
        if !self.apply {
            if ext == Some(true) && name.starts_with(|c: char| c.is_uppercase()) && name.chars().any(char::is_lowercase) {
                self.sh.type_names.insert(name);
            }
            self.mark(id);
            return;
        }
        if ext == Some(true) {
            self.mark(id);
            return;
        }
        let root = pcrate.map(str::to_string);
        self.use_leaf_res(id, parent, root.as_deref(), in_group, single);
    }

    /// A leaf of a `use` tree names a module level item (or an enum variant / re-export of the module it comes from): methods and
    /// associated items of the same spelling are not importable.
    fn refers_leaf(&self, name: &str, g: u8, parent: Option<&str>, root: Option<&str>) -> bool {
        self.refers(name, g, parent, root, false, false)
    }

    /// A `use` leaf imports every definition of that name (a type `Name` and a function `Name` live in different namespaces):
    /// when some of them are renamed and some are not (or are renamed differently) the leaf lists all the new spellings.
    fn use_leaf_res(&mut self, id: &Ident, parent: Option<&str>, root: Option<&str>, in_group: bool, single: bool) {
        let name = nm(id);
        let (s, e) = rg(id);
        if self.handled.contains(&s) {
            return;
        }
        self.handled.insert(s);
        let Some(&mask) = self.sh.d.get(&name) else { return };
        let mut news: Vec<String> = Vec::new();
        let mut any_renamed = false;
        for g in [TY, FN, CONST, MOD, MAC] {
            let r = self.refers_leaf(&name, g, parent, root);
            if std::env::var("RENAME_TRACE").is_ok_and(|t| t == name) {
                eprintln!("trace-leaf {} {name} g={g} refers={r} parent={parent:?} root={root:?}", self.file);
            }
            if !r {
                continue;
            }
            let n = if mask & g != 0 {
                any_renamed = true;
                self.newname(g, &name)
            } else {
                name.clone()
            };
            if !news.contains(&n) {
                news.push(n);
            }
        }
        if !any_renamed {
            if (mask & (TY | FN | CONST | MOD | MAC)) != 0 {
                self.sh.unresolved.insert(format!("{name}	use leaf"));
            }
            return;
        }
        // groups other than the renamed ones that exist under the same spelling keep it
        if single && news.len() > 1 {
            news.truncate(1);
        }
        let text = if news.len() == 1 { news[0].clone() } else if in_group { news.join(", ") } else { format!("{{{}}}", news.join(", ")) };
        if news.len() == 1 && news[0] == name {
            return;
        }
        let g = [TY, FN, CONST, MOD, MAC].into_iter().find(|&g| mask & g != 0).unwrap_or(FN);
        self.put(s, e, &name, text, g);
    }

    // ---- serde wire pins --------------------------------------------------------------------------------------------------

    fn indent_insert(&self, at: usize, attr: &str) -> String {
        let ls = self.src[..at].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let before = &self.src[ls..at];
        // keep the line ending of the surrounding text (about 570 files are CRLF, a few are mixed)
        let eol = if self.src[at..].find('\n').is_some_and(|p| self.src[at..at + p].ends_with('\r')) { "\r\n" } else { "\n" };
        if before.chars().all(|c| c == ' ' || c == '\t') { format!("{attr}{eol}{before}") } else { format!("{attr} ") }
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

    fn pin_container(&mut self, attrs: &[Attribute], ident: &Ident, at: usize) -> SerdeAttr {
        let ca = parse_serde(attrs);
        if !derives_serde(attrs) {
            return SerdeAttr { skip: true, ..ca };
        }
        let name = nm(ident);
        if self.lookup(TY, &name).is_some() && ca.rename_ser.is_none() && ca.rename_de.is_none() && !ca.transparent && !ca.delegate {
            let text = self.indent_insert(at, &Self::pin_text(&name, &name));
            self.edits.push(Edit { start: at, end: at, text });
            self.sh.pins.push(format!("type\t{}\t{name}\t-\t{}\t{name}\t{name}", self.file, self.newname(TY, &name)));
        }
        ca
    }

    // ---- attributes with identifiers inside strings -----------------------------------------------------------------------

    fn path_in_str(&mut self, l: &LitStr) {
        self.why = "path_in_str";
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
                        let new = self.newname(g, name);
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

/// The `use` items of a file with the innermost inline module each one is in.
struct UseFinder<'a>(Vec<(Option<String>, &'a ItemUse)>, Vec<String>);
impl<'a> Visit<'a> for UseFinder<'a> {
    fn visit_item_use(&mut self, i: &'a ItemUse) {
        self.0.push((self.1.last().cloned(), i));
    }
    fn visit_item_mod(&mut self, i: &'a ItemMod) {
        self.1.push(i.ident.to_string());
        visit::visit_item_mod(self, i);
        self.1.pop();
    }
}

impl<'ast, 's> Visit<'ast> for V<'s> {
    fn visit_file(&mut self, f: &'ast File) {
        if !self.apply {
            self.sh.mod_paths.insert((self.krate.clone(), self.mpath.join("::")));
        }
        let mut uf = UseFinder(Vec::new(), Vec::new());
        uf.visit_file(f);
        for (inline, u) in uf.0 {
            self.use_mod = inline;
            self.scan_use(&u.tree, None, u.leading_colon.is_some());
        }
        self.use_mod = None;
        visit::visit_file(self, f);
    }

    fn visit_ident(&mut self, id: &'ast Ident) {
        // identifiers no role handler claimed are not renamed; they are counted so that the report shows the classes that are missing
        let (s, _) = rg(id);
        if self.handled.contains(&s) || !self.apply {
            return;
        }
        let name = nm(id);
        if self.sh.d.contains_key(&name) {
            *self.sh.catchall.entry(name.clone()).or_default() += 1;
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
        self.rec(&i.sig.ident, FN, false, false);
        self.enter_fn(i, &i.sig, Some(&i.block));
        visit::visit_item_fn(self, i);
        self.leave_fn();
    }
    fn visit_impl_item_fn(&mut self, i: &'ast ImplItemFn) {
        self.def(&i.sig.ident, FN);
        self.rec(&i.sig.ident, FN, true, false);
        self.enter_fn(i, &i.sig, Some(&i.block));
        visit::visit_impl_item_fn(self, i);
        self.leave_fn();
    }
    fn visit_trait_item_fn(&mut self, i: &'ast TraitItemFn) {
        self.def(&i.sig.ident, FN);
        self.rec(&i.sig.ident, FN, true, false);
        self.enter_fn(i, &i.sig, i.default.as_ref());
        visit::visit_trait_item_fn(self, i);
        self.leave_fn();
    }
    fn visit_item_impl(&mut self, i: &'ast ItemImpl) {
        let mut ps = Vec::new();
        if let Type::Path(tp) = &*i.self_ty {
            if let Some(sg) = tp.path.segments.last() {
                ps.push(nm(&sg.ident));
            }
        }
        if let Some((_, tr, _)) = &i.trait_ {
            if let Some(sg) = tr.segments.last() {
                ps.push(nm(&sg.ident));
            }
        }
        let key = format!("impl:{}:{}", ps.first().cloned().unwrap_or_default(), if i.trait_.is_some() { ps.get(1).cloned().unwrap_or_default() } else { String::new() });
        if i.trait_.is_some() && !self.apply {
            if let (Some(t), Some(tr)) = (ps.first(), ps.get(1)) {
                self.sh.impl_traits.entry(t.clone()).or_default().insert(tr.clone());
            }
        }
        self.parents.push(ps);
        self.scopes.push(key);
        visit::visit_item_impl(self, i);
        self.scopes.pop();
        self.parents.pop();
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
        self.rec(&i.ident, CONST, false, false);
        self.with_init_locals(&i.expr, |v| visit::visit_item_const(v, i));
    }
    fn visit_item_static(&mut self, i: &'ast ItemStatic) {
        self.def(&i.ident, CONST);
        self.rec(&i.ident, CONST, false, false);
        self.with_init_locals(&i.expr, |v| visit::visit_item_static(v, i));
    }
    fn visit_impl_item_const(&mut self, i: &'ast ImplItemConst) {
        self.def(&i.ident, CONST);
        self.rec(&i.ident, CONST, true, false);
        visit::visit_impl_item_const(self, i);
    }
    fn visit_trait_item_const(&mut self, i: &'ast TraitItemConst) {
        self.def(&i.ident, CONST);
        self.rec(&i.ident, CONST, true, false);
        visit::visit_trait_item_const(self, i);
    }
    fn visit_item_type(&mut self, i: &'ast ItemType) {
        if !self.apply {
            if let Type::Path(tp) = &*i.ty {
                if let Some(sg) = tp.path.segments.last() {
                    self.sh.aliases.insert(nm(&i.ident), nm(&sg.ident));
                }
            }
        }
        self.def(&i.ident, TY);
        self.rec(&i.ident, TY, false, false);
        visit::visit_item_type(self, i);
    }
    fn visit_impl_item_type(&mut self, i: &'ast ImplItemType) {
        self.def(&i.ident, TY);
        self.rec(&i.ident, TY, true, false);
        visit::visit_impl_item_type(self, i);
    }
    fn visit_trait_item_type(&mut self, i: &'ast TraitItemType) {
        self.def(&i.ident, TY);
        self.rec(&i.ident, TY, true, false);
        visit::visit_trait_item_type(self, i);
    }
    fn visit_item_trait(&mut self, i: &'ast ItemTrait) {
        self.def(&i.ident, TY);
        self.rec(&i.ident, TY, false, false);
        self.parents.push(vec![nm(&i.ident)]);
        self.scopes.push(format!("trait:{}:{}", self.file, i.ident));
        visit::visit_item_trait(self, i);
        self.scopes.pop();
        self.parents.pop();
    }
    fn visit_item_union(&mut self, i: &'ast ItemUnion) {
        self.def(&i.ident, TY);
        self.rec(&i.ident, TY, false, false);
        visit::visit_item_union(self, i);
    }
    fn visit_item_struct(&mut self, i: &'ast ItemStruct) {
        if !self.apply {
            self.sh.impl_traits.entry(nm(&i.ident)).or_default().extend(derive_names(&i.attrs));
        }
        if !self.apply && self.sh.abbrev_on {
            if let Fields::Named(fnamed) = &i.fields {
                let wire = derives_serde(&i.attrs);
                for fl in &fnamed.named {
                    if let Some(id) = &fl.ident {
                        let e = self.sh.field_info.entry(nm(id)).or_insert((true, false));
                        e.0 &= matches!(fl.vis, Visibility::Inherited);
                        e.1 |= wire;
                    }
                }
            }
        }
        if !self.apply && !matches!(i.fields, Fields::Named(_)) {
            self.sh.ctor_names.insert(nm(&i.ident));
        }
        if self.apply {
            let at = if matches!(i.vis, Visibility::Inherited) { i.struct_token.span.byte_range().start } else { first_byte(&i.vis) };
            let ca = self.pin_container(&i.attrs, &i.ident, at);
            if !ca.skip || ca.rename_ser.is_some() {
                self.pin_named_fields(&i.fields, &i.ident.to_string(), ca.all_ser, ca.all_de);
            }
        }
        self.def(&i.ident, TY);
        self.rec(&i.ident, TY, false, false);
        self.scopes.push(format!("struct:{}:{}", self.file, i.ident));
        visit::visit_item_struct(self, i);
        self.scopes.pop();
    }
    fn visit_item_enum(&mut self, i: &'ast ItemEnum) {
        if !self.apply {
            self.sh.impl_traits.entry(nm(&i.ident)).or_default().extend(derive_names(&i.attrs));
        }
        if self.apply {
            let at = if matches!(i.vis, Visibility::Inherited) { i.enum_token.span.byte_range().start } else { first_byte(&i.vis) };
            let ca = self.pin_container(&i.attrs, &i.ident, at);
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
        self.rec(&i.ident, TY, false, false);
        self.parents.push(vec![nm(&i.ident)]);
        self.scopes.push(format!("enum:{}:{}", self.file, i.ident));
        visit::visit_item_enum(self, i);
        self.scopes.pop();
        self.parents.pop();
    }
    fn visit_variant(&mut self, v: &'ast Variant) {
        if !self.apply {
            self.sh.ctor_names.insert(nm(&v.ident));
        }
        self.def(&v.ident, TY);
        self.rec(&v.ident, TY, true, true);
        let key = format!("{}::{}", self.scopes.last().cloned().unwrap_or_default(), v.ident);
        self.scopes.push(key);
        visit::visit_variant(self, v);
        self.scopes.pop();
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
        self.rec(&i.ident, MOD, false, false);
        if i.content.is_some() {
            self.parents.push(vec![nm(&i.ident)]);
            self.mpath.push(nm(&i.ident));
            if !self.apply {
                self.sh.mod_paths.insert((self.krate.clone(), self.mpath.join("::")));
            }
            let key = format!("{}/{}", self.scopes.last().cloned().unwrap_or_default(), i.ident);
            self.scopes.push(key);
        }
        visit::visit_item_mod(self, i);
        if i.content.is_some() {
            self.scopes.pop();
            self.mpath.pop();
            self.parents.pop();
        }
    }
    fn visit_item_macro(&mut self, i: &'ast ItemMacro) {
        if let Some(id) = &i.ident {
            self.def(id, MAC);
            self.rec(id, MAC, false, false);
            if !self.apply {
                let marms: Vec<MArm> = macro_arms(i.mac.tokens.clone())
                    .into_iter()
                    .map(|(matcher, trans)| {
                        let mut groups = HashMap::new();
                        transcriber_item_groups(trans.stream(), &mut groups);
                        MArm { pat: parse_matcher(matcher.stream()), groups }
                    })
                    .collect();
                if !marms.is_empty() {
                    self.sh.macro_arms.insert(id.to_string(), marms);
                }
                let mut loose: Vec<u8> = Vec::new();
                for (matcher, trans) in macro_arms(i.mac.tokens.clone()) {
                    let (mut kinds, mut groups) = (HashMap::new(), HashMap::new());
                    matcher_kinds(matcher.stream(), &mut kinds);
                    transcriber_groups(trans.stream(), &mut groups);
                    for (x, k) in &kinds {
                        if k == "ident" {
                            if let Some(&g) = groups.get(x) {
                                if !loose.contains(&g) {
                                    loose.push(g);
                                }
                            }
                        }
                    }
                }
                if !loose.is_empty() {
                    self.sh.macro_loose.insert(id.to_string(), loose);
                }
            }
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
        self.use_tree(&i.tree, None, None, i.leading_colon.is_some());
    }
    fn visit_pat_ident(&mut self, p: &'ast PatIdent) {
        let name = nm(&p.ident);
        let (st, _) = rg(&p.ident);
        let lower = name.starts_with(|c: char| c.is_lowercase() || c == '_');
        let always_binding = p.mutability.is_some() || p.by_ref.is_some() || p.subpat.is_some();
        if !self.apply {
            if lower && !self.sh.const_pat_at.get(&self.file).is_some_and(|v| v.contains(&st)) {
                self.def(&p.ident, VAR);
            } else {
                self.mark(&p.ident);
            }
        } else if self.sh.var_at.get(&self.file).is_some_and(|v| v.contains(&st)) {
            self.use_(&p.ident, &[VAR], false);
        } else if self.sh.const_pat_at.get(&self.file).is_some_and(|v| v.contains(&st)) {
            self.use_(&p.ident, &[CONST], false);
        } else if lower && !always_binding && !names::is_snake(&name) && self.sh.ctor_names.contains(&name) {
            // a lower case enum variant or unit struct used as a pattern (`authTypeSigned | authTypePresigned =>`), not a binding
            self.use_(&p.ident, &[TY, CONST], true);
        } else if lower {
            // a lower case pattern identifier is a binding; renamed as a variable when some binding of that spelling is
            self.use_(&p.ident, &[VAR], false);
        } else {
            self.use_(&p.ident, &[CONST, TY], true);
        }
        visit::visit_pat_ident(self, p);
    }
    fn visit_field_pat(&mut self, f: &'ast FieldPat) {
        if let Member::Named(id) = &f.member {
            if f.colon_token.is_none() {
                // shorthand `Foo { name }`: field name and binding in one token
                if !self.apply {
                    let n = nm(id);
                    if !names::is_snake(&n) {
                        // the binding is a variable of that spelling too (rustc reports only the field)
                        *self.sh.d.entry(n.clone()).or_default() |= VAR;
                        let scope = self.scopes.last().cloned().unwrap_or_default();
                        self.sh.scoped.push((VAR, scope, n));
                    }
                }
                let mods_from = match &*f.pat {
                    Pat::Ident(pi) if pi.by_ref.is_some() || pi.mutability.is_some() => Some(first_byte(&*f.pat)),
                    _ => None,
                };
                self.shorthand(id, true, mods_from);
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
                self.shorthand(id, false, None);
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
        self.use_(&e.method, &[FN], false);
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
            self.use_(id, &[FIELD], false);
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
        self.macro_item_args(&name, m);
        let was_json = std::mem::replace(&mut self.in_json, name == "json");
        let res = self.visit_macro_args(&name, m);
        self.in_json = was_json;
        return res;
    }
}

impl<'s> V<'s> {
    fn visit_macro_args(&mut self, name: &str, m: &Macro) {
        let name = name.to_string();
        if name == "macro_rules" {
            let was = std::mem::replace(&mut self.fmt_ctx, true);
            let arms = macro_arms(m.tokens.clone());
            if arms.is_empty() {
                self.fb(m.tokens.clone());
            }
            for (matcher, trans) in arms {
                let mut kinds = HashMap::new();
                matcher_kinds(matcher.stream(), &mut kinds);
                self.fb(matcher.stream());
                let ts = placeholder_stream(trans.stream(), &kinds);
                if let Ok(file) = syn::parse2::<File>(ts.clone()) {
                    syn::visit::Visit::visit_file(self, &file);
                } else if let Ok(stmts) = Block::parse_within.parse2(ts) {
                    self.enter_stmts(&stmts, trans.span().byte_range().start);
                    for st in &stmts {
                        syn::visit::Visit::visit_stmt(self, st);
                    }
                    self.leave_fn();
                } else {
                    self.sh.notes.insert(format!("{}: macro_rules arm not parseable, token fallback", self.file));
                    self.fb(trans.stream());
                }
            }
            self.fmt_ctx = was;
            return;
        }
        let parsed = Punctuated::<Expr, Token![,]>::parse_terminated.parse2(m.tokens.clone());
        if let Ok(args) = parsed {
            let fi = fmt_index(&name);
            let outside_fn = self.locals.is_empty();
            if outside_fn {
                struct P(HashSet<String>);
                impl<'a> Visit<'a> for P {
                    fn visit_pat_ident(&mut self, p: &'a PatIdent) {
                        self.0.insert(nm(&p.ident));
                        visit::visit_pat_ident(self, p);
                    }
                    fn visit_item_fn(&mut self, _: &'a ItemFn) {}
                }
                let mut pc = P(HashSet::new());
                for e in &args {
                    pc.visit_expr(e);
                }
                self.locals.push(pc.0);
                self.scopes.push(format!("fn:{}:{}", self.file, m.path.segments.first().map(|sg| sg.ident.span().byte_range().start).unwrap_or(0)));
            }
            for (i, e) in args.iter().enumerate() {
                if let Expr::Lit(ExprLit { lit: Lit::Str(l), .. }) = e {
                    if fi.is_some_and(|f| i >= f) || (fi.is_none() && l.value().contains('{')) {
                        self.fmt_lit(l, &[VAR, CONST]);
                    }
                } else {
                    self.visit_expr(e);
                }
            }
            if outside_fn {
                self.leave_fn();
            }
        } else {
            let was = std::mem::replace(&mut self.fmt_ctx, fmt_index(&name).is_some() || !name.starts_with("stringify"));
            self.fb(m.tokens.clone());
            self.fmt_ctx = was;
        }
    }

    /// Arguments of an invocation that name items the macro defines (`str_newtype!(Action)` -> `struct Action`), fields it sets
    /// (`api_err.$field`) or types it uses (`$t:ty`).
    fn macro_item_args(&mut self, name: &str, m: &Macro) {
        let Some(arms) = self.sh.macro_arms.get(name).cloned() else { return };
        let toks: Vec<TokenTree> = m.tokens.clone().into_iter().collect();
        for arm in &arms {
            let mut pos = 0;
            let mut binds = Vec::new();
            if !match_seq(&arm.pat, &toks, &mut pos, None, &mut binds) || pos != toks.len() {
                continue;
            }
            for (x, k, ts) in binds {
                match k.as_str() {
                    "ident" => {
                        let (Some(&g), Some(TokenTree::Ident(id))) = (arm.groups.get(&x), ts.first()) else { continue };
                        if g == TY && !self.apply {
                            self.sh.ctor_names.insert(nm(id));
                        }
                        // the group is a guess from the transcriber: only the oracle (rustc) says what is non conforming, so the
                        // collect pass records the item for the resolution tables but does not mark the name
                        if self.apply {
                            self.def(id, g);
                        } else {
                            self.mark(id);
                            if g != FIELD {
                                let scope = self.scopes.last().cloned().unwrap_or_default();
                                self.sh.scoped.push((g, scope, nm(id)));
                            }
                        }
                        if g != FIELD {
                            self.rec(id, g, false, false);
                        }
                    }
                    "ty" => {
                        let tstream: TokenStream = ts.into_iter().collect();
                        if let Ok(ty) = syn::parse2::<Type>(tstream) {
                            syn::visit::Visit::visit_type(self, &ty);
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        self.sh.notes.insert(format!("{}: invocation of macro {name}! does not match any arm (arguments left to the generic rules)", self.file));
    }

    fn shorthand(&mut self, id: &Ident, pattern: bool, mods_from: Option<usize>) {
        self.why = "shorthand";
        let name = nm(id);
        let (s, e) = rg(id);
        if !self.handled.insert(s) || !self.apply {
            return;
        }
        let field = self.lookup(FIELD, &name);
        // the value is a binding (or, in a const context, an upper case constant)
        let local = if self.is_local_const(&name) { self.lookup(CONST, &name) } else if self.is_local(&name) || name.starts_with(|c: char| c.is_lowercase() || c == '_') { self.lookup(VAR, &name) } else { self.lookup(CONST, &name).or_else(|| self.lookup(VAR, &name)) };
        // a binding introduced by the pattern keeps its own conformity: `Foo { subSystem }` binds a variable `subSystem` too
        let local = match local {
            None if pattern && !names::is_snake(&name) => Some(names::snake(&name)),
            l => l,
        };
        // `Foo { mut name }`: the modifiers move behind the colon (`field: mut local`)
        let mods = mods_from.filter(|&m| m < s).map(|m| self.src[m..s].trim().to_string()).unwrap_or_default();
        let with_mods = |x: &str, l: &str| if mods.is_empty() { format!("{x}: {l}") } else { format!("{x}: {mods} {l}") };
        let start = if mods.is_empty() { s } else { mods_from.unwrap_or(s) };
        let mut put2 = |me: &mut Self, text: String, g: u8| {
            // the span check of `put` compares the identifier: widen the edit by hand when modifiers are involved
            if start == s {
                me.put(s, e, &name, text, g);
            } else {
                *me.sh.stats.entry((g, name.clone())).or_default() += 1;
                me.edits.push(Edit { start, end: e, text });
            }
        };
        match (field, local) {
            (Some(f), Some(l)) if f == l => put2(self, if mods.is_empty() { f } else { format!("{mods} {f}") }, FIELD),
            (Some(f), Some(l)) => put2(self, with_mods(&f, &l), FIELD),
            (Some(f), None) if f != name => put2(self, with_mods(&f, &name), FIELD),
            (None, Some(l)) if l != name => put2(self, with_mods(&name, &l), VAR),
            (Some(_), None) | (None, Some(_)) => {}
            (None, None) => {}
        }
    }
}

/// Spacing is only needed to tell `::` from `:` and is carried by the punctuation tokens themselves.
#[allow(dead_code)]
fn _spacing(_: Spacing) {}


/// Method names a type gets from implementing (or deriving) a std / tokio trait, including the extension trait methods that
/// every implementor has (`AsyncRead` -> `read`, `read_exact` ...). A reference style inherent method that is renamed onto
/// one of them would shadow it silently, because inherent methods win the method lookup.
pub fn ext_trait_methods(tr: &str) -> &'static [&'static str] {
    match tr {
        "Read" => &["read", "read_exact", "read_to_end", "read_to_string", "read_vectored", "bytes", "chain", "take", "by_ref"],
        "Write" => &["write", "write_all", "write_vectored", "flush", "write_fmt", "by_ref"],
        "AsyncRead" => &["read", "read_exact", "read_to_end", "read_to_string", "read_buf", "take", "chain", "poll_read"],
        "AsyncWrite" => &["write", "write_all", "write_buf", "flush", "shutdown", "poll_write", "poll_flush", "poll_shutdown"],
        "AsyncBufRead" | "BufRead" => &["lines", "split", "fill_buf", "consume", "read_line", "read_until"],
        "Seek" | "AsyncSeek" => &["seek", "rewind", "stream_position"],
        "Iterator" | "Stream" => &["next", "map", "filter", "take", "skip", "count", "last", "zip", "rev", "sum", "min", "max", "fold", "find", "any", "all", "collect", "for_each", "enumerate", "peekable", "chain", "cloned", "copied", "size_hint", "nth"],
        "Display" | "Debug" | "LowerHex" | "UpperHex" | "Binary" => &["fmt"],
        "Clone" => &["clone", "clone_from"],
        "Default" => &["default"],
        "PartialEq" => &["eq", "ne"],
        "PartialOrd" | "Ord" => &["cmp", "partial_cmp", "max", "min", "clamp", "lt", "le", "gt", "ge"],
        "Hash" => &["hash"],
        "Drop" => &["drop"],
        "Error" => &["source", "description", "cause"],
        // a type that derefs to a collection or a string: an inherent method of one of their names hides the target's method
        "Deref" => &[
            "deref", "get", "get_mut", "insert", "remove", "contains_key", "contains", "len", "is_empty", "iter", "iter_mut", "keys", "values", "entry", "clear", "push", "pop",
            "first", "last", "join", "split", "trim", "starts_with", "ends_with", "find", "replace", "to_lowercase", "to_uppercase", "as_str", "chars", "bytes", "lines", "extend",
            "retain", "drain", "truncate", "sort", "dedup", "reverse", "swap", "take", "map",
        ],
        "DerefMut" => &["deref_mut"],
        "AsRef" => &["as_ref"],
        "AsMut" => &["as_mut"],
        "Borrow" => &["borrow"],
        "FromStr" => &["from_str"],
        "Extend" => &["extend"],
        "IntoIterator" => &["into_iter"],
        "ToString" => &["to_string"],
        "Datelike" => &["year", "month", "month0", "day", "day0", "ordinal", "ordinal0", "weekday", "iso_week", "with_year", "with_month", "with_day", "with_ordinal", "num_days_from_ce", "year_ce"],
        "Timelike" => &["hour", "minute", "second", "nanosecond", "hour12", "with_hour", "with_minute", "with_second", "with_nanosecond", "num_seconds_from_midnight"],
        "Future" | "IntoFuture" => &["poll", "into_future"],
        "Add" => &["add"],
        "Sub" => &["sub"],
        "Mul" => &["mul"],
        "Div" => &["div"],
        "Neg" => &["neg"],
        "Not" => &["not"],
        "Index" => &["index"],
        "IndexMut" => &["index_mut"],
        _ => &[],
    }
}


/// One element of a macro matcher.
#[derive(Clone, Debug)]
pub enum MTok {
    Lit(String),
    Frag(String, String),
    Rep(Vec<MTok>, Option<String>),
    Group(Delimiter, Vec<MTok>),
}

#[derive(Clone, Debug)]
pub struct MArm {
    pub pat: Vec<MTok>,
    /// fragment name -> group of the item it names (`struct $x` -> TY, `fn $x` -> FN, `.$x` -> FIELD, ...)
    pub groups: HashMap<String, u8>,
}

fn tt_text(t: &TokenTree) -> Option<String> {
    match t {
        TokenTree::Group(_) => None,
        t => Some(t.to_string()),
    }
}

pub fn parse_matcher(ts: TokenStream) -> Vec<MTok> {
    let toks: Vec<TokenTree> = ts.into_iter().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < toks.len() {
        match &toks[i] {
            TokenTree::Punct(d) if d.as_char() == '$' => match (toks.get(i + 1), toks.get(i + 2), toks.get(i + 3)) {
                (Some(TokenTree::Ident(x)), Some(TokenTree::Punct(c)), Some(TokenTree::Ident(k))) if c.as_char() == ':' => {
                    out.push(MTok::Frag(x.to_string(), k.to_string()));
                    i += 4;
                }
                (Some(TokenTree::Group(g)), _, _) if g.delimiter() == Delimiter::Parenthesis => {
                    let inner = parse_matcher(g.stream());
                    i += 2;
                    let mut sep = None;
                    match toks.get(i) {
                        Some(TokenTree::Punct(p)) if matches!(p.as_char(), '*' | '+' | '?') => i += 1,
                        Some(t) => {
                            sep = tt_text(t);
                            i += 2;
                        }
                        None => {}
                    }
                    out.push(MTok::Rep(inner, sep));
                }
                _ => {
                    out.push(MTok::Lit("$".into()));
                    i += 1;
                }
            },
            TokenTree::Group(g) => {
                out.push(MTok::Group(g.delimiter(), parse_matcher(g.stream())));
                i += 1;
            }
            t => {
                out.push(MTok::Lit(t.to_string()));
                i += 1;
            }
        }
    }
    out
}

/// Group of the item that `$x` names in a transcriber, extended with `.$x` -> field.
pub fn transcriber_item_groups(ts: TokenStream, out: &mut HashMap<String, u8>) {
    transcriber_groups(ts.clone(), out);
    fn scan(ts: TokenStream, out: &mut HashMap<String, u8>) {
        let toks: Vec<TokenTree> = ts.into_iter().collect();
        for (i, t) in toks.iter().enumerate() {
            match t {
                TokenTree::Group(g) => scan(g.stream(), out),
                TokenTree::Punct(dot) if dot.as_char() == '.' => {
                    if let (Some(TokenTree::Punct(d)), Some(TokenTree::Ident(x))) = (toks.get(i + 1), toks.get(i + 2)) {
                        if d.as_char() == '$' {
                            let call = matches!(toks.get(i + 3), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis);
                            out.entry(x.to_string()).or_insert(if call { FN } else { FIELD });
                        }
                    }
                }
                _ => {}
            }
        }
    }
    scan(ts, out);
}

/// Match invocation tokens against a matcher; the bindings are (fragment name, kind, tokens).
pub fn match_seq(pat: &[MTok], toks: &[TokenTree], pos: &mut usize, follow: Option<&str>, binds: &mut Vec<(String, String, Vec<TokenTree>)>) -> bool {
    for (i, el) in pat.iter().enumerate() {
        let next_lit: Option<String> = match pat.get(i + 1) {
            Some(MTok::Lit(t)) => Some(t.clone()),
            Some(_) => None,
            None => follow.map(str::to_string),
        };
        match el {
            MTok::Lit(t) => {
                if toks.get(*pos).and_then(tt_text).as_deref() == Some(t.as_str()) {
                    *pos += 1;
                } else {
                    return false;
                }
            }
            MTok::Group(d, inner) => match toks.get(*pos) {
                Some(TokenTree::Group(g)) if g.delimiter() == *d => {
                    let sub: Vec<TokenTree> = g.stream().into_iter().collect();
                    let mut p2 = 0;
                    if !match_seq(inner, &sub, &mut p2, None, binds) || p2 != sub.len() {
                        return false;
                    }
                    *pos += 1;
                }
                _ => return false,
            },
            MTok::Frag(x, k) => match k.as_str() {
                "ident" => match toks.get(*pos) {
                    Some(t @ TokenTree::Ident(_)) => {
                        binds.push((x.clone(), k.clone(), vec![t.clone()]));
                        *pos += 1;
                    }
                    _ => return false,
                },
                "tt" | "lifetime" | "literal" | "block" => {
                    let n = if k == "lifetime" || (k == "literal" && matches!(toks.get(*pos), Some(TokenTree::Punct(p)) if p.as_char() == '-')) { 2 } else { 1 };
                    if *pos + n > toks.len() {
                        return false;
                    }
                    binds.push((x.clone(), k.clone(), toks[*pos..*pos + n].to_vec()));
                    *pos += n;
                }
                "vis" => {
                    let mut n = 0;
                    if matches!(toks.get(*pos), Some(TokenTree::Ident(i)) if i == "pub") {
                        n = 1;
                        if matches!(toks.get(*pos + 1), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis) {
                            n = 2;
                        }
                    }
                    *pos += n;
                }
                _ => {
                    // ty, expr, path, pat, stmt, item, meta: up to the next literal of the matcher at the top level
                    let start = *pos;
                    let mut depth = 0i32;
                    let angle = matches!(k.as_str(), "ty" | "path");
                    while let Some(t) = toks.get(*pos) {
                        let txt = tt_text(t);
                        if depth == 0 && *pos > start {
                            if let (Some(n), Some(tx)) = (&next_lit, &txt) {
                                if n == tx {
                                    break;
                                }
                            }
                        }
                        if angle {
                            match txt.as_deref() {
                                Some("<") => depth += 1,
                                Some(">") if depth > 0 && !matches!(toks.get(*pos - 1), Some(TokenTree::Punct(p)) if p.as_char() == '-' || p.as_char() == '=') => depth -= 1,
                                _ => {}
                            }
                        }
                        *pos += 1;
                    }
                    if *pos == start {
                        return false;
                    }
                    binds.push((x.clone(), k.clone(), toks[start..*pos].to_vec()));
                }
            },
            MTok::Rep(inner, sep) => {
                let inner_follow: Option<String> = sep.clone().or(next_lit.clone());
                loop {
                    let mut p2 = *pos;
                    let mut b2 = Vec::new();
                    if *pos >= toks.len() || !match_seq(inner, toks, &mut p2, inner_follow.as_deref(), &mut b2) || p2 == *pos {
                        break;
                    }
                    binds.extend(b2);
                    *pos = p2;
                    match sep {
                        Some(sp) => {
                            if toks.get(*pos).and_then(tt_text).as_deref() == Some(sp.as_str()) {
                                *pos += 1;
                            } else {
                                break;
                            }
                        }
                        None => {}
                    }
                }
            }
        }
    }
    true
}
