//! Census of the process-wide mutable statics ("globals") and of every reference to process-wide state.
//!
//! What is counted, in non-test source only (not under `tests/` or `<unit>_tests/`, not `tests.rs`, `*_test.rs`,
//! `*_tests.rs`, not behind the first `#[cfg(test)]`):
//! * statics: module-level `static` items that hold mutable or lazily built state (sync cells, atomics, `Lazy` values
//!   behind a `global*` name, `Svc` slots, channels) and every static listed in `scripts/appstate/map.json`. Constant tables
//!   are not state and not counted.
//! * global_uses: references to a name that is, or was (map.json), such a static.
//! * accessor_uses: `app()` calls.
//!
//! The allow-list (`scripts/appstate/allowlist.json`) names the statics that may stay process-wide, each group with its
//! reason; an allowed static and the references to it are not counted. An entry that matches no static is stale.

use regex::Regex;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use crate::{files, json, scan};

pub mod cli;

const ROOTS: [&str; 4] = ["crates", "src", "tests", "examples"];
const SKIP: [&str; 6] = ["target", ".git", "node_modules", "web", "vendor", ".check"];
const GLOBAL_NAMES: [&str; 3] = ["global", "Global", "GLOBAL_"];

pub struct State {
    pub file: String,
    pub name: String,
    pub ty: String,
    pub span: (usize, usize),
}

/// (file, name) of an allow-list entry -> the reason.
pub type Allow = BTreeMap<(String, String), String>;
/// file -> blanked code that is not test code.
pub type Sources = BTreeMap<String, String>;
pub type Counts = BTreeMap<String, u64>;

fn global_name(name: &str) -> bool {
    GLOBAL_NAMES.iter().any(|p| name.starts_with(p))
}

pub fn is_state(name: &str, ty: &str) -> bool {
    let has = |pattern: &str| Regex::new(pattern).expect("pattern").is_match(ty);
    if has(r"\b(Regex|MetricDescriptor|SingleHandler|StreamTypeHandler|KVS|HelpKVS|SigningMethod)\b") {
        return false;
    }
    if has(r"\b(RwLock|Mutex|Atomic\w*|ArcSwap\w*|Svc|OnceCell|OnceLock|Once|mpsc|oneshot|watch|broadcast|Semaphore|Notify|PubSub|Cell|Singleton|CancellationToken)\b") {
        return true;
    }
    has(r"\b(Lazy|LazyLock)\b") && global_name(name)
}

pub fn kind_of(ty: &str) -> &'static str {
    let ty: String = ty.split_whitespace().collect();
    ["Svc<", "AtomicPointer", "ArcSwap", "RwLock", "Mutex", "Atomic", "mpsc", "Once", "Lazy<Arc<", "Lazy<", "LazyLock<"]
        .into_iter()
        .find(|k| ty.contains(k))
        .map_or("other", |k| k.trim_end_matches('<'))
}

/// The names of the statics of `map.json`.
pub fn load_map(root: &Path) -> Result<BTreeSet<String>, String> {
    let Some(doc) = json::load(&root.join("scripts/appstate/map.json"))? else { return Ok(BTreeSet::new()) };
    match doc.as_object().ok_or("map.json is not an object")?.get("statics") {
        None => Ok(BTreeSet::new()),
        Some(s) => Ok(s.as_object().ok_or("map.json: statics is not an object")?.keys().cloned().collect()),
    }
}

pub fn load_allow(root: &Path) -> Result<Allow, String> {
    let mut out = Allow::new();
    let Some(doc) = json::load(&root.join("scripts/appstate/allowlist.json"))? else { return Ok(out) };
    let bad = |what: &str| format!("allowlist.json: {what}");
    let groups = match doc.as_object().ok_or_else(|| bad("not an object"))?.get("allow") {
        None => return Ok(out),
        Some(groups) => groups.as_array().ok_or_else(|| bad("allow is not a list"))?,
    };
    for group in groups {
        let reason = group.get("reason").and_then(Value::as_str).ok_or_else(|| bad("a group without reason"))?;
        let listed = group.get("files").and_then(Value::as_object).ok_or_else(|| bad("a group without files"))?;
        for (file, names) in listed {
            for name in names.as_array().ok_or_else(|| bad("names are not a list"))? {
                let name = name.as_str().ok_or_else(|| bad("a name is not a string"))?;
                out.insert((file.clone(), name.to_string()), reason.to_string());
            }
        }
    }
    Ok(out)
}

/// Every counted-or-allowed static of the tree, with the non-test code of every source file.
pub fn collect(root: &Path) -> Result<(Sources, Vec<State>), String> {
    let listed = load_map(root)?;
    let (mut sources, mut statics) = (Sources::new(), Vec::new());
    for top in ROOTS {
        let base = root.join(top);
        if !base.is_dir() {
            continue;
        }
        for path in files::rust_files(&base, &|dir| SKIP.contains(&dir))? {
            let rel = path.strip_prefix(root).expect("below the root").to_string_lossy().replace('\\', "/");
            if scan::is_test_path(&rel) {
                continue;
            }
            let text = String::from_utf8_lossy(&files::read(&path)?).into_owned();
            let blanked = scan::blank(&text);
            let code = scan::non_test_code(&blanked);
            for s in scan::module_statics(&text, &blanked) {
                if s.start < code.len() && (listed.contains(&s.name) || is_state(&s.name, &s.ty)) {
                    let ty = s.ty.split_whitespace().collect::<Vec<_>>().join(" ");
                    statics.push(State { file: rel.clone(), name: s.name, ty, span: (s.start, s.end) });
                }
            }
            sources.insert(rel, code);
        }
    }
    Ok((sources, statics))
}

/// (counted, allowed, stale): the statics split by the allow-list, and the entries that match no static.
pub fn split_allowed(statics: Vec<State>, allow: &Allow) -> (Vec<State>, Vec<State>, Vec<(String, String)>) {
    let found: HashSet<(String, String)> = statics.iter().map(|s| (s.file.clone(), s.name.clone())).collect();
    let stale = allow.keys().filter(|k| !found.contains(k)).cloned().collect();
    let (allowed, counted) = statics.into_iter().partition(|s| allow.contains_key(&(s.file.clone(), s.name.clone())));
    (counted, allowed, stale)
}

/// References to state statics per file, `app()` calls per file, references per name.
///
/// A name that an allowed static of the same file also carries is not counted there.
pub fn count_uses(sources: &Sources, statics: &[State], allowed: &[State], listed: &BTreeSet<String>) -> (Counts, Counts, Counts) {
    let own: HashSet<(&str, &str)> = allowed.iter().map(|a| (a.file.as_str(), a.name.as_str())).collect();
    // name -> the crate that owns it, `None` when map.json names it: then every crate's reference counts
    let mut names: HashMap<&str, Option<&str>> = statics.iter().map(|s| (s.name.as_str(), Some(scan::crate_of(&s.file)))).collect();
    names.extend(listed.iter().map(|n| (n.as_str(), None)));
    let mut spans: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
    for s in statics {
        spans.entry(&s.file).or_default().push(s.span);
    }
    let (mut uses, mut accessor, mut per_name) = (Counts::new(), Counts::new(), Counts::new());
    let app = Regex::new(r"\bapp\(\)").expect("pattern");
    let ident = Regex::new(r"[A-Za-z_]\w*").expect("pattern");
    for (rel, code) in sources {
        let krate = scan::crate_of(rel);
        let calls = app.find_iter(code).filter(|m| !code[..m.start()].ends_with("fn ")).count() as u64;
        if calls > 0 {
            accessor.insert(rel.clone(), calls);
        }
        for m in ident.find_iter(code) {
            let name = m.as_str();
            let Some(owner) = names.get(name) else { continue };
            if own.contains(&(rel.as_str(), name)) || (owner.is_some_and(|o| o != krate) && !global_name(name)) {
                continue;
            }
            if spans.get(rel.as_str()).is_some_and(|s| s.iter().any(|&(a, b)| a <= m.start() && m.start() < b)) {
                continue;
            }
            *uses.entry(rel.clone()).or_default() += 1;
            *per_name.entry(name.to_string()).or_default() += 1;
        }
    }
    (uses, accessor, per_name)
}

pub struct Summary {
    /// statics, global_uses, accessor_uses, refs: each a count per file.
    pub blocks: [(&'static str, Counts); 4],
    pub statics: Vec<State>,
    pub per_name: Counts,
    pub allowed: usize,
    pub stale: Vec<(String, String)>,
}

pub fn total(counts: &Counts) -> u64 {
    counts.values().sum()
}

pub fn by_crate(counts: &Counts) -> Counts {
    let mut out = Counts::new();
    for (file, n) in counts {
        *out.entry(scan::crate_of(file).to_string()).or_default() += n;
    }
    out
}

pub fn summarize(root: &Path) -> Result<Summary, String> {
    let (sources, every) = collect(root)?;
    let (statics, allowed, stale) = split_allowed(every, &load_allow(root)?);
    let (uses, accessor, per_name) = count_uses(&sources, &statics, &allowed, &load_map(root)?);
    let mut per_file = Counts::new();
    for s in &statics {
        *per_file.entry(s.file.clone()).or_default() += 1;
    }
    let mut refs = per_file.clone();
    for (file, n) in uses.iter().chain(&accessor) {
        *refs.entry(file.clone()).or_default() += n;
    }
    let blocks = [("statics", per_file), ("global_uses", uses), ("accessor_uses", accessor), ("refs", refs)];
    Ok(Summary { blocks, statics, per_name, allowed: allowed.len(), stale })
}

fn number(value: Option<&Value>, what: &str) -> Result<f64, String> {
    value.and_then(Value::as_f64).ok_or_else(|| format!("baseline: {what} is not a number"))
}

/// The regressions of `current` over the baseline (none: the ratchet holds); without `per_file` the totals only.
pub fn compare(base: &Value, current: &[(&str, Counts)], per_file: bool) -> Result<Vec<String>, String> {
    let mut messages = Vec::new();
    for (key, counts) in current.iter().filter(|(k, _)| *k != "accessor_uses") {
        let block = base.get(*key).ok_or_else(|| format!("baseline: no {key}"))?;
        let (now, before) = (total(counts), number(block.get("total"), key)?);
        if now as f64 > before {
            messages.push(format!("{key}: {now} > baseline {before}"));
        }
        if !per_file {
            continue;
        }
        let files = block.get("by_file").and_then(Value::as_object).ok_or_else(|| format!("baseline: {key} has no by_file"))?;
        for (file, &now) in counts {
            let before = match files.get(file) {
                None => 0.0,
                some => number(some, file)?,
            };
            if now as f64 > before {
                messages.push(format!("{key}: {file} has {now} (baseline {before})"));
            }
        }
    }
    Ok(messages)
}

#[cfg(test)]
mod tests;
