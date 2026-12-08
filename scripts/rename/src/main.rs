//! rename-tool: the naming codemod of s3.lite (the reference names -> native Rust names).
//!
//!   rename-tool run --root <repo> --oracle <cargo-json-lines> --out <report dir> [--overrides <file>] [--dry]
//!
//! Phases (each prints its wall-clock): oracle (rustc's own non_snake_case / non_camel_case_types / non_upper_case_globals
//! warnings give the definitions), collect (a syn pass finds the definitions rustc did not compile), apply (a second syn pass
//! turns every use of a collected name into an edit and pins wire names), write (edits applied, reports written).

mod abbrev;
mod census;
mod names;
mod prepass;
mod visit;
mod wire;

use proc_macro2::TokenStream;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::Instant;
use visit::*;

const SKIP_DIRS: &[&str] = &["target", "go-src", ".angular", "web"];

/// Directories that never hold sources of the workspace: at the root `target`, `web` ... ; anywhere `.git`, `node_modules` and a cargo
/// target directory (marked by CACHEDIR.TAG; a source directory that is merely called `target` is walked).
fn skip_dir(p: &Path, name: &str, root: bool) -> bool {
    if matches!(name, ".git" | "node_modules" | ".check") || p.ends_with("scripts/rename") {
        return true;
    }
    if name == "target" && p.join("CACHEDIR.TAG").exists() {
        return true;
    }
    root && SKIP_DIRS.contains(&name)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    walk_in(dir, out, true);
}

fn walk_in(dir: &Path, out: &mut Vec<PathBuf>, root: bool) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut es: Vec<_> = rd.flatten().collect();
    es.sort_by_key(|e| e.file_name());
    for e in es {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if skip_dir(&p, &name, root) {
                continue;
            }
            walk_in(&p, out, false);
        } else if name.ends_with(".rs") {
            out.push(p);
        }
    }
}

/// Dependency names of every Cargo.toml under the root (`[dependencies]`, `[dev-dependencies]`, `[build-dependencies]`,
/// `[workspace.dependencies]`, target tables): the external crates whose paths the codemod never touches.
fn external_crates(root: &Path) -> HashSet<String> {
    let mut out: HashSet<String> = ["std", "core", "alloc", "proc_macro", "test"].iter().map(|s| s.to_string()).collect();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push(p);
                }
            } else if name == "Cargo.toml" {
                let Ok(text) = std::fs::read_to_string(&p) else { continue };
                let mut in_deps = false;
                for l in text.lines() {
                    let t = l.trim();
                    if t.starts_with('[') {
                        in_deps = t.ends_with("dependencies]") || t.contains("dependencies.");
                        // `[dependencies.foo]` tables
                        if let Some(rest) = t.trim_matches(|c| c == '[' || c == ']').split("dependencies.").nth(1) {
                            out.insert(rest.trim().replace('-', "_"));
                        }
                        continue;
                    }
                    if !in_deps || t.starts_with('#') {
                        continue;
                    }
                    if let Some((k, v)) = t.split_once('=') {
                        out.insert(k.trim().replace('-', "_"));
                        if let Some(pk) = v.split("package").nth(1).and_then(|r| r.split('"').nth(1)) {
                            out.insert(pk.replace('-', "_"));
                        }
                    }
                }
            }
        }
    }
    out.retain(|n| !n.starts_with("s3lite"));
    out
}

/// Scope aware collision resolution.  Definitions are grouped by (group, scope) -- module, impl, trait, enum, struct, function --
/// and the final spelling of each (the converted name when the definition is non conforming, else the name itself).  Two
/// different names with the same final spelling in one scope are a collision: the one that already conforms keeps its name (it
/// is not in the rename map), the others get a numeric suffix.  Variables are resolved per function (shadowing is silent), all
/// other groups by name (a field or method name cannot be resolved per type without type information).
/// Returns the report lines `group  scope  old  new`.
/// The names visible in each module: its own module level definitions plus those of the modules it glob imports (and theirs,
/// transitively).  Two different names that get the same spelling inside one visibility set are a collision.
fn visibility_sets(sh: &mut Shared, files: &[String]) -> BTreeMap<(u8, String), BTreeSet<String>> {
    let mut file_of: HashMap<(String, Vec<String>), String> = HashMap::new();
    for f in files {
        if let Some(k) = visit::module_of_file(f) {
            file_of.insert(k, f.clone());
        }
    }
    let fileset: HashSet<&str> = files.iter().map(String::as_str).collect();
    let mut own: HashMap<(String, u8), BTreeSet<String>> = HashMap::new();
    for (g, scope, name) in &sh.scoped {
        if let Some(f) = scope.strip_prefix("mod:") {
            if fileset.contains(f) && matches!(*g, FN | CONST | TY | MOD) {
                own.entry((f.to_string(), *g)).or_default().insert(name.clone());
            }
        }
    }
    // `use Enum::*` brings the variants of the enum into the module
    let mut variants_of: HashMap<String, Vec<String>> = HashMap::new();
    for ((_, p, n), bits) in &sh.loc {
        if bits & VARIANT != 0 {
            variants_of.entry(p.clone()).or_default().push(n.clone());
        }
    }
    for (f, globs) in &sh.globs_of {
        for p in globs {
            if let Some(last) = p.last() {
                if let Some(vs) = variants_of.get(last) {
                    own.entry((f.clone(), TY)).or_default().extend(vs.iter().cloned());
                }
            }
        }
    }
    // glob targets per file
    let mut targets: HashMap<String, Vec<String>> = HashMap::new();
    for (f, globs) in &sh.globs_of {
        let Some((krate, m)) = visit::module_of_file(f) else { continue };
        for p in globs {
            let mut base: Vec<String> = m.clone();
            let mut c = krate.clone();
            let mut rest: &[String] = p;
            match p.first().map(String::as_str) {
                Some("crate") => {
                    base.clear();
                    rest = &p[1..];
                }
                Some("self") => rest = &p[1..],
                Some("super") => {
                    let mut i = 0;
                    while p.get(i).is_some_and(|s| s == "super") {
                        base.pop();
                        i += 1;
                    }
                    rest = &p[i..];
                }
                Some(n) if n.starts_with("s3lite_") => {
                    c = n.to_string();
                    base.clear();
                    rest = &p[1..];
                }
                _ => {}
            }
            let mut full = base.clone();
            full.extend(rest.iter().cloned());
            let hit = file_of.get(&(c.clone(), full)).or_else(|| {
                // `use x::*` where x is a top level module of the crate
                let mut alt: Vec<String> = Vec::new();
                alt.extend(rest.iter().cloned());
                file_of.get(&(c.clone(), alt))
            });
            if let Some(t) = hit {
                targets.entry(f.clone()).or_default().push(t.clone());
            }
        }
    }
    let mut out: BTreeMap<(u8, String), BTreeSet<String>> = BTreeMap::new();
    for f in files {
        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut stack = vec![f.clone()];
        while let Some(x) = stack.pop() {
            if !seen.insert(x.clone()) {
                continue;
            }
            if let Some(ts) = targets.get(&x) {
                stack.extend(ts.iter().cloned());
            }
        }
        {
            let vm = sh.visible.entry(f.clone()).or_default();
            for x in &seen {
                for g in [FN, CONST, TY, MOD] {
                    if let Some(n) = own.get(&(x.clone(), g)) {
                        for name in n {
                            *vm.entry(name.clone()).or_default() |= g as u16;
                        }
                    }
                }
            }
        }
        if seen.len() < 2 {
            continue;
        }
        // `module::name` also reaches what the module glob re-exports
        let mn = visit::module_name(f);
        let fpath = visit::module_of_file(f);
        for x in &seen {
            if x == f {
                continue;
            }
            for g in [FN, CONST, TY, MOD] {
                if let Some(n) = own.get(&(x.clone(), g)) {
                    for name in n {
                        if let Some((c, p)) = &fpath {
                            *sh.loc3.entry((c.clone(), p.join("::"), name.clone())).or_default() |= g as u16;
                        }
                        *sh.loc.entry((visit::module_of_file(f).map(|k| k.0).unwrap_or_default(), mn.clone(), name.clone())).or_default() |= g as u16;
                    }
                }
            }
        }
        for g in [FN, CONST, TY, MOD] {
            let mut names: BTreeSet<String> = BTreeSet::new();
            for x in &seen {
                if let Some(n) = own.get(&(x.clone(), g)) {
                    names.extend(n.iter().cloned());
                }
            }
            if names.len() > 1 {
                out.insert((g, format!("vis:{f}")), names);
            }
        }
    }
    out
}

fn resolve_collisions(sh: &mut Shared, files: &[String]) -> String {
    let mut report = String::new();
    let vis = visibility_sets(sh, files);
    for round in 0..6 {
        let mut groups: BTreeMap<(u8, String), BTreeSet<String>> = BTreeMap::new();
        for (g, scope, name) in &sh.scoped {
            groups.entry((*g, scope.clone())).or_default().insert(name.clone());
        }
        for (k, v) in &vis {
            groups.insert(k.clone(), v.clone());
        }
        {
            let canon = |t: &str| -> String {
                let mut t = t.to_string();
                for _ in 0..5 {
                    match sh.aliases.get(&t) {
                        Some(n) if *n != t => t = n.clone(),
                        _ => break,
                    }
                }
                t
            };
            let keys: Vec<(u8, String)> = groups.keys().filter(|(_, s)| s.starts_with("implall:")).cloned().collect();
            for k in keys {
                let names = groups.remove(&k).unwrap();
                let nk = (k.0, format!("implall:{}", canon(&k.1["implall:".len()..])));
                groups.entry(nk).or_default().extend(names);
            }
        }
        // an inherent method must not take the name of a trait method of the same type (it would shadow it): phantom names
        let mut by_type: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (t, traits) in &sh.impl_traits {
            let mut c = t.clone();
            for _ in 0..5 {
                match sh.aliases.get(&c) {
                    Some(n) if *n != c => c = n.clone(),
                    _ => break,
                }
            }
            by_type.entry(c).or_default().extend(traits.iter().cloned());
        }
        for (t, traits) in &by_type {
            if let Some(set) = groups.get_mut(&(FN, format!("implall:{t}"))) {
                for tr in traits {
                    for n in visit::ext_trait_methods(tr) {
                        set.insert((*n).to_string());
                    }
                }
            }
        }
        let mut changed = 0;
        for ((g, scope), olds) in &groups {
            if olds.len() < 2 {
                continue;
            }
            let fin = |sh: &Shared, old: &str| -> String {
                if *g == VAR {
                    if let Some(n) = sh.local_ov.get(&(scope.clone(), old.to_string())) {
                        return n.clone();
                    }
                }
                if sh.d.get(old).is_some_and(|m| m & *g != 0) { sh.new_name(*g, old) } else { old.to_string() }
            };
            let mut by_final: BTreeMap<String, Vec<String>> = BTreeMap::new();
            for old in olds {
                by_final.entry(fin(sh, old)).or_default().push(old.clone());
            }
            let taken: BTreeSet<String> = by_final.keys().cloned().collect();
            let mut taken = taken;
            for (f, mut group) in by_final.clone() {
                if group.len() < 2 {
                    continue;
                }
                // keeper: the name that already is the final spelling, then an exported (upper case) one, then alphabetical
                group.sort_by_key(|o| (*o != f, !o.starts_with(|c: char| c.is_uppercase()), o.clone()));
                for other in group.iter().skip(1) {
                    let renamed = sh.d.get(other).is_some_and(|m| m & *g != 0) || sh.local_ov.contains_key(&(scope.clone(), other.clone()));
                    if !renamed || sh.user_overrides.contains(&(*g, other.clone())) {
                        continue;
                    }
                    let mut n = 2;
                    let new = loop {
                        let b = f.trim_end_matches('_');
                        let c = if *g == TY { format!("{b}{n}") } else { format!("{b}_{n}") };
                        if !taken.contains(&c) && !sh.d.contains_key(&c) {
                            break c;
                        }
                        n += 1;
                    };
                    taken.insert(new.clone());
                    if *g == VAR {
                        sh.local_ov.insert((scope.clone(), other.clone()), new.clone());
                    } else {
                        sh.overrides.insert((*g, other.clone()), new.clone());
                    }
                    let _ = writeln!(report, "{}	{scope}	{other}	{new}	round {round}", gname(*g));
                    changed += 1;
                }
            }
        }
        if changed == 0 {
            break;
        }
    }
    report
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
        let (st, en): (usize, usize) = (f[4].parse().unwrap_or(0), f[5].parse().unwrap_or(0));
        if sort == "constant in pattern" {
            sh.const_pat_at.entry(file.to_string()).or_default().insert(st);
            continue;
        }
        if g == VAR {
            sh.var_pos.entry(file.to_string()).or_default().push((st, name.to_string()));
            sh.var_at.entry(file.to_string()).or_default().insert(st);
        }
        o.pos.entry(file.to_string()).or_default().push((st, en, name.to_string(), g));
        // definitions inside macro expansions are only known through the oracle
        if matches!(g, FN | CONST | TY | MOD | MAC) {
            let assoc = matches!(sort, "method" | "trait method" | "associated function" | "associated constant" | "associated type" | "variant");
            let bits = g as u16 | if sort == "variant" { VARIANT } else { 0 };
            let k = (visit::crate_of(file), name.to_string());
            if assoc {
                *sh.assoc.entry(k).or_default() |= bits;
                *sh.assoc_any.entry(name.to_string()).or_default() |= bits;
            } else {
                *sh.items.entry(k).or_default() |= bits;
                *sh.items_any.entry(name.to_string()).or_default() |= bits;
            }
        }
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
    // deeply nested sources recurse deeply in syn's visitor: run on a big stack (the Windows main thread has 1 MB)
    let h = std::thread::Builder::new().stack_size(1 << 30).spawn(real_main).unwrap();
    if h.join().is_err() {
        std::process::exit(1);
    }
}

fn real_main() {
    let args: Vec<String> = std::env::args().collect();
    let get = |k: &str| args.iter().position(|a| a == k).and_then(|i| args.get(i + 1)).cloned();
    if args.get(1).map(String::as_str) == Some("prepass") {
        prepass::run(Path::new(&get("--root").unwrap_or_else(|| ".".into())), args.iter().any(|a| a == "--dry"));
        return;
    }
    if args.get(1).map(String::as_str) == Some("census") {
        census::run(Path::new(&get("--root").unwrap_or_else(|| ".".into())), Path::new(&get("--out").unwrap_or_else(|| "census.tsv".into())));
        return;
    }
    if args.get(1).map(String::as_str) == Some("wire") {
        let (Some(old), Some(new)) = (get("--old"), get("--new")) else {
            eprintln!("usage: rename-tool wire --old <tree> --new <tree> [--out <dir>]");
            std::process::exit(2);
        };
        let code = wire::run(Path::new(&old), Path::new(&new), Path::new(&get("--out").unwrap_or_else(|| "wire-report".into())));
        std::process::exit(code);
    }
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

    // overrides: overrides.toml (`[rename.<group>] Old = "new"`, `[[patch]] file/old/new`) or the line format `<group> <old> <new>`
    let mut patches: Vec<(String, String, String, bool)> = Vec::new();
    if let Some(p) = get("--overrides") {
        if let Ok(s) = std::fs::read_to_string(&p) {
            if p.ends_with(".toml") {
                match s.parse::<toml::Table>() {
                    Ok(t) => {
                        if let Some(toml::Value::Table(r)) = t.get("rename") {
                            for (grp, v) in r {
                                let (Some(&g), toml::Value::Table(items)) = (ALL.iter().find(|&&g| gname(g) == grp.as_str()), v) else {
                                    eprintln!("overrides: unknown group {grp}");
                                    continue;
                                };
                                for (old, new) in items {
                                    if let Some(new) = new.as_str() {
                                        sh.overrides.insert((g, old.clone()), new.to_string());
                                        sh.user_overrides.insert((g, old.clone()));
                                    }
                                }
                            }
                        }
                        if let Some(toml::Value::Array(ps)) = t.get("patch") {
                            for pt in ps {
                                let f = |k: &str| pt.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
                                let all = pt.get("all").and_then(|v| v.as_bool()).unwrap_or(false);
                                patches.push((f("file"), f("old"), f("new"), all));
                            }
                        }
                    }
                    Err(e) => eprintln!("overrides {p}: {e}"),
                }
            } else {
                for l in s.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
                    let f: Vec<&str> = l.split_whitespace().collect();
                    if f.len() >= 3 {
                        if let Some(&g) = ALL.iter().find(|&&g| gname(g) == f[0]) {
                            sh.overrides.insert((g, f[1].to_string()), f[2].to_string());
                            sh.user_overrides.insert((g, f[1].to_string()));
                        }
                    }
                }
            }
        }
    }

    sh.ext_crates = external_crates(&root);
    // abbreviation dictionary (optional phase)
    let abbrev_dict = match get("--abbrev") {
        Some(p) => match std::fs::read_to_string(&p).map_err(|e| e.to_string()).and_then(|t| abbrev::parse(&t)) {
            Ok(d) => {
                sh.abbrev_on = true;
                Some(d)
            }
            Err(e) => {
                eprintln!("abbreviations {p}: {e}");
                std::process::exit(2);
            }
        },
        None => None,
    };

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

    let abbrev_plan = abbrev_dict.as_ref().map(|d| abbrev::plan(&mut sh, d));
    if abbrev_plan.is_some() {
        lap("abbreviations", &mut t);
    }
    let rels: Vec<String> = sources.iter().map(|(r, _)| r.clone()).collect();
    let resolved = resolve_collisions(&mut sh, &rels);
    lap("resolve", &mut t);

    // modules that glob import a module of another workspace crate (`pub use s3lite_config::internal::config::*;`)
    {
        let globs: Vec<(String, Vec<Vec<String>>)> = sh.globs_of.iter().map(|(f, g)| (f.clone(), g.clone())).collect();
        for (f, gs) in globs {
            let Some((c, mp)) = visit::module_of_file(&f) else { continue };
            for g in gs {
                if g.first().is_some_and(|n| n.starts_with("s3lite_")) {
                    let (c2, p2) = (g[0].clone(), g[1..].join("::"));
                    if sh.mod_paths.contains(&(c2.clone(), p2.clone())) {
                        sh.mod_globs.entry((c.clone(), mp.join("::"))).or_default().push((c2, p2));
                    }
                }
            }
        }
    }
    for (c, p) in sh.mod_paths.clone() {
        if let Some(last) = p.rsplit("::").next().filter(|l| !l.is_empty()) {
            sh.mods_named.entry((c.clone(), last.to_string())).or_default().push(p.clone());
        }
    }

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
    // hand patches that cannot be generalised (overrides.toml `[[patch]]`), applied to the renamed text
    for (file, old, new, all) in &patches {
        let cur = results.iter().position(|(r, _, _)| r == file);
        let text = match cur {
            Some(i) => results[i].2.clone(),
            None => match sources.iter().find(|(r, _)| r == file) {
                Some((_, s)) => s.clone(),
                None => match std::fs::read_to_string(root.join(file)) {
                    // a file that is not Rust source (the legacy name allowlist, a script)
                    Ok(s) => {
                        sources.push((file.clone(), s.clone()));
                        s
                    }
                    Err(_) => {
                        eprintln!("patch: file {file} not found");
                        continue;
                    }
                },
            },
        };
        let crlf = text.contains("\r\n");
        let to_crlf = |s: &str| s.replace("\r\n", "\n").replace('\n', "\r\n");
        let (old, new) = if crlf { (to_crlf(old), to_crlf(new)) } else { (old.clone(), new.clone()) };
        if !text.contains(old.as_str()) {
            eprintln!("patch: text not found in {file}: {old:?}");
            continue;
        }
        let patched = if *all { text.replace(old.as_str(), &new) } else { text.replacen(old.as_str(), &new, 1) };
        match cur {
            Some(i) => results[i].2 = patched,
            None => {
                let orig = sources.iter().find(|(r, _)| r == file).map(|(_, s)| s.clone()).unwrap();
                results.push((file.clone(), orig, patched));
            }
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
    let mut ma: Vec<String> = sh.macro_arms.iter().map(|(k, arms)| format!("{k}\t{:?}", arms.iter().map(|a| a.groups.iter().map(|(x, g)| format!("{x}={}", gname(*g))).collect::<Vec<_>>()).collect::<Vec<_>>())).collect();
    ma.sort();
    w("macro-args.txt", ma.join("\n"));
    if let Some(p) = &abbrev_plan {
        let (applied, skipped) = abbrev::report(p);
        w("abbrev-applied.tsv", applied);
        w("abbrev-skipped.tsv", skipped);
    }
    w("collisions.tsv", collisions);
    w("collisions-resolved.tsv", resolved.clone());
    w("missed-oracle.tsv", missed.clone());
    w("ambiguous.txt", sh.amb.iter().cloned().collect::<Vec<_>>().join("\n"));
    w("notes.txt", sh.notes.iter().cloned().collect::<Vec<_>>().join("\n"));
    w("wire-pins.tsv", sh.pins.join("\n"));
    w("macro-stringify.txt", sh.macro_stringify.iter().cloned().collect::<Vec<_>>().join("\n"));
    w("unparsed-files.txt", sh.unparsed_files.join("\n"));
    let mut ca: Vec<_> = sh.catchall.iter().collect();
    ca.sort();
    w("unresolved.txt", sh.unresolved.iter().cloned().collect::<Vec<_>>().join("
"));
    w("catchall.tsv", ca.iter().map(|(k, v)| format!("{k}\t{v}")).collect::<Vec<_>>().join("\n"));
    lap("write", &mut t);
    let ntype_pins = sh.pins.iter().filter(|p| p.starts_with("type")).count();
    let summary = format!(
        "files read: {}\nfiles changed: {}\nedits: {}\ndistinct renamed names: {}\n(group,name) renames: {}\ncollision groups: {}\nresolved scope collisions: {}\nwire pins: {} ({} fields/variants, {} types)\nformat inline args renamed: {}\noracle warnings read: {} (unknown sorts: {:?})\noracle definitions not edited: {}\nunparsed files (token fallback): {}\nambiguous: {}\nphase seconds: {:?}\ntotal: {:.1}s\n",
        sources.len(),
        results.len(),
        total_edits,
        distinct.len(),
        stats.len(),
        ncoll,
        resolved.lines().count(),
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
