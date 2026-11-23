use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use crate::constants::{MAX_FILE_BYTES, SKIP_DIRS};
use crate::rule::Rule;
use crate::allow::Allow;
use crate::scan::Scan;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

pub(super) fn words() -> Regex {
    Regex::new(&format!("(?i){}|{}", concat!("mi", "nio"), concat!("si", "lo"))).unwrap()
}

pub(super) fn parse_allow(text: &str) -> Allow {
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

pub(super) fn load_allow() -> Allow {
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

pub(super) fn ignored(rel: &str, pats: &[String]) -> bool {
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
pub(super) fn residual(line: &str, rules: &[&Rule], w: &Regex) -> usize {
    if !w.is_match(line) {
        return 0;
    }
    let mut rest = line.to_string();
    for rule in rules {
        rest = rule.token.replace_all(&rest, " ").into_owned();
    }
    w.find_iter(&rest).count()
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

pub(super) fn scan_all(allow: &Allow) -> Scan {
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
