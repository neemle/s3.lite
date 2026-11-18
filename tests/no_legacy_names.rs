//! Guard for the project name: the project is called s3.lite, so the two legacy product names must not appear in the tree
//! (file contents and path names) except inside the compatibility contracts listed in `arch/legacy_names_allowlist.txt`
//! (wire formats, on-disk names, environment variables, licence attribution).
//!
//! The words themselves are assembled from pieces in this file so that it never contains them. Rules, one per line, fields
//! separated by ` ## `: `<ID> ## <path regex> ## <token regex> ## <reason>`. The matches of the token regexes of every rule whose
//! path regex matches the file are removed from a line; if the line still contains one of the words it is a violation.
//! `EXEMPT ## <path regex> ## - ## <reason>` excludes whole files. Ids: K permanent contract, L licence, I infrastructure name
//! owned by the owner, T temporary (the reason carries an `expiry`).
//!
//! Ratchet: while `arch/legacy_names_baseline.json` exists the per-file count of remaining occurrences may only fall
//! (`LEGACY_NAMES_WRITE_BASELINE=1 cargo test --test no_legacy_names` rewrites it downwards). When the file is absent the guard is
//! strict: every remaining occurrence fails.
use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const MAX_FILE_BYTES: usize = 4 * 1024 * 1024;
const SKIP_DIRS: &[&str] = &["go-src", ".git", ".check", "node_modules", ".angular"];

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn words() -> Regex {
    Regex::new(&format!("(?i){}|{}", concat!("mi", "nio"), concat!("si", "lo"))).unwrap()
}

struct Rule {
    id: String,
    path: Regex,
    token: Regex,
    reason: String,
}

struct Allow {
    rules: Vec<Rule>,
    exempt: Vec<Regex>,
}

fn parse_allow(text: &str) -> Allow {
    let mut a = Allow { rules: Vec::new(), exempt: Vec::new() };
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split(" ## ").collect();
        assert!(f.len() == 4 && !f[3].trim().is_empty(), "allowlist line {}: need `ID ## path ## token ## reason`", n + 1);
        let path = Regex::new(f[1]).unwrap_or_else(|e| panic!("allowlist line {} path regex: {}", n + 1, e));
        if f[0] == "EXEMPT" {
            a.exempt.push(path);
            continue;
        }
        let token = Regex::new(f[2]).unwrap_or_else(|e| panic!("allowlist line {} token regex: {}", n + 1, e));
        a.rules.push(Rule { id: f[0].to_string(), path, token, reason: f[3].to_string() });
    }
    a
}

fn load_allow() -> Allow {
    parse_allow(&std::fs::read_to_string(root().join("arch/legacy_names_allowlist.txt")).unwrap())
}

/// Tracked and untracked-but-not-ignored files, relative with `/` separators.
fn git_files(root: &Path) -> Option<Vec<String>> {
    let out = std::process::Command::new("git")
        .args(["ls-files", "-z", "--cached", "--others", "--exclude-standard"])
        .current_dir(root)
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    Some(text.split('\0').filter(|s| !s.is_empty()).map(str::to_string).collect())
}

/// Minimal `.gitignore` reader for the walk fallback: `/path`, `dir/`, `*.ext`.
fn ignore_patterns(root: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(root.join(".gitignore")).unwrap_or_default();
    text.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && !l.starts_with('#')).collect()
}

fn glob(path: &str) -> Regex {
    Regex::new(&format!("^{}$", regex::escape(path).replace(r"\*", "[^/]*"))).unwrap()
}

fn ignored(rel: &str, pats: &[String]) -> bool {
    pats.iter().any(|p| match p.strip_prefix('/') {
        // anchored at the root: the path or one of its parent directories matches
        Some(abs) => {
            let g = glob(abs.trim_end_matches('/'));
            let parts: Vec<&str> = rel.split('/').collect();
            (1..=parts.len()).any(|n| g.is_match(&parts[..n].join("/")))
        }
        // `*.ext` / `name` / `dir/`: any path component matches
        None => {
            let g = glob(p.trim_end_matches('/'));
            rel.split('/').any(|c| g.is_match(c))
        }
    })
}

fn walk(root: &Path, directory: &Path, pats: &[String], out: &mut Vec<String>) {
    for e in std::fs::read_dir(directory).unwrap().flatten() {
        let p = e.path();
        let rel = p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let name = e.file_name().to_string_lossy().into_owned();
        if ignored(&rel, pats) || (p.is_dir() && (SKIP_DIRS.contains(&name.as_str()) || name.starts_with("target"))) {
            continue;
        }
        if p.is_dir() {
            walk(root, &p, pats, out);
        } else {
            out.push(rel);
        }
    }
}

fn list_files() -> Vec<String> {
    let root = root();
    let mut files = git_files(&root).unwrap_or_else(|| {
        let mut v = Vec::new();
        walk(&root, &root, &ignore_patterns(&root), &mut v);
        v
    });
    files.retain(|f| root.join(f).is_file());
    files.sort();
    files.dedup();
    files
}

/// Number of occurrences of the two words left in `line` after removing the allowed spans of `rules`.
fn residual(line: &str, rules: &[&Rule], w: &Regex) -> usize {
    if !w.is_match(line) {
        return 0;
    }
    let mut rest = line.to_string();
    for r in rules {
        rest = r.token.replace_all(&rest, " ").into_owned();
    }
    w.find_iter(&rest).count()
}

struct Scan {
    files: BTreeMap<String, usize>,
    paths: Vec<String>,
    lines: BTreeMap<String, Vec<(usize, String)>>,
    hits: BTreeMap<String, usize>,
    scanned: usize,
}

fn scan_text(path: &str, text: &str, rules: &[&Rule], w: &Regex, s: &mut Scan) {
    let mut n = 0;
    for (i, line) in text.lines().enumerate() {
        let c = residual(line, rules, w);
        if c > 0 {
            n += c;
            s.lines.entry(path.to_string()).or_default().push((i + 1, line.trim().chars().take(160).collect()));
        }
    }
    if n > 0 {
        s.files.insert(path.to_string(), n);
    }
}

fn count_rule_hits(text: &str, rules: &[&Rule], s: &mut Scan) {
    for r in rules {
        let k = r.token.find_iter(text).count();
        if k > 0 {
            *s.hits.entry(r.id.clone()).or_default() += k;
        }
    }
}

fn scan_all(allow: &Allow) -> Scan {
    let w = words();
    let mut s = Scan { files: BTreeMap::new(), paths: Vec::new(), lines: BTreeMap::new(), hits: BTreeMap::new(), scanned: 0 };
    for path in list_files() {
        if allow.exempt.iter().any(|e| e.is_match(&path)) {
            continue;
        }
        if w.is_match(&path) {
            s.paths.push(path.clone());
        }
        let Ok(bytes) = std::fs::read(root().join(&path)) else { continue };
        if bytes.len() > MAX_FILE_BYTES || bytes.contains(&0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else { continue };
        s.scanned += 1;
        let rules: Vec<&Rule> = allow.rules.iter().filter(|r| r.path.is_match(&path)).collect();
        count_rule_hits(&text, &rules, &mut s);
        scan_text(&path, &text, &rules, &w, &mut s);
    }
    s
}

fn baseline_path() -> PathBuf {
    root().join("arch/legacy_names_baseline.json")
}

fn read_baseline() -> Option<(BTreeMap<String, usize>, Vec<String>)> {
    let text = std::fs::read_to_string(baseline_path()).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let files = v["files"].as_object().unwrap().iter().map(|(k, n)| (k.clone(), n.as_u64().unwrap() as usize)).collect();
    let paths = v["paths"].as_array().unwrap().iter().map(|p| p.as_str().unwrap().to_string()).collect();
    Some((files, paths))
}

fn write_baseline(s: &Scan) {
    let v = serde_json::json!({ "files": s.files, "paths": s.paths });
    let mut text = serde_json::to_string_pretty(&v).unwrap();
    text.push('\n');
    std::fs::write(baseline_path(), text).unwrap();
}

fn strict_report(s: &Scan) -> Vec<String> {
    let mut bad: Vec<String> = s.paths.iter().map(|p| format!("path name: {}", p)).collect();
    for (p, ls) in &s.lines {
        bad.extend(ls.iter().take(3).map(|(i, l)| format!("{}:{}: {}", p, i, l)));
    }
    bad
}

fn ratchet_report(s: &Scan, files: &BTreeMap<String, usize>, paths: &[String]) -> Vec<String> {
    let mut bad = Vec::new();
    for (p, n) in &s.files {
        let allowed = files.get(p).copied().unwrap_or(0);
        if *n > allowed {
            let first = s.lines[p].first().map(|(i, l)| format!("{}:{}: {}", p, i, l)).unwrap_or_default();
            bad.push(format!("{} has {} legacy-name occurrences, baseline {}; first: {}", p, n, allowed, first));
        }
    }
    bad.extend(s.paths.iter().filter(|p| !paths.contains(p)).map(|p| format!("new path name with a legacy name: {}", p)));
    bad
}

#[test]
fn legacy_names_stay_out_of_the_tree() {
    let allow = load_allow();
    let s = scan_all(&allow);
    assert!(s.scanned > 1000, "scan found only {} text files", s.scanned);
    let total: usize = s.files.values().sum();
    if std::env::var("LEGACY_NAMES_WRITE_BASELINE").is_ok() && baseline_path().exists() {
        let old: usize = read_baseline().map(|(f, _)| f.values().sum()).unwrap_or(usize::MAX);
        assert!(total <= old || std::env::var("LEGACY_NAMES_ALLOW_GROWTH").is_ok(), "baseline would grow: {} > {}", total, old);
        write_baseline(&s);
        return;
    }
    let bad = match read_baseline() {
        Some((files, paths)) => ratchet_report(&s, &files, &paths),
        None => strict_report(&s),
    };
    assert!(bad.is_empty(), "legacy names found ({} occurrences in {} files):\n{}", total, s.files.len(), bad.join("\n"));
}

#[test]
fn allowlist_has_no_stale_or_duplicate_rules() {
    let allow = load_allow();
    let s = scan_all(&allow);
    let mut seen = std::collections::BTreeSet::new();
    for r in &allow.rules {
        assert!(seen.insert(r.id.clone()), "duplicate rule id {}", r.id);
        assert!(!r.id.starts_with('T') || r.reason.contains("expiry"), "temporary rule {} needs an `expiry` in its reason", r.id);
        assert!(s.hits.contains_key(&r.id), "rule {} ({}) matches nothing: remove it", r.id, r.reason);
    }
}

#[test]
fn ratchet_baseline_reports_improvements() {
    let Some((files, paths)) = read_baseline() else { return };
    let s = scan_all(&load_allow());
    let better = s.files.iter().filter(|(p, n)| files.get(*p).is_some_and(|b| *n < b)).count();
    let gone = files.keys().filter(|p| !s.files.contains_key(*p)).count() + paths.iter().filter(|p| !s.paths.contains(p)).count();
    if better + gone > 0 {
        println!("improved: {} files fewer occurrences, {} files or paths clean; ratchet down with LEGACY_NAMES_WRITE_BASELINE=1", better, gone);
    }
}

#[test]
fn allowlist_accepts_contracts_and_rejects_brand_text() {
    let allow = load_allow();
    let w = words();
    let m = concat!("mi", "nio");
    let s = concat!("si", "lo");
    let rules_for = |p: &str| allow.rules.iter().filter(|r| r.path.is_match(p)).collect::<Vec<_>>();
    let good = [
        format!("x-{m}-source-mtime"),
        format!("GET /{m}/admin/v3/info"),
        format!(".{m}.sys/format.json"),
        format!("arn:{m}:sqs::1:webhook"),
        format!("// Copyright (c) 2015-2024 {}, Inc.", concat!("Mi", "nIO")),
    ];
    for line in &good {
        assert_eq!(residual(line, &rules_for("src/cmd/x.rs"), &w), 0, "{} must pass", line);
    }
    // the legacy variable names are an allowed contract in the ops scripts only, never in the sources
    let var = format!("{}_ROOT_USER", m.to_uppercase());
    assert_eq!(residual(&var, &rules_for("scripts/ops_smoke.sh"), &w), 0, "{} must pass in scripts", var);
    assert!(residual(&var, &rules_for("crates/s3lite-api/src/x.rs"), &w) > 0, "{} must fail in sources", var);
    let bad = [
        format!("// {} server", concat!("Mi", "nIO")),
        format!("{m}MetaBucket"),
        format!("let c = {m}::Core::new();"),
        format!("use crate::{m}_go as {m};"),
        format!("the {s} crate"),
        format!("{}::bootstrap", s),
    ];
    for line in &bad {
        assert!(residual(line, &rules_for("src/cmd/x.rs"), &w) > 0, "{} must fail", line);
    }
}

#[test]
fn rule_parser_rejects_incomplete_lines() {
    let r = std::panic::catch_unwind(|| parse_allow("K99 ## .* ## x"));
    assert!(r.is_err());
    let a = parse_allow("# comment\n\nEXEMPT ## ^a/ ## - ## why\nK01 ## .* ## foo ## why\n");
    assert_eq!((a.rules.len(), a.exempt.len()), (1, 1));
    assert_eq!(a.rules[0].id, "K01");
}

#[test]
fn ignore_patterns_cover_the_walk_fallback() {
    let pats = vec!["/target*/".to_string(), "*.log".to_string(), "node_modules/".to_string(), "/shim-*.json".to_string(), "/go-src/".to_string()];
    assert!(ignored("target-x/debug/a", &pats));
    assert!(ignored("a/b.log", &pats));
    assert!(ignored("web/app/node_modules/x", &pats));
    assert!(ignored("shim-slices.json", &pats));
    assert!(ignored("go-src/a.go", &pats));
    assert!(!ignored("src/lib.rs", &pats));
}

/// `cargo test --test no_legacy_names -- --ignored --nocapture` prints rule usage and the largest offenders.
#[test]
#[ignore]
fn legacy_names_report() {
    let allow = load_allow();
    let s = scan_all(&allow);
    for r in &allow.rules {
        println!("{:5} {:7} {}", r.id, s.hits.get(&r.id).copied().unwrap_or(0), r.reason);
    }
    let mut top: Vec<_> = s.files.iter().collect();
    top.sort_by(|a, b| b.1.cmp(a.1));
    for (p, n) in top.iter().take(40) {
        println!("{:6} {}", n, p);
    }
    println!("total {} in {} files, {} path names", s.files.values().sum::<usize>(), s.files.len(), s.paths.len());
}
