// splitter: mechanically split an oversized Rust module file into a directory of small parts.
// Only needs valid syntax (syn), not type-checking. See usage in main().
use proc_macro2::{LineColumn, TokenStream, TokenTree};
use quote::ToTokens;
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use syn::{AttrStyle, Attribute, Fields, ImplItem, Item, UseTree, Visibility};

type R<T> = Result<T, String>;
type Edit = (usize, usize, String);

// ---------------------------------------------------------------- source positions

struct Ctx<'a> {
    src: &'a str,
    starts: Vec<usize>,
}

impl<'a> Ctx<'a> {
    fn new(source: &'a str) -> Self {
        let mut starts = vec![0];
        for (i, b) in source.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        Ctx { src: source, starts }
    }
    fn off(&self, lc: LineColumn) -> usize {
        let ls = self.starts[lc.line - 1];
        match self.src[ls..].char_indices().nth(lc.column) {
            Some((b, _)) => ls + b,
            None => self.src.len(),
        }
    }
    /// byte range of a token stream in the original source
    fn range(&self, ts: TokenStream) -> (usize, usize) {
        let trees: Vec<TokenTree> = ts.into_iter().collect();
        let first = trees.first().expect("empty item");
        let last = trees.last().unwrap();
        let s = self.off(first.span().start());
        let e = match last {
            TokenTree::Group(g) => self.off(g.span_close().end()),
            t => self.off(t.span().end()),
        };
        (s, e)
    }
    fn pos_after_attrs(&self, ts: TokenStream, attributes: &[Attribute]) -> usize {
        let n = attributes.iter().filter(|a| matches!(a.style, AttrStyle::Outer)).count() * 2;
        let t = ts.into_iter().nth(n).expect("no token after attrs");
        self.off(t.span().start())
    }

    // ------------------------------------------------------------ edits
    fn vis_edit(&self, vis: &Visibility, ts: TokenStream, attributes: &[Attribute], ed: &mut Vec<Edit>) {
        match vis {
            Visibility::Inherited => {
                let p = self.pos_after_attrs(ts, attributes);
                ed.push((p, p, "pub(super) ".into()));
            }
            Visibility::Restricted(r) => {
                let (s, e) = self.range(r.path.to_token_stream());
                let first = r.path.segments.first().map(|x| x.ident.to_string()).unwrap_or_default();
                if r.in_token.is_none() {
                    if r.path.is_ident("super") {
                        ed.push((s, e, "in super::super".into()));
                    } else if r.path.is_ident("self") {
                        ed.push((s, e, "super".into()));
                    }
                } else if first == "super" {
                    ed.push((s, s, "super::".into()));
                }
            }
            Visibility::Public(_) => {}
        }
    }
    fn fields_edits(&self, f: &Fields, ed: &mut Vec<Edit>) {
        for fl in f.iter() {
            self.vis_edit(&fl.vis, fl.to_token_stream(), &fl.attrs, ed);
        }
    }
    fn item_edits(&self, it: &Item, ed: &mut Vec<Edit>) {
        macro_rules! v {
            ($i:expr) => {
                self.vis_edit(&$i.vis, $i.to_token_stream(), &$i.attrs, ed)
            };
        }
        match it {
            Item::Fn(i) => v!(i),
            Item::Struct(i) => {
                v!(i);
                self.fields_edits(&i.fields, ed);
            }
            Item::Union(i) => {
                v!(i);
                for fl in i.fields.named.iter() {
                    self.vis_edit(&fl.vis, fl.to_token_stream(), &fl.attrs, ed);
                }
            }
            Item::Enum(i) => v!(i),
            Item::Const(i) => {
                if i.ident != "_" {
                    v!(i)
                }
            }
            Item::Static(i) => v!(i),
            Item::Type(i) => v!(i),
            Item::Trait(i) => v!(i),
            Item::TraitAlias(i) => v!(i),
            Item::Mod(i) => {
                if i.content.is_some() {
                    v!(i)
                }
            }
            Item::Impl(im) if im.trait_.is_none() => {
                for m in &im.items {
                    match m {
                        ImplItem::Fn(f) => self.vis_edit(&f.vis, f.to_token_stream(), &f.attrs, ed),
                        ImplItem::Const(f) => self.vis_edit(&f.vis, f.to_token_stream(), &f.attrs, ed),
                        ImplItem::Type(f) => self.vis_edit(&f.vis, f.to_token_stream(), &f.attrs, ed),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    fn use_edits(&self, t: &UseTree, ed: &mut Vec<Edit>) {
        match t {
            UseTree::Path(p) => {
                let s = self.off(p.ident.span().start());
                let e = self.off(p.ident.span().end());
                if p.ident == "super" {
                    ed.push((s, s, "super::".into()));
                } else if p.ident == "self" {
                    ed.push((s, e, "super".into()));
                }
            }
            UseTree::Group(g) => {
                for i in &g.items {
                    self.use_edits(i, ed);
                }
            }
            _ => {}
        }
    }
}

/// text of src[range] with (sorted) edits applied
fn apply(source: &str, range: (usize, usize), edits: &[Edit]) -> String {
    let (a, b) = range;
    let lo = edits.partition_point(|e| e.0 < a);
    let mut out = String::new();
    let mut p = a;
    for e in &edits[lo..] {
        if e.0 >= b {
            break;
        }
        out.push_str(&source[p..e.0]);
        out.push_str(&e.2);
        p = e.1;
    }
    out.push_str(&source[p..b]);
    out
}

fn cut_after(source: &str, e: usize) -> usize {
    let rest = &source[e..];
    let nl = rest.find('\n');
    let line = nl.map_or(rest, |i| &rest[..i]);
    let t = line.trim();
    if t.is_empty() || t.starts_with("//") {
        nl.map_or(source.len(), |i| e + i + 1)
    } else {
        e
    }
}

struct Info {
    chunk_start: usize,
    start: usize,
    end: usize,
    cut: usize,
}

fn mk_infos(source: &str, ranges: &[(usize, usize)], region_start: usize, region_end: usize) -> Vec<Info> {
    let mut v = Vec::new();
    let mut previous = region_start;
    for (i, &(s, e)) in ranges.iter().enumerate() {
        let cut = if i + 1 == ranges.len() { region_end } else { cut_after(source, e) };
        v.push(Info { chunk_start: previous, start: s, end: e, cut });
        previous = cut;
    }
    v
}

// ---------------------------------------------------------------- naming

fn snake(text: &str) -> String {
    let cs: Vec<char> = text.trim_start_matches("r#").chars().collect();
    let mut o = String::new();
    for (i, &c) in cs.iter().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0
                && (cs[i - 1].is_ascii_lowercase()
                    || cs[i - 1].is_ascii_digit()
                    || (cs[i - 1].is_ascii_uppercase() && cs.get(i + 1).map_or(false, |n| n.is_ascii_lowercase())))
            {
                o.push('_');
            }
            o.push(c.to_ascii_lowercase());
        } else if c.is_ascii_alphanumeric() {
            o.push(c);
        } else {
            o.push('_');
        }
    }
    while o.contains("__") {
        o = o.replace("__", "_");
    }
    let o = o.trim_matches('_').to_string();
    let o: String = o.chars().take(40).collect();
    if o.is_empty() { "x".into() } else { o }
}

fn ts_str(t: &impl ToTokens) -> String {
    t.to_token_stream().to_string().replace(' ', "")
}

/// (kind, ident, file-name base)
fn item_name(it: &Item) -> (&'static str, String, String) {
    let id = |i: &syn::Ident| i.to_string().trim_start_matches("r#").to_string();
    match it {
        Item::Fn(i) => ("fn", id(&i.sig.ident), id(&i.sig.ident)),
        Item::Struct(i) => ("struct", id(&i.ident), id(&i.ident)),
        Item::Enum(i) => ("enum", id(&i.ident), id(&i.ident)),
        Item::Union(i) => ("union", id(&i.ident), id(&i.ident)),
        Item::Const(i) => ("const", id(&i.ident), id(&i.ident)),
        Item::Static(i) => ("static", id(&i.ident), id(&i.ident)),
        Item::Type(i) => ("type", id(&i.ident), id(&i.ident)),
        Item::Trait(i) => ("trait", id(&i.ident), id(&i.ident)),
        Item::TraitAlias(i) => ("trait_alias", id(&i.ident), id(&i.ident)),
        Item::Mod(i) => ("mod", id(&i.ident), id(&i.ident)),
        Item::ExternCrate(i) => ("extern_crate", id(&i.ident), id(&i.ident)),
        Item::Macro(i) => match &i.ident {
            Some(n) => ("macro_rules", id(n), format!("macro_{}", id(n))),
            None => ("macro", ts_str(&i.mac.path), ts_str(&i.mac.path)),
        },
        Item::Impl(i) => {
            let ty = ts_str(&i.self_ty);
            let base = match &*i.self_ty {
                syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(),
                _ => "ty".into(),
            };
            match &i.trait_ {
                Some((p, _)) => (
                    "impl",
                    format!("{}{} for {}", if i.modifiers.polarity.is_some() { "!" } else { "" }, ts_str(p), ty),
                    format!("impl_{}_{}", p.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(), base),
                ),
                None => ("impl", ty, format!("impl_{}", base)),
            }
        }
        Item::ForeignMod(i) => ("extern", ts_str(&i.abi), "extern".into()),
        Item::Use(_) => ("use", String::new(), "use".into()),
        _ => ("other", String::new(), "other".into()),
    }
}

fn member_name(m: &ImplItem) -> String {
    match m {
        ImplItem::Fn(f) => format!("fn:{}", f.sig.ident),
        ImplItem::Const(f) => format!("const:{}", f.ident),
        ImplItem::Type(f) => format!("type:{}", f.ident),
        ImplItem::Macro(f) => format!("macro:{}", ts_str(&f.mac.path)),
        _ => "other".into(),
    }
}

fn lines(text: &str) -> usize {
    text.matches('\n').count() + if text.ends_with('\n') || text.is_empty() { 0 } else { 1 }
}
fn nl(mut text: String) -> String {
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}

// ---------------------------------------------------------------- plan

struct Unit {
    text: String,
    fname: String,
    label: String,
    is_macro: bool,
}

struct PartOut {
    fname: String,
    body: String,
    labels: Vec<String>,
    is_macro: bool,
}

struct Plan {
    orig: String,
    top: String,
    header: String,
    extras: String,
    parts: Vec<PartOut>,
    use_ranges: Vec<(usize, usize)>,
    warns: Vec<String>,
}

fn scan_super(ts: TokenStream, out: &mut Vec<usize>) {
    let v: Vec<TokenTree> = ts.into_iter().collect();
    for (i, t) in v.iter().enumerate() {
        match t {
            TokenTree::Group(g) => scan_super(g.stream(), out),
            TokenTree::Ident(id) if id == "super" || id == "self" => {
                let p = |k: usize| matches!(v.get(k), Some(TokenTree::Punct(p)) if p.as_char() == ':');
                if p(i + 1) && p(i + 2) {
                    out.push(id.span().start().line);
                }
            }
            _ => {}
        }
    }
}

fn build(source: &str, orig: &str, max_lines: usize) -> R<Plan> {
    let file = syn::parse_file(source).map_err(|e| format!("parse error: {e}"))?;
    let ctx = Ctx::new(source);
    let top_end = match file.attrs.last() {
        Some(a) => cut_after(source, ctx.range(a.to_token_stream()).1),
        None => 0,
    };
    let top = source[..top_end].to_string();
    let ranges: Vec<_> = file.items.iter().map(|i| ctx.range(i.to_token_stream())).collect();
    let infos = mk_infos(source, &ranges, top_end, source.len());

    let mut edits: Vec<Edit> = Vec::new();
    for it in &file.items {
        ctx.item_edits(it, &mut edits);
    }
    edits.sort_by_key(|e| e.0);

    // pass 1: header uses
    let mut uses: Vec<String> = Vec::new();
    let mut use_ranges = Vec::new();
    for (it, inf) in file.items.iter().zip(&infos) {
        if let Item::Use(u) = it {
            if matches!(u.vis, Visibility::Inherited) {
                let mut ed = Vec::new();
                ctx.use_edits(&u.tree, &mut ed);
                ed.sort_by_key(|e| e.0);
                let t = nl(apply(source, (inf.start, inf.end), &ed));
                if !uses.contains(&t) {
                    uses.push(t);
                }
                use_ranges.push((inf.start, inf.end));
            }
        }
    }
    let header = format!("// @generated by tools/splitter from {orig}.rs\n{}use super::*;\n\n", uses.concat());
    let hl = lines(&header);
    let budget = std::cmp::max(max_lines.saturating_sub(hl), max_lines / 2);

    // pass 2: chunks
    let mut units: Vec<Unit> = Vec::new();
    let mut extras = String::new();
    let mut pending = String::new();
    let mut warns = Vec::new();
    let mut super_hits: Vec<usize> = Vec::new();
    let mut macro_inv = 0;
    for (it, inf) in file.items.iter().zip(&infos) {
        if let Item::Use(_) = it {
            let is_hdr = use_ranges.contains(&(inf.start, inf.end));
            if is_hdr {
                pending.push_str(&source[inf.chunk_start..inf.start]);
                pending.push_str(&source[inf.end..inf.cut]);
                if pending.trim().is_empty() {
                    pending.clear();
                }
            } else {
                extras.push_str(&nl(format!("{}{}", std::mem::take(&mut pending), &source[inf.chunk_start..inf.cut])));
            }
            continue;
        }
        if let Item::Mod(m) = it {
            if m.content.is_none() {
                extras.push_str(&nl(format!("{}{}", std::mem::take(&mut pending), &source[inf.chunk_start..inf.cut])));
                continue;
            }
        }
        scan_super(it.to_token_stream(), &mut super_hits);
        let (kind, ident, fbase) = item_name(it);
        let is_macro = kind == "macro_rules";
        if kind == "macro" {
            macro_inv += 1;
        }
        let label = format!("{kind} {ident}");
        let pend = std::mem::take(&mut pending);
        let text = nl(format!("{}{}", pend, apply(source, (inf.chunk_start, inf.cut), &edits)));

        let mut split_done = false;
        if let Item::Impl(im) = it {
            if im.trait_.is_none() && !im.items.is_empty() && lines(&text) > budget {
                let open = ctx.off(im.brace_token.span.open().end());
                let close = ctx.off(im.brace_token.span.close().start());
                let rs = cut_after(source, open);
                let ls = source[..close].rfind('\n').map_or(0, |i| i + 1);
                let re = if source[ls..close].trim().is_empty() { ls } else { close };
                if rs <= re {
                    let mr: Vec<_> = im.items.iter().map(|m| ctx.range(m.to_token_stream())).collect();
                    let mi = mk_infos(source, &mr, rs, re);
                    let first_hdr = nl(format!("{}{}", pend, &source[inf.chunk_start..rs]));
                    let rest_hdr = nl(source[inf.start..rs].to_string());
                    let mut groups: Vec<(Vec<String>, String)> = Vec::new(); // (member names, text)
                    let hb = std::cmp::max(budget.saturating_sub(lines(&rest_hdr) + 1), 10);
                    let mut current = (Vec::new(), String::new());
                    for (m, x) in im.items.iter().zip(&mi) {
                        let t = nl(apply(source, (x.chunk_start, x.cut), &edits));
                        if !current.1.is_empty() && lines(&current.1) + lines(&t) > hb {
                            groups.push(std::mem::take(&mut current));
                        }
                        current.0.push(member_name(m));
                        current.1.push_str(&t);
                    }
                    if !current.1.is_empty() {
                        groups.push(current);
                    }
                    let n = groups.len();
                    for (k, (names, body)) in groups.into_iter().enumerate() {
                        let h = if k == 0 { &first_hdr } else { &rest_hdr };
                        units.push(Unit {
                            text: format!("{h}{body}}}\n"),
                            fname: fbase.clone(),
                            label: format!("impl {ident} [{}/{}: {}]", k + 1, n, names.join(" ")),
                            is_macro: false,
                        });
                    }
                    split_done = true;
                }
            }
        }
        if !split_done {
            units.push(Unit { text, fname: fbase, label, is_macro });
        }
    }
    if !pending.is_empty() {
        match units.last_mut() {
            Some(u) => u.text.push_str(&pending),
            None => extras.push_str(&pending),
        }
    }
    if !super_hits.is_empty() {
        super_hits.truncate(8);
        warns.push(format!(
            "body uses `super::`/`self::` paths (NOT rewritten, will likely need manual fix); first lines: {:?}",
            super_hits
        ));
    }
    if macro_inv > 0 {
        warns.push(format!("{macro_inv} top-level macro invocation(s) (thread_local!/lazy_static!...): items inside stay private to their part"));
    }

    // hoist macro_rules first (stable)
    let (mut ms, os): (Vec<Unit>, Vec<Unit>) = units.into_iter().partition(|u| u.is_macro);
    ms.extend(os);
    let units = ms;

    // pack
    let mut parts: Vec<PartOut> = Vec::new();
    let mut current: Option<PartOut> = None;
    let mut cur_lines = 0;
    for u in units {
        let l = lines(&u.text);
        if current.is_some() && cur_lines + l > budget {
            parts.push(current.take().unwrap());
        }
        if current.is_none() {
            current = Some(PartOut { fname: u.fname.clone(), body: String::new(), labels: vec![], is_macro: false });
            cur_lines = 0;
        }
        let c = current.as_mut().unwrap();
        let mut t = u.text.as_str();
        if c.body.is_empty() {
            while let Some(i) = t.find('\n') {
                if t[..i].trim().is_empty() { t = &t[i + 1..]; } else { break; }
            }
        }
        c.body.push_str(t);
        c.labels.push(u.label);
        c.is_macro |= u.is_macro;
        cur_lines += l;
    }
    if let Some(c) = current {
        parts.push(c);
    }
    Ok(Plan { orig: orig.into(), top, header, extras, parts, use_ranges, warns })
}

fn mod_rs(p: &Plan) -> String {
    let mut s = p.top.clone();
    if !s.is_empty() && !s.ends_with('\n') {
        s.push('\n');
    }
    s.push_str(&format!("// @generated by tools/splitter from {}.rs; parts re-exported below\n", p.orig));
    for (i, x) in p.parts.iter().enumerate() {
        if x.is_macro {
            s.push_str("#[macro_use]\n");
        }
        s.push_str(&format!("mod {};\n", part_mod(i, x)));
    }
    for (i, x) in p.parts.iter().enumerate() {
        s.push_str(&format!("pub use {}::*;\n", part_mod(i, x)));
    }
    if !p.extras.is_empty() {
        s.push('\n');
        s.push_str(&p.extras);
    }
    s
}

fn part_mod(i: usize, x: &PartOut) -> String {
    format!("part_{:02}_{}", i + 1, snake(&x.fname))
}

// ---------------------------------------------------------------- self-check

fn norm(text: &str) -> String {
    text.trim()
        .replace("pub(in super::super)", "pub(super)")
        .replace("pub(in super::super::", "pub(in super::")
        .replace("pub(self) ", "")
        .replace("pub(super) ", "")
}

#[derive(Default)]
struct Fp {
    names: BTreeMap<String, usize>,
    impls: BTreeSet<String>,
    hdrs: BTreeSet<String>,
    leaves: BTreeMap<String, usize>,
}

fn fingerprint(source: &str, fp: &mut Fp) -> R<()> {
    let file = syn::parse_file(source).map_err(|e| format!("re-parse failed: {e}"))?;
    let ctx = Ctx::new(source);
    for it in &file.items {
        if let Item::Use(_) = it {
            continue;
        }
        let (k, id, _) = item_name(it);
        if let Item::Mod(m) = it {
            if m.content.is_none() && id.starts_with("part_") {
                continue; // injected declaration
            }
        }
        let (s, e) = ctx.range(it.to_token_stream());
        match it {
            Item::Impl(im) => {
                fp.impls.insert(format!("{k}:{id}"));
                let ob = ctx.off(im.brace_token.span.open().end());
                fp.hdrs.insert(norm(&source[s..ob]));
                for m in &im.items {
                    *fp.names.entry(format!("impl:{id}::{}", member_name(m))).or_default() += 1;
                    let (ms, me) = ctx.range(m.to_token_stream());
                    *fp.leaves.entry(norm(&source[ms..me])).or_default() += 1;
                }
                if im.trait_.is_some() {
                    // trait impls are never split: also count whole-item multiplicity
                    *fp.names.entry(format!("{k}:{id}")).or_default() += 1;
                }
            }
            _ => {
                *fp.names.entry(format!("{k}:{id}")).or_default() += 1;
                *fp.leaves.entry(norm(&source[s..e])).or_default() += 1;
            }
        }
    }
    Ok(())
}

fn comment_lines(text: &str, map: &mut BTreeMap<String, usize>) {
    for l in text.lines() {
        let t = l.trim();
        if t.starts_with("//") && !t.starts_with("///") && !t.starts_with("//!") && !t.contains("@generated by tools/splitter") {
            *map.entry(t.to_string()).or_default() += 1;
        }
    }
}

fn diff<K: Ord + Clone + std::fmt::Debug>(a: &BTreeMap<K, usize>, b: &BTreeMap<K, usize>, what: &str) -> R<()> {
    for k in a.keys().chain(b.keys()).collect::<BTreeSet<_>>() {
        if a.get(k) != b.get(k) {
            let mut ks = format!("{k:?}");
            ks.truncate(200);
            return Err(format!("check failed ({what}): {ks} original={:?} output={:?}", a.get(k), b.get(k)));
        }
    }
    Ok(())
}

fn part_text(p: &Plan, i: usize) -> String {
    format!("{}{}", p.header, p.parts[i].body)
}

fn check(source: &str, p: &Plan) -> R<()> {
    let mut a = Fp::default();
    fingerprint(source, &mut a)?;
    let mut b = Fp::default();
    fingerprint(&mod_rs(p), &mut b)?;
    for i in 0..p.parts.len() {
        fingerprint(&part_text(p, i), &mut b)?;
    }
    diff(&a.names, &b.names, "item names")?;
    diff(&a.leaves, &b.leaves, "item text")?;
    if a.impls != b.impls {
        return Err(format!("check failed (impl targets): {:?} vs {:?}", a.impls.symmetric_difference(&b.impls).next(), ()));
    }
    if a.hdrs != b.hdrs {
        return Err(format!("check failed (impl headers): {:?}", a.hdrs.symmetric_difference(&b.hdrs).next()));
    }
    // comment lines
    let mut sa = String::new();
    let mut previous = 0;
    let mut rs = p.use_ranges.clone();
    rs.sort();
    for (s, e) in rs {
        sa.push_str(&source[previous..s]);
        previous = e;
    }
    sa.push_str(&source[previous..]);
    let (mut ca, mut cb) = (BTreeMap::new(), BTreeMap::new());
    comment_lines(&sa, &mut ca);
    comment_lines(&mod_rs(p), &mut cb);
    for x in &p.parts {
        comment_lines(&x.body, &mut cb);
    }
    diff(&ca, &cb, "comment lines")?;
    Ok(())
}

// ---------------------------------------------------------------- main

fn run() -> R<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut file = None;
    let mut max = 400usize;
    let mut dry = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--max-lines" => {
                i += 1;
                max = args.get(i).and_then(|x| x.parse().ok()).ok_or("--max-lines needs a number")?;
            }
            "--dry-run" => dry = true,
            x => file = Some(PathBuf::from(x)),
        }
        i += 1;
    }
    let file = file.ok_or("usage: splitter <file.rs> --max-lines 400 [--dry-run]")?;
    let stem = file.file_stem().and_then(|s| s.to_str()).ok_or("bad file name")?.to_string();
    if ["mod", "lib", "main"].contains(&stem.as_str()) {
        return Err("refusing to split mod.rs/lib.rs/main.rs".into());
    }
    let directory = file.with_extension("");
    if directory.exists() {
        return Err(format!("{} already exists", directory.display()));
    }
    let source = std::fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let plan = build(&source, &stem, max)?;

    println!("{} ({} lines) -> {}/ : {} parts (+mod.rs), header {} lines", file.display(), lines(&source), directory.display(), plan.parts.len(), lines(&plan.header));
    for (i, x) in plan.parts.iter().enumerate() {
        println!("  {}.rs  body {} lines, total {}", part_mod(i, x), lines(&x.body), lines(&part_text(&plan, i)));
        for l in &x.labels {
            println!("      {l}");
        }
    }
    for w in &plan.warns {
        println!("  WARN: {w}");
    }
    check(&source, &plan)?;
    println!("  self-check: OK");
    if dry {
        return Ok(());
    }
    std::fs::create_dir(&directory).map_err(|e| e.to_string())?;
    std::fs::write(directory.join("mod.rs"), mod_rs(&plan)).map_err(|e| e.to_string())?;
    for (i, x) in plan.parts.iter().enumerate() {
        std::fs::write(directory.join(format!("{}.rs", part_mod(i, x))), part_text(&plan, i)).map_err(|e| e.to_string())?;
    }
    std::fs::remove_file(&file).map_err(|e| e.to_string())?;
    println!("  written; removed {}", file.display());
    Ok(())
}

fn main() {
    if let Err(e) = run() {
        eprintln!("splitter: {e}");
        std::process::exit(1);
    }
}
