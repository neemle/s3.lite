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
use std::path::{Path, PathBuf};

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
/// (references per file, `app()` calls per file, references per name)
pub type Uses = (Counts, Counts, Counts);

fn global_name(name: &str) -> bool {
    GLOBAL_NAMES.iter().any(|prefix| name.starts_with(prefix))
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
        .find(|kind| ty.contains(kind))
        .map_or("other", |kind| kind.trim_end_matches('<'))
}

/// The names of the statics of `map.json`.
pub fn load_map(root: &Path) -> Result<BTreeSet<String>, String> {
    let Some(doc) = json::load(&root.join("scripts/appstate/map.json"))? else { return Ok(BTreeSet::new()) };
    match doc.as_object().ok_or("map.json is not an object")?.get("statics") {
        None => Ok(BTreeSet::new()),
        Some(statics) => Ok(statics.as_object().ok_or("map.json: statics is not an object")?.keys().cloned().collect()),
    }
}

pub fn load_allow(root: &Path) -> Result<Allow, String> {
    let mut out = Allow::new();
    let Some(doc) = json::load(&root.join("scripts/appstate/allowlist.json"))? else { return Ok(out) };
    let top = doc.as_object().ok_or("allowlist.json: not an object")?;
    let Some(groups) = top.get("allow") else { return Ok(out) };
    for group in groups.as_array().ok_or("allowlist.json: allow is not a list")? {
        add_group(&mut out, group)?;
    }
    Ok(out)
}

fn add_group(out: &mut Allow, group: &Value) -> Result<(), String> {
    let bad = |what: &str| format!("allowlist.json: {what}");
    let reason = group.get("reason").and_then(Value::as_str).ok_or_else(|| bad("a group without reason"))?;
    let listed = group.get("files").and_then(Value::as_object).ok_or_else(|| bad("a group without files"))?;
    for (file, names) in listed {
        for name in names.as_array().ok_or_else(|| bad("names are not a list"))? {
            let name = name.as_str().ok_or_else(|| bad("a name is not a string"))?;
            out.insert((file.clone(), name.to_string()), reason.to_string());
        }
    }
    Ok(())
}

/// (path from the root, path) of every source file that is not test code by its path.
fn sources_of(root: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let mut out = Vec::new();
    for base in ROOTS.iter().map(|top| root.join(top)).filter(|base| base.is_dir()) {
        for path in files::rust_files(&base, &|dir| SKIP.contains(&dir))? {
            let rel = path.strip_prefix(root).expect("below the root").to_string_lossy().replace('\\', "/");
            out.push((rel, path));
        }
    }
    out.retain(|(rel, _)| !scan::is_test_path(rel));
    Ok(out)
}

/// The non-test code of one source file and its counted-or-allowed statics.
fn read_source(rel: &str, path: &Path, listed: &BTreeSet<String>) -> Result<(String, Vec<State>), String> {
    let text = String::from_utf8_lossy(&files::read(path)?).into_owned();
    let blanked = scan::blank(&text);
    let code = scan::non_test_code(&blanked);
    let statics = scan::module_statics(&text, &blanked)
        .into_iter()
        .filter(|item| item.start < code.len() && (listed.contains(&item.name) || is_state(&item.name, &item.ty)))
        .map(|item| State {
            file: rel.to_string(),
            ty: item.ty.split_whitespace().collect::<Vec<_>>().join(" "),
            span: (item.start, item.end),
            name: item.name,
        })
        .collect();
    Ok((code, statics))
}

/// Every counted-or-allowed static of the tree, with the non-test code of every source file.
pub fn collect(root: &Path) -> Result<(Sources, Vec<State>), String> {
    let listed = load_map(root)?;
    let (mut sources, mut statics) = (Sources::new(), Vec::new());
    for (rel, path) in sources_of(root)? {
        let (code, found) = read_source(&rel, &path, &listed)?;
        statics.extend(found);
        sources.insert(rel, code);
    }
    Ok((sources, statics))
}

/// (counted, allowed, stale): the statics split by the allow-list, and the entries that match no static.
pub fn split_allowed(statics: Vec<State>, allow: &Allow) -> (Vec<State>, Vec<State>, Vec<(String, String)>) {
    let key = |item: &State| (item.file.clone(), item.name.clone());
    let found: HashSet<(String, String)> = statics.iter().map(key).collect();
    let stale = allow.keys().filter(|entry| !found.contains(entry)).cloned().collect();
    let (allowed, counted) = statics.into_iter().partition(|item| allow.contains_key(&key(item)));
    (counted, allowed, stale)
}

/// What decides whether a name in a file is a reference to a counted static.
struct Names<'a> {
    /// name -> the crate that owns it, `None` when map.json names it: then every crate's reference counts.
    owners: HashMap<&'a str, Option<&'a str>>,
    /// The allowed statics: a reference in the file of an allowed static of that name is not counted.
    allowed: HashSet<(&'a str, &'a str)>,
    /// file -> the declarations of counted statics.
    spans: HashMap<&'a str, Vec<(usize, usize)>>,
}

impl<'a> Names<'a> {
    fn new(statics: &'a [State], allowed: &'a [State], listed: &'a BTreeSet<String>) -> Self {
        let owned = |item: &'a State| (item.name.as_str(), Some(scan::crate_of(&item.file)));
        let mut owners: HashMap<_, _> = statics.iter().map(owned).collect();
        owners.extend(listed.iter().map(|name| (name.as_str(), None)));
        let mut spans: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        for item in statics {
            spans.entry(&item.file).or_default().push(item.span);
        }
        let allowed = allowed.iter().map(|item| (item.file.as_str(), item.name.as_str())).collect();
        Self { owners, allowed, spans }
    }

    fn is_use(&self, rel: &str, name: &str, at: usize) -> bool {
        let Some(owner) = self.owners.get(name) else { return false };
        let elsewhere = owner.is_some_and(|krate| krate != scan::crate_of(rel)) && !global_name(name);
        let declared = |spans: &Vec<(usize, usize)>| spans.iter().any(|&(from, to)| from <= at && at < to);
        !elsewhere && !self.allowed.contains(&(rel, name)) && !self.spans.get(rel).is_some_and(declared)
    }
}

/// References to state statics per file, `app()` calls per file, references per name.
pub fn count_uses(sources: &Sources, statics: &[State], allowed: &[State], listed: &BTreeSet<String>) -> Uses {
    let names = Names::new(statics, allowed, listed);
    let (mut uses, mut accessor, mut per_name) = (Counts::new(), Counts::new(), Counts::new());
    let app = Regex::new(r"\bapp\(\)").expect("pattern");
    let ident = Regex::new(r"[A-Za-z_]\w*").expect("pattern");
    for (rel, code) in sources {
        let calls = app.find_iter(code).filter(|call| !code[..call.start()].ends_with("fn ")).count() as u64;
        if calls > 0 {
            accessor.insert(rel.clone(), calls);
        }
        for found in ident.find_iter(code).filter(|found| names.is_use(rel, found.as_str(), found.start())) {
            *uses.entry(rel.clone()).or_default() += 1;
            *per_name.entry(found.as_str().to_string()).or_default() += 1;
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
    for (file, count) in counts {
        *out.entry(scan::crate_of(file).to_string()).or_default() += count;
    }
    out
}

pub fn summarize(root: &Path) -> Result<Summary, String> {
    let (sources, every) = collect(root)?;
    let (statics, allowed, stale) = split_allowed(every, &load_allow(root)?);
    let (uses, accessor, per_name) = count_uses(&sources, &statics, &allowed, &load_map(root)?);
    let mut per_file = Counts::new();
    for item in &statics {
        *per_file.entry(item.file.clone()).or_default() += 1;
    }
    let mut refs = per_file.clone();
    for (file, count) in uses.iter().chain(&accessor) {
        *refs.entry(file.clone()).or_default() += count;
    }
    let blocks = [("statics", per_file), ("global_uses", uses), ("accessor_uses", accessor), ("refs", refs)];
    Ok(Summary { blocks, statics, per_name, allowed: allowed.len(), stale })
}

fn number(value: Option<&Value>, what: &str) -> Result<f64, String> {
    value.and_then(Value::as_f64).ok_or_else(|| format!("baseline: {what} is not a number"))
}

/// The files of one kind that grew over their baseline; a file the baseline does not name starts at zero.
fn grown(key: &str, block: &Value, counts: &Counts) -> Result<Vec<String>, String> {
    let files = block.get("by_file").and_then(Value::as_object);
    let files = files.ok_or_else(|| format!("baseline: {key} has no by_file"))?;
    let mut messages = Vec::new();
    for (file, &now) in counts {
        let before = files.get(file).map_or(Ok(0.0), |value| number(Some(value), file))?;
        if now as f64 > before {
            messages.push(format!("{key}: {file} has {now} (baseline {before})"));
        }
    }
    Ok(messages)
}

/// The regressions of `current` over the baseline (none: the ratchet holds); without `per_file` the totals only.
pub fn compare(base: &Value, current: &[(&str, Counts)], per_file: bool) -> Result<Vec<String>, String> {
    let mut messages = Vec::new();
    for (key, counts) in current.iter().filter(|(key, _)| *key != "accessor_uses") {
        let block = base.get(*key).ok_or_else(|| format!("baseline: no {key}"))?;
        let (now, before) = (total(counts), number(block.get("total"), key)?);
        if now as f64 > before {
            messages.push(format!("{key}: {now} > baseline {before}"));
        }
        if per_file {
            messages.extend(grown(key, block, counts)?);
        }
    }
    Ok(messages)
}

#[cfg(test)]
mod tests;
