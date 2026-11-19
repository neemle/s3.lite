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
    let mut allow = Allow { rules: Vec::new(), exempt: Vec::new() };
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split(" ## ").collect();
        assert!(f.len() == 4 && !f[3].trim().is_empty(), "allowlist line {}: need `ID ## path ## token ## reason`", n + 1);
        let path = Regex::new(f[1]).unwrap_or_else(|error| panic!("allowlist line {} path regex: {}", n + 1, error));
        if f[0] == "EXEMPT" {
            allow.exempt.push(path);
            continue;
        }
        let token = Regex::new(f[2]).unwrap_or_else(|error| panic!("allowlist line {} token regex: {}", n + 1, error));
        allow.rules.push(Rule { id: f[0].to_string(), path, token, reason: f[3].to_string() });
    }
    allow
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
    Some(text.split('\0').filter(|part| !part.is_empty()).map(str::to_string).collect())
}

/// Minimal `.gitignore` reader for the walk fallback: `/path`, `dir/`, `*.ext`.
fn ignore_patterns(root: &Path) -> Vec<String> {
    let gitignore = std::fs::read_to_string(root.join(".gitignore")).unwrap_or_default();
    gitignore.lines().map(|test_text| test_text.trim().to_string()).filter(|test_text| !test_text.is_empty() && !test_text.starts_with('#')).collect()
}

fn glob(path: &str) -> Regex {
    Regex::new(&format!("^{}$", regex::escape(path).replace(r"\*", "[^/]*"))).unwrap()
}

fn ignored(rel: &str, pats: &[String]) -> bool {
    pats.iter().any(|pat| match pat.strip_prefix('/') {
        // anchored at the root: the path or one of its parent directories matches
        Some(abs) => {
            let regex = glob(abs.trim_end_matches('/'));
            let parts: Vec<&str> = rel.split('/').collect();
            (1..=parts.len()).any(|n| regex.is_match(&parts[..n].join("/")))
        }
        // `*.ext` / `name` / `dir/`: any path component matches
        None => {
            let regex = glob(pat.trim_end_matches('/'));
            rel.split('/').any(|test_rel| regex.is_match(test_rel))
        }
    })
}

fn walk(root: &Path, directory: &Path, pats: &[String], out: &mut Vec<String>) {
    for dir in std::fs::read_dir(directory).unwrap().flatten() {
        let path = dir.path();
        let rel = path.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let name = dir.file_name().to_string_lossy().into_owned();
        if ignored(&rel, pats) || (path.is_dir() && (SKIP_DIRS.contains(&name.as_str()) || name.starts_with("target"))) {
            continue;
        }
        if path.is_dir() {
            walk(root, &path, pats, out);
        } else {
            out.push(rel);
        }
    }
}

fn list_files() -> Vec<String> {
    let root = root();
    let mut files = git_files(&root).unwrap_or_else(|| {
        let mut walked = Vec::new();
        walk(&root, &root, &ignore_patterns(&root), &mut walked);
        walked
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
    for rule in rules {
        rest = rule.token.replace_all(&rest, " ").into_owned();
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

fn scan_text(path: &str, text: &str, rules: &[&Rule], w: &Regex, scan: &mut Scan) {
    let mut n = 0;
    for (i, line) in text.lines().enumerate() {
        let test_residual = residual(line, rules, w);
        if test_residual > 0 {
            n += test_residual;
            scan.lines.entry(path.to_string()).or_default().push((i + 1, line.trim().chars().take(160).collect()));
        }
    }
    if n > 0 {
        scan.files.insert(path.to_string(), n);
    }
}

fn count_rule_hits(text: &str, rules: &[&Rule], scan: &mut Scan) {
    for rule in rules {
        let k = rule.token.find_iter(text).count();
        if k > 0 {
            *scan.hits.entry(rule.id.clone()).or_default() += k;
        }
    }
}

fn scan_all(allow: &Allow) -> Scan {
    let w = words();
    let mut scan = Scan { files: BTreeMap::new(), paths: Vec::new(), lines: BTreeMap::new(), hits: BTreeMap::new(), scanned: 0 };
    for path in list_files() {
        if allow.exempt.iter().any(|entry| entry.is_match(&path)) {
            continue;
        }
        if w.is_match(&path) {
            scan.paths.push(path.clone());
        }
        let Ok(bytes) = std::fs::read(root().join(&path)) else { continue };
        if bytes.len() > MAX_FILE_BYTES || bytes.contains(&0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else { continue };
        scan.scanned += 1;
        let rules: Vec<&Rule> = allow.rules.iter().filter(|rule| rule.path.is_match(&path)).collect();
        count_rule_hits(&text, &rules, &mut scan);
        scan_text(&path, &text, &rules, &w, &mut scan);
    }
    scan
}

fn baseline_path() -> PathBuf {
    root().join("arch/legacy_names_baseline.json")
}

fn read_baseline() -> Option<(BTreeMap<String, usize>, Vec<String>)> {
    let text = std::fs::read_to_string(baseline_path()).ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    let files = parsed["files"].as_object().unwrap().iter().map(|(k, n)| (k.clone(), n.as_u64().unwrap() as usize)).collect();
    let paths = parsed["paths"].as_array().unwrap().iter().map(|path| path.as_str().unwrap().to_string()).collect();
    Some((files, paths))
}

fn write_baseline(scan: &Scan) {
    let value = serde_json::json!({ "files": scan.files, "paths": scan.paths });
    let mut text = serde_json::to_string_pretty(&value).unwrap();
    text.push('\n');
    std::fs::write(baseline_path(), text).unwrap();
}

fn strict_report(scan: &Scan) -> Vec<String> {
    let mut bad: Vec<String> = scan.paths.iter().map(|path| format!("path name: {}", path)).collect();
    for (path, ls) in &scan.lines {
        bad.extend(ls.iter().take(3).map(|(i, extend)| format!("{}:{}: {}", path, i, extend)));
    }
    bad
}

fn ratchet_report(scan: &Scan, files: &BTreeMap<String, usize>, paths: &[String]) -> Vec<String> {
    let mut bad = Vec::new();
    for (file, n) in &scan.files {
        let allowed = files.get(file).copied().unwrap_or(0);
        if *n > allowed {
            let first = scan.lines[file].first().map(|(i, line_text)| format!("{}:{}: {}", file, i, line_text)).unwrap_or_default();
            bad.push(format!("{} has {} legacy-name occurrences, baseline {}; first: {}", file, n, allowed, first));
        }
    }
    bad.extend(scan.paths.iter().filter(|file| !paths.contains(file)).map(|file| format!("new path name with a legacy name: {}", file)));
    bad
}

#[test]
fn legacy_names_stay_out_of_the_tree() {
    let allow = load_allow();
    let scan = scan_all(&allow);
    assert!(scan.scanned > 1000, "scan found only {} text files", scan.scanned);
    let total: usize = scan.files.values().sum();
    if std::env::var("LEGACY_NAMES_WRITE_BASELINE").is_ok() && baseline_path().exists() {
        let old: usize = read_baseline().map(|(f, _)| f.values().sum()).unwrap_or(usize::MAX);
        assert!(total <= old || std::env::var("LEGACY_NAMES_ALLOW_GROWTH").is_ok(), "baseline would grow: {} > {}", total, old);
        write_baseline(&scan);
        return;
    }
    let bad = match read_baseline() {
        Some((files, paths)) => ratchet_report(&scan, &files, &paths),
        None => strict_report(&scan),
    };
    assert!(bad.is_empty(), "legacy names found ({} occurrences in {} files):\n{}", total, scan.files.len(), bad.join("\n"));
}

#[test]
fn allowlist_has_no_stale_or_duplicate_rules() {
    let allow = load_allow();
    let scan = scan_all(&allow);
    let mut seen = std::collections::BTreeSet::new();
    for rule in &allow.rules {
        assert!(seen.insert(rule.id.clone()), "duplicate rule id {}", rule.id);
        assert!(!rule.id.starts_with('T') || rule.reason.contains("expiry"), "temporary rule {} needs an `expiry` in its reason", rule.id);
        assert!(scan.hits.contains_key(&rule.id), "rule {} ({}) matches nothing: remove it", rule.id, rule.reason);
    }
}

#[test]
fn ratchet_baseline_reports_improvements() {
    let Some((files, paths)) = read_baseline() else { return };
    let scan = scan_all(&load_allow());
    let better = scan.files.iter().filter(|(file, n)| files.get(*file).is_some_and(|baseline| *n < baseline)).count();
    let gone = files.keys().filter(|file| !scan.files.contains_key(*file)).count() + paths.iter().filter(|file| !scan.paths.contains(file)).count();
    if better + gone > 0 {
        println!("improved: {} files fewer occurrences, {} files or paths clean; ratchet down with LEGACY_NAMES_WRITE_BASELINE=1", better, gone);
    }
}

#[test]
fn allowlist_accepts_contracts_and_rejects_brand_text() {
    let allow = load_allow();
    let w = words();
    let legacy_word = concat!("mi", "nio");
    let other_word = concat!("si", "lo");
    let rules_for = |path: &str| allow.rules.iter().filter(|rule| rule.path.is_match(path)).collect::<Vec<_>>();
    let good = [
        format!("x-{legacy_word}-source-mtime"),
        format!("GET /{legacy_word}/admin/v3/info"),
        format!(".{legacy_word}.sys/format.json"),
        format!("arn:{legacy_word}:sqs::1:webhook"),
        format!("// Copyright (c) 2015-2024 {}, Inc.", concat!("Mi", "nIO")),
    ];
    for line in &good {
        assert_eq!(residual(line, &rules_for("src/cmd/x.rs"), &w), 0, "{} must pass", line);
    }
    // the legacy variable names are an allowed contract in the ops scripts only, never in the sources
    let var = format!("{}_ROOT_USER", legacy_word.to_uppercase());
    assert_eq!(residual(&var, &rules_for("scripts/ops_smoke.sh"), &w), 0, "{} must pass in scripts", var);
    assert!(residual(&var, &rules_for("crates/s3lite-api/src/x.rs"), &w) > 0, "{} must fail in sources", var);
    let bad = [
        format!("// {} server", concat!("Mi", "nIO")),
        format!("{legacy_word}MetaBucket"),
        format!("let c = {legacy_word}::Core::new();"),
        format!("use crate::{legacy_word}_go as {legacy_word};"),
        format!("the {other_word} crate"),
        format!("{}::bootstrap", other_word),
    ];
    for line in &bad {
        assert!(residual(line, &rules_for("src/cmd/x.rs"), &w) > 0, "{} must fail", line);
    }
}

#[test]
fn rule_parser_rejects_incomplete_lines() {
    let test_catch_unwind = std::panic::catch_unwind(|| parse_allow("K99 ## .* ## x"));
    assert!(test_catch_unwind.is_err());
    let allow = parse_allow("# comment\n\nEXEMPT ## ^a/ ## - ## why\nK01 ## .* ## foo ## why\n");
    assert_eq!((allow.rules.len(), allow.exempt.len()), (1, 1));
    assert_eq!(allow.rules[0].id, "K01");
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
    let scan = scan_all(&allow);
    for rule in &allow.rules {
        println!("{:5} {:7} {}", rule.id, scan.hits.get(&rule.id).copied().unwrap_or(0), rule.reason);
    }
    let mut top: Vec<_> = scan.files.iter().collect();
    top.sort_by(|test_top, rhs| rhs.1.cmp(test_top.1));
    for (file, n) in top.iter().take(40) {
        println!("{:6} {}", n, file);
    }
    println!("total {} in {} files, {} path names", scan.files.values().sum::<usize>(), scan.files.len(), scan.paths.len());
}
