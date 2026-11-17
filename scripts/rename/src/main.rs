//! rename-tool: the naming codemod of s3.lite (Go names -> native Rust names).
//!
//!   rename-tool run --root <repo> --oracle <cargo-json-lines> --out <report dir> [--overrides <file>] [--dry]
//!
//! Phases (each prints its wall-clock): oracle (rustc's own non_snake_case / non_camel_case_types / non_upper_case_globals
//! warnings give the definitions), collect (a syn pass finds the definitions rustc did not compile), apply (a second syn pass
//! turns every use of a collected name into an edit and pins wire names), write (edits applied, reports written).

mod names;
mod visit;

use proc_macro2::TokenStream;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Instant;
use visit::*;

const SKIP_DIRS: &[&str] = &["target", ".git", "node_modules", "go-src", ".check", ".angular", "web"];

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut es: Vec<_> = rd.flatten().collect();
    es.sort_by_key(|e| e.file_name());
    for e in es {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if SKIP_DIRS.contains(&name.as_str()) || p.ends_with("scripts/rename") {
                continue;
            }
            walk(&p, out);
        } else if name.ends_with(".rs") {
            out.push(p);
        }
    }
}

fn group_of_sort(sort: &str) -> Option<u8> {
    Some(match sort {
        "function" | "method" | "trait method" | "associated function" => FN,
        "structure field" => FIELD,
        "variable" => VAR,
        "module" => MOD,
        "lifetime" => LT,
        "constant" | "static variable" | "associated constant" | "constant in pattern" | "const parameter" => CONST,
        "type" | "trait" | "variant" | "type parameter" | "associated type" | "struct" | "enum" | "union" => TY,
        _ => return None,
    })
}

#[derive(Default)]
struct Oracle {
    /// file -> (start, end, name, group) of the primary definition spans (TSV: code, sort, name, file, start, end)
    pos: HashMap<String, Vec<(usize, usize, String, u8)>>,
    unknown: BTreeSet<String>,
    lines: usize,
}

fn read_oracle(path: &str, sh: &mut Shared) -> Oracle {
    let mut o = Oracle::default();
    let Ok(text) = std::fs::read_to_string(path) else {
        eprintln!("oracle {path} not readable: continuing with the syn definitions only");
        return o;
    };
    for line in text.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() < 6 {
            continue;
        }
        let (sort, name, file) = (f[1], f[2], f[3]);
        let Some(g) = group_of_sort(sort) else {
            o.unknown.insert(sort.to_string());
            continue;
        };
        o.lines += 1;
        if !conforming(g, name) {
            *sh.d.entry(name.to_string()).or_default() |= g;
        }
        if sort == "constant in pattern" {
            continue;
        }
        let (st, en): (usize, usize) = (f[4].parse().unwrap_or(0), f[5].parse().unwrap_or(0));
        if g == VAR {
            sh.var_pos.entry(file.to_string()).or_default().push((st, name.to_string()));
        }
        o.pos.entry(file.to_string()).or_default().push((st, en, name.to_string(), g));
    }
    o
}

/// All identifiers of a file (tokens only: comments and strings excluded).
fn idents_of(ts: TokenStream, out: &mut HashSet<String>) {
    for t in ts {
        match t {
            proc_macro2::TokenTree::Ident(i) => {
                out.insert(i.to_string());
            }
            proc_macro2::TokenTree::Group(g) => idents_of(g.stream(), out),
            _ => {}
        }
    }
}

fn run_visitor(apply: bool, src: &str, rel: &str, sh: &mut Shared) -> Result<Vec<Edit>, String> {
    let mut v = V::new(apply, src, rel, sh);
    match syn::parse_file(src) {
        Ok(f) => {
            syn::visit::Visit::visit_file(&mut v, &f);
        }
        Err(e) => {
            let ts = TokenStream::from_str(src).map_err(|e| format!("lex {rel}: {e}"))?;
            v.sh.unparsed_files.push(format!("{rel}: {e}"));
            v.fallback_file(ts);
        }
    }
    Ok(v.edits)
}

fn apply_edits(src: &str, mut edits: Vec<Edit>) -> Result<String, String> {
    edits.sort_by(|a, b| (a.start, a.end, &a.text).cmp(&(b.start, b.end, &b.text)));
    edits.dedup();
    let mut out = String::with_capacity(src.len() + 4096);
    let mut pos = 0;
    for e in &edits {
        if e.start < pos {
            return Err(format!("overlapping edits at {} ({:?})", e.start, e));
        }
        out.push_str(&src[pos..e.start]);
        out.push_str(&e.text);
        pos = e.end;
    }
    out.push_str(&src[pos..]);
    Ok(out)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    if args.get(1).map(String::as_str) != Some("run") {
        eprintln!("usage: rename-tool run --root <repo> --oracle <jsonl> --out <dir> [--overrides <file>] [--dry]");
        std::process::exit(2);
    }
    let root = PathBuf::from(get("--root").unwrap_or_else(|| ".".into()));
    let out_dir = PathBuf::from(get("--out").unwrap_or_else(|| "rename-report".into()));
    let dry = args.iter().any(|a| a == "--dry");
    std::fs::create_dir_all(&out_dir).unwrap();
    let mut sh = Shared::default();
    for p in ["Some", "None", "Ok", "Err"] {
        sh.ctor_names.insert(p.to_string());
    }
    let mut timings: Vec<(String, f64)> = Vec::new();
    let t0 = Instant::now();
    let mut lap = |name: &str, t: &mut Instant| {
        timings.push((name.to_string(), t.elapsed().as_secs_f64()));
        eprintln!("phase {name}: {:.1}s", t.elapsed().as_secs_f64());
        *t = Instant::now();
    };
    let mut t = Instant::now();

    // overrides: `<group> <old> <new>` per line (group = fn|field|var|mod|lifetime|macro|const|type)
    if let Some(p) = get("--overrides") {
        if let Ok(s) = std::fs::read_to_string(p) {
            for l in s.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
                let f: Vec<&str> = l.split_whitespace().collect();
                if f.len() >= 3 {
                    if let Some(&g) = ALL.iter().find(|&&g| gname(g) == f[0]) {
                        sh.overrides.insert((g, f[1].to_string()), f[2].to_string());
                    }
                }
            }
        }
    }

    // ---- oracle ----
    let oracle = read_oracle(&get("--oracle").unwrap_or_default(), &mut sh);
    lap("oracle", &mut t);

    // ---- read files ----
    let mut files = Vec::new();
    walk(&root, &mut files);
    let mut sources: Vec<(String, String)> = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        match std::fs::read_to_string(f) {
            Ok(s) => sources.push((rel, s)),
            Err(e) => eprintln!("skip {rel}: {e}"),
        }
    }
    lap("read", &mut t);

    // ---- collect ----
    let mut all_idents: HashSet<String> = HashSet::new();
    for (rel, src) in &sources {
        if let Err(e) = run_visitor(false, src, rel, &mut sh) {
            eprintln!("{e}");
        }
        if let Ok(ts) = TokenStream::from_str(src) {
            idents_of(ts, &mut all_idents);
        }
    }
    lap("collect", &mut t);

    // ---- collisions (global report; item level conflicts are fixed through overrides) ----
    let mut by_new: BTreeMap<(u8, String), BTreeSet<String>> = BTreeMap::new();
    for (name, &mask) in &sh.d {
        for &g in &ALL {
            if mask & g != 0 {
                let class = match g {
                    CONST => 1,
                    TY => 2,
                    _ => 0,
                };
                by_new.entry((class, sh.new_name(g, name))).or_default().insert(name.clone());
            }
        }
    }
    let mut collisions = String::new();
    let mut ncoll = 0;
    for ((class, new), olds) in &by_new {
        let existing = all_idents.contains(new) && !olds.contains(new);
        if olds.len() > 1 || existing {
            ncoll += 1;
            let _ = writeln!(collisions, "{class}\t{new}\t{}\t{}", olds.iter().cloned().collect::<Vec<_>>().join(","), if existing { "existing" } else { "-" });
        }
    }
    lap("collisions", &mut t);

    // ---- apply ----
    let mut results: Vec<(String, String, String)> = Vec::new();
    let mut total_edits = 0usize;
    let mut missed = String::new();
    for (rel, src) in &sources {
        let edits = match run_visitor(true, src, rel, &mut sh) {
            Ok(e) => e,
            Err(e) => {
                eprintln!("{e}");
                continue;
            }
        };
        if let Some(pos) = oracle.pos.get(rel) {
            let starts: HashSet<usize> = edits.iter().map(|e| e.start).collect();
            for (s, e, name, g) in pos {
                if !starts.contains(s) && src.get(*s..*e) == Some(name.as_str()) && !conforming(*g, name) {
                    let _ = writeln!(missed, "{rel}\t{s}\t{name}\t{}", gname(*g));
                }
            }
        }
        if edits.is_empty() {
            continue;
        }
        total_edits += edits.len();
        match apply_edits(src, edits) {
            Ok(new) => results.push((rel.clone(), src.clone(), new)),
            Err(e) => eprintln!("{rel}: {e}"),
        }
    }
    lap("apply", &mut t);

    // ---- write + reports ----
    if !dry {
        for (rel, _, new) in &results {
            std::fs::write(root.join(rel), new).unwrap();
        }
    }
    let mut map = String::new();
    let mut stats: Vec<_> = sh.stats.iter().collect();
    stats.sort();
    let mut distinct: BTreeSet<&str> = BTreeSet::new();
    for ((g, old), n) in &stats {
        distinct.insert(old);
        let _ = writeln!(map, "{}\t{old}\t{}\t{n}", gname(*g), sh.new_name(*g, old));
    }
    let w = |name: &str, s: String| std::fs::write(out_dir.join(name), s).unwrap();
    w("rename-map.tsv", map);
    w("collisions.tsv", collisions);
    w("missed-oracle.tsv", missed.clone());
    w("ambiguous.txt", sh.amb.iter().cloned().collect::<Vec<_>>().join("\n"));
    w("notes.txt", sh.notes.iter().cloned().collect::<Vec<_>>().join("\n"));
    w("wire-pins.tsv", sh.pins.join("\n"));
    w("macro-stringify.txt", sh.macro_stringify.iter().cloned().collect::<Vec<_>>().join("\n"));
    w("unparsed-files.txt", sh.unparsed_files.join("\n"));
    let mut ca: Vec<_> = sh.catchall.iter().collect();
    ca.sort();
    w("catchall.tsv", ca.iter().map(|(k, v)| format!("{k}\t{v}")).collect::<Vec<_>>().join("\n"));
    lap("write", &mut t);
    let ntype_pins = sh.pins.iter().filter(|p| p.starts_with("type")).count();
    let summary = format!(
        "files read: {}\nfiles changed: {}\nedits: {}\ndistinct renamed names: {}\n(group,name) renames: {}\ncollision groups: {}\nwire pins: {} ({} fields/variants, {} types)\nformat inline args renamed: {}\noracle warnings read: {} (unknown sorts: {:?})\noracle definitions not edited: {}\nunparsed files (token fallback): {}\nambiguous: {}\nphase seconds: {:?}\ntotal: {:.1}s\n",
        sources.len(),
        results.len(),
        total_edits,
        distinct.len(),
        stats.len(),
        ncoll,
        sh.pins.len(),
        sh.pins.len() - ntype_pins,
        ntype_pins,
        sh.fmt_inline,
        oracle.lines,
        oracle.unknown,
        missed.lines().count(),
        sh.unparsed_files.len(),
        sh.amb.len(),
        timings,
        t0.elapsed().as_secs_f64()
    );
    w("summary.txt", summary.clone());
    print!("{summary}");
}
