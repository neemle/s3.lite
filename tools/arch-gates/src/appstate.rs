//! Burn-down ratchet of the AppState god object: per crate, the uses in non-test sources of the process state and of the
//! concrete hub types outside their owners, compared with `arch/appstate_baseline.json`. A count may only go down, a crate
//! that is not in the baseline starts at zero.

use regex::Regex;
use serde_json::{Map, Value, json};
use std::path::Path;

use crate::{files, json as data};

const SLICES: &str = "rt|cfg|iam|buckets|notify|repl|ilm|tiers|batch|scanner|heal|infra|tele|life";
/// The counted kinds, in the order they are printed.
pub const KINDS: [&str; 5] = ["app_state_type", "slice_field", "slice_accessor", "owner_cells", "hub_concrete"];
const COMPOSITION_ROOT: [&str; 2] = ["s3lite-app", "s3lite"];
/// The hubs of the server core and the crates that own each: a mention of the concrete type elsewhere is a consumer that was
/// not switched to the narrow ports.
const HUBS: [(&str, &[&str]); 9] = [
    ("IAMSys", &["s3lite-iam"]),
    ("IAMStoreSys", &["s3lite-iam", "s3lite-iam-store"]),
    ("NotificationSys", &["s3lite-notify-svc"]),
    ("SiteReplicationSys", &["s3lite-site-repl", "s3lite-site-repl-metrics"]),
    ("ErasureServerPools", &["s3lite-pools", "s3lite-pool-admin", "s3lite-pool-listing", "s3lite-restore", "s3lite-sets"]),
    ("ReplicationPool", &["s3lite-replication"]),
    ("ReplicationStats", &["s3lite-replication", "s3lite-replication-state"]),
    ("BucketTargetSys", &["s3lite-replication", "s3lite-replication-state"]),
    ("ApiConfig", &["s3lite-service-core"]),
];
const HUB_EXEMPT: [&str; 4] = ["s3lite-app", "s3lite", "s3lite-services", "s3lite-testkit"];

pub type Row = [u64; 5];

struct Patterns {
    app_state_type: Regex,
    slice: Regex,
    adapter: Regex,
    field: Regex,
    slice_accessor: Regex,
    owner_cells: Regex,
    /// An import names a type, it is no use of it.
    use_item: Regex,
    string_literal: Regex,
    hub: Regex,
}

impl Patterns {
    fn new() -> Self {
        let rx = |pattern: &str| Regex::new(pattern).expect("pattern");
        let hubs = HUBS.map(|hub| hub.0).join("|");
        Self {
            app_state_type: rx(r"\bAppState\b"),
            slice: rx(&format!(r"\.(?:{SLICES})\.")),
            adapter: rx(r"^(?:as_ref|as_mut|as_deref|is_none|is_some|clone)\b"),
            field: rx(r"^[a-z_][a-z_0-9]*"),
            slice_accessor: rx(&format!(r"\.(?:{SLICES})\(\)\.[a-z_]|\.slice::<")),
            owner_cells: rx(r"\.cells\b"),
            use_item: rx("(?m)^[ \t]*(?:pub(?:\\([^)]*\\))?[ \t]+)?use[ \t][^;]*;"),
            string_literal: rx(r#""(?:[^"\\\n]|\\.)*""#),
            hub: rx(&format!(r"\b({hubs})\b")),
        }
    }

    fn add(&self, row: &mut Row, name: &str, source: &str) {
        let text = self.use_item.replace_all(source, "");
        row[0] += self.app_state_type.find_iter(&text).count() as u64;
        row[1] += slice_fields(self, &text);
        row[2] += self.slice_accessor.find_iter(&text).count() as u64;
        row[3] += self.owner_cells.find_iter(&text).count() as u64;
        if !HUB_EXEMPT.contains(&name) {
            // a hub type inside a string literal is a wire or field name, not a use of the type
            let code = self.string_literal.replace_all(&text, "\"\"");
            let foreign = |hub: &str| !HUBS.iter().any(|(other, owners)| *other == hub && owners.contains(&name));
            row[4] += self.hub.find_iter(&code).filter(|found| foreign(found.as_str())).count() as u64;
        }
    }
}

/// `.<slice>.<field>`: a field that only shares a slice's name is followed by an Option or Clone adapter.
fn slice_fields(patterns: &Patterns, text: &str) -> u64 {
    let (mut at, mut found) = (0, 0);
    while let Some(slice) = patterns.slice.find_at(text, at) {
        let rest = &text[slice.end()..];
        match patterns.field.find(rest).filter(|_| !patterns.adapter.is_match(rest)) {
            Some(field) => {
                found += 1;
                at = slice.end() + field.end();
            }
            None => at = slice.start() + 1,
        }
    }
    found
}

/// The text of a source: bytes that are not UTF-8 are dropped, every line ends with `\n`.
fn text_of(path: &Path) -> Result<String, String> {
    let text: String = files::read(path)?.utf8_chunks().map(|chunk| chunk.valid()).collect();
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

fn count_crate(patterns: &Patterns, name: &str, src: &Path) -> Result<Row, String> {
    let mut row = Row::default();
    let test_folder = |dir: &str| dir == "tests" || dir == "testkit" || dir.ends_with("_tests");
    for path in files::rust_files(src, &test_folder)? {
        let file = files::name_of(&path);
        if !file.ends_with("_tests.rs") && file != "tests.rs" {
            patterns.add(&mut row, name, &text_of(&path)?);
        }
    }
    Ok(row)
}

/// The crates that use anything counted, the root package first.
pub fn count(root: &Path) -> Result<Vec<(String, Row)>, String> {
    let patterns = Patterns::new();
    let mut crates = vec![("s3lite".to_string(), root.to_path_buf())];
    let below = files::entries(&root.join("crates"))?;
    crates.extend(below.into_iter().map(|path| (files::name_of(&path), path)));
    let mut out = Vec::new();
    for (name, base) in crates.into_iter().filter(|(_, base)| base.join("src").is_dir()) {
        let row = count_crate(&patterns, &name, &base.join("src"))?;
        if row.iter().any(|&uses| uses > 0) {
            out.push((name, row));
        }
    }
    Ok(out)
}

fn named(row: &Row) -> String {
    let each: Vec<String> = KINDS.iter().zip(row).map(|(kind, value)| format!("'{kind}': {value}")).collect();
    format!("{{{}}}", each.join(", "))
}

fn totals(now: &[(String, Row)]) -> Row {
    let mut sum = Row::default();
    for (_, row) in now {
        sum.iter_mut().zip(row).for_each(|(total, value)| *total += value);
    }
    sum
}

/// The baseline of a crate's kind, `None` when the baseline does not name it.
fn base_of(base: &Value, name: &str, kind: &str) -> Result<Option<f64>, String> {
    let bad = || format!("baseline: {name} {kind} cannot be read");
    let Some(row) = base.as_object().ok_or_else(bad)?.get(name) else { return Ok(None) };
    match row.as_object().ok_or_else(bad)?.get(kind) {
        None => Ok(None),
        Some(value) => value.as_f64().map(Some).ok_or_else(bad),
    }
}

fn report(now: &[(String, Row)]) {
    for (name, row) in now {
        let note = if COMPOSITION_ROOT.contains(&name.as_str()) { "  (composition root)" } else { "" };
        println!("{name:<32} {}{note}", named(row));
    }
    println!("total {}", named(&totals(now)));
}

fn check(base: &Value, now: &[(String, Row)]) -> Result<u8, String> {
    let mut rose = false;
    for (name, row) in now {
        for (kind, &value) in KINDS.iter().zip(row) {
            let before = base_of(base, name, kind)?.unwrap_or(0.0);
            if value as f64 > before {
                println!("AppState ratchet: {name} {kind}: {value} (baseline {before})");
                rose = true;
            }
        }
    }
    println!("appstate ratchet: {} {}", if rose { "FAILED" } else { "ok" }, named(&totals(now)));
    Ok(u8::from(rose))
}

/// `check` (the default), `update [--force]` or `report`. The exit code of the gate.
pub fn run(root: &Path, args: &[String]) -> Result<u8, String> {
    let command = args.first().map_or("check", String::as_str);
    let now = count(root)?;
    if command == "report" {
        report(&now);
        return Ok(0);
    }
    let path = root.join("arch/appstate_baseline.json");
    let base = data::load(&path)?.unwrap_or_else(|| json!({}));
    if command == "update" {
        return update(&path, &base, &now, args.iter().any(|arg| arg == "--force"));
    }
    check(&base, &now)
}

fn update(path: &Path, base: &Value, now: &[(String, Row)], force: bool) -> Result<u8, String> {
    for (name, row) in now {
        for (kind, &value) in KINDS.iter().zip(row) {
            if let Some(before) = base_of(base, name, kind)?
                && value as f64 > before
                && !force
            {
                println!("refusing to raise {name} {kind}: {value} > {before}");
                return Ok(1);
            }
        }
    }
    // crates and kinds by name
    let mut sorted: Vec<&(String, Row)> = now.iter().collect();
    sorted.sort();
    let mut doc = Map::new();
    for (name, row) in sorted {
        let mut kinds: Vec<(&str, u64)> = KINDS.iter().copied().zip(row.iter().copied()).collect();
        kinds.sort();
        doc.insert(name.clone(), Value::Object(kinds.into_iter().map(|(kind, value)| (kind.to_string(), json!(value))).collect()));
    }
    files::write(path, &data::pretty(&Value::Object(doc)))?;
    println!("baseline written: {}", named(&totals(now)));
    Ok(0)
}

#[cfg(test)]
mod tests;
