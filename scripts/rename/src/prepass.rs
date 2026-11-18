//! Pre-pass of the codemod: `macro_rules` that print an identifier fragment with `stringify!($name)` get an explicit literal label.
//!
//! The spelling of such an identifier is observable (`concat!("adminAPIHandlers.", stringify!($name))` is the handler label of the
//! audit log, the metrics and the trace), so it must not follow the rename.  For every arm whose matcher is a comma separated list of
//! fragments with an `$x:ident` fragment, and whose transcriber uses `stringify!($x)`:
//!   * the matcher gets `, $x_label:literal` right after `$x:ident`,
//!   * `stringify!($x)` becomes `$x_label`,
//!   * every invocation in the crate gets the old spelling as a string literal after the corresponding argument.
//! The result is behaviour preserving and is committed on its own, before the rename run.
//!
//!   rename-tool prepass --root <repo> [--dry]

use proc_macro2::{Delimiter, TokenStream, TokenTree};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;

struct Edit {
    at: usize,
    end: usize,
    text: String,
}

struct Rule {
    /// index of the comma separated matcher piece that is the `$x:ident` fragment
    index: usize,
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut es: Vec<_> = rd.flatten().collect();
    es.sort_by_key(|e| e.file_name());
    for e in es {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(name.as_str(), ".git" | "node_modules" | "go-src" | ".check" | "web") || (name == "target" && p.join("CACHEDIR.TAG").exists()) || p.ends_with("scripts/rename") {
                continue;
            }
            walk(&p, out);
        } else if name.ends_with(".rs") {
            out.push(p);
        }
    }
}

fn crate_of(rel: &str) -> String {
    rel.strip_prefix("crates/").and_then(|r| r.split('/').next()).unwrap_or("root").to_string()
}

fn flat_idents_stringify(ts: &TokenStream, out: &mut Vec<(usize, usize, String)>) {
    // `stringify ! ( $ x )` -> (start of `stringify`, end of the group, x)
    let toks: Vec<TokenTree> = ts.clone().into_iter().collect();
    for (i, t) in toks.iter().enumerate() {
        match t {
            TokenTree::Group(g) => flat_idents_stringify(&g.stream(), out),
            TokenTree::Ident(id) if id == "stringify" => {
                if let (Some(TokenTree::Punct(b)), Some(TokenTree::Group(g))) = (toks.get(i + 1), toks.get(i + 2)) {
                    if b.as_char() == '!' {
                        let inner: Vec<TokenTree> = g.stream().into_iter().collect();
                        if let [TokenTree::Punct(d), TokenTree::Ident(x)] = &inner[..] {
                            if d.as_char() == '$' {
                                out.push((id.span().byte_range().start, g.span().byte_range().end, x.to_string()));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

/// invocations `name!( .. )` anywhere in the token stream: (group, tokens of the group)
fn invocations(ts: TokenStream, name: &str, out: &mut Vec<proc_macro2::Group>) {
    let toks: Vec<TokenTree> = ts.into_iter().collect();
    for (i, t) in toks.iter().enumerate() {
        match t {
            TokenTree::Group(g) => invocations(g.stream(), name, out),
            TokenTree::Ident(id) if id == name => {
                if let (Some(TokenTree::Punct(b)), Some(TokenTree::Group(g))) = (toks.get(i + 1), toks.get(i + 2)) {
                    if b.as_char() == '!' && i > 0 && !matches!(&toks[i - 1], TokenTree::Ident(m) if m == "macro_rules") {
                        out.push(g.clone());
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn run(root: &Path, dry: bool) {
    let mut files = Vec::new();
    walk(root, &mut files);
    let mut sources: Vec<(String, String)> = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        if let Ok(s) = std::fs::read_to_string(f) {
            sources.push((rel, s));
        }
    }
    let mut edits: HashMap<String, Vec<Edit>> = HashMap::new();
    let mut rules: HashMap<(String, String), Vec<Rule>> = HashMap::new(); // (crate, macro) -> rules of the arms
    let mut report: Vec<String> = Vec::new();

    // 1. the macros
    for (rel, src) in &sources {
        if !src.contains("stringify!") {
            continue;
        }
        let Ok(file) = syn::parse_file(src) else { continue };
        for item in &file.items {
            let syn::Item::Macro(m) = item else { continue };
            let Some(id) = &m.ident else { continue };
            let toks: Vec<TokenTree> = m.mac.tokens.clone().into_iter().collect();
            let mut i = 0;
            while i < toks.len() {
                let (TokenTree::Group(matcher), Some(TokenTree::Group(trans))) = (&toks[i], toks.get(i + 3)) else {
                    i += 1;
                    continue;
                };
                i += 4;
                let mut uses = Vec::new();
                flat_idents_stringify(&trans.stream(), &mut uses);
                if uses.is_empty() {
                    continue;
                }
                // matcher pieces split at top level commas
                let mut pieces: Vec<Vec<TokenTree>> = vec![Vec::new()];
                for t in matcher.stream() {
                    if matches!(&t, TokenTree::Punct(p) if p.as_char() == ',') {
                        pieces.push(Vec::new());
                    } else {
                        pieces.last_mut().unwrap().push(t);
                    }
                }
                let mut handled_any = false;
                for (x_name, _) in uses.iter().map(|u| (u.2.clone(), ())).collect::<HashMap<_, _>>() {
                    let pos = pieces.iter().position(|pc| matches!(&pc[..], [TokenTree::Punct(d), TokenTree::Ident(x), TokenTree::Punct(c), TokenTree::Ident(k)] if d.as_char() == '$' && *x == x_name && c.as_char() == ':' && k == "ident"));
                    let Some(pos) = pos else {
                        report.push(format!("{rel}: macro {id}: `stringify!(${x_name})` of a fragment that is not a plain `$x:ident` piece; left as is"));
                        continue;
                    };
                    // matcher: `, $x_label:literal` after the kind token
                    let kind_end = pieces[pos][3].span().byte_range().end;
                    edits.entry(rel.clone()).or_default().push(Edit { at: kind_end, end: kind_end, text: format!(", ${x_name}_label:literal") });
                    // transcriber
                    for (s, e, x) in &uses {
                        if *x == x_name {
                            edits.entry(rel.clone()).or_default().push(Edit { at: *s, end: *e, text: format!("${x_name}_label") });
                        }
                    }
                    rules.entry((crate_of(rel), id.to_string())).or_default().push(Rule { index: pos });
                    handled_any = true;
                }
                if !handled_any {
                    continue;
                }
            }
        }
    }

    // 2. the invocations (same crate)
    let mut n_inv = 0;
    for ((krate, name), rs) in &rules {
        let Some(rule) = rs.first() else { continue };
        for (rel, src) in &sources {
            if crate_of(rel) != *krate || !src.contains(&format!("{name}!")) {
                continue;
            }
            let Ok(ts) = TokenStream::from_str(src) else { continue };
            let mut gs = Vec::new();
            invocations(ts, name, &mut gs);
            for g in gs {
                let mut pieces: Vec<Vec<TokenTree>> = vec![Vec::new()];
                for t in g.stream() {
                    if matches!(&t, TokenTree::Punct(p) if p.as_char() == ',') {
                        pieces.push(Vec::new());
                    } else {
                        pieces.last_mut().unwrap().push(t);
                    }
                }
                if g.delimiter() == Delimiter::None || pieces.len() <= rule.index {
                    report.push(format!("{rel}: invocation of {name}! has no argument {}", rule.index));
                    continue;
                }
                match pieces[rule.index].last() {
                    Some(TokenTree::Ident(id)) => {
                        let at = id.span().byte_range().end;
                        edits.entry(rel.clone()).or_default().push(Edit { at, end: at, text: format!(", \"{id}\"") });
                        n_inv += 1;
                    }
                    _ => report.push(format!("{rel}: invocation of {name}!: argument {} is not an identifier", rule.index)),
                }
            }
        }
    }

    // 3. apply
    let mut nfiles = 0;
    for (rel, src) in &sources {
        let Some(es) = edits.get_mut(rel) else { continue };
        es.sort_by_key(|e| (e.at, e.end));
        es.dedup_by(|a, b| a.at == b.at && a.end == b.end && a.text == b.text);
        let mut out = String::with_capacity(src.len() + 256);
        let mut pos = 0;
        for e in es.iter() {
            if e.at < pos {
                report.push(format!("{rel}: overlapping prepass edits"));
                continue;
            }
            out.push_str(&src[pos..e.at]);
            out.push_str(&e.text);
            pos = e.end;
        }
        out.push_str(&src[pos..]);
        nfiles += 1;
        if !dry {
            std::fs::write(root.join(rel), out).unwrap();
        }
    }
    for l in &report {
        eprintln!("prepass: {l}");
    }
    eprintln!("prepass: {} macros, {} invocations, {} files {}", rules.len(), n_inv, nfiles, if dry { "(dry run)" } else { "written" });
}
