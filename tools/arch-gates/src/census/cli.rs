//! `arch-gates globals`: print the census, `--check` it against the baseline or lower the baseline.

use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};

use super::{Summary, by_crate, compare, kind_of, summarize, total};
use crate::{files, json as data};

const NOTE: &str = "ratchet: only goes down; regenerate with arch-gates globals --write-baseline (tools/arch-gates)";

#[derive(Default)]
struct Options {
    root: PathBuf,
    baseline: Option<PathBuf>,
    check: bool,
    write: bool,
    json: bool,
    csv: Option<PathBuf>,
}

fn options(root: &Path, args: &[String]) -> Result<Options, String> {
    let mut o = Options { root: root.to_path_buf(), ..Options::default() };
    let mut args = args.iter();
    while let Some(arg) = args.next() {
        let mut value = || args.next().map(PathBuf::from).ok_or_else(|| format!("{arg} wants a value"));
        match arg.as_str() {
            "--check" => o.check = true,
            "--write-baseline" => o.write = true,
            "--json" => o.json = true,
            "--root" => o.root = value()?,
            "--baseline" => o.baseline = Some(value()?),
            "--csv" => o.csv = Some(value()?),
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    Ok(o)
}

/// The exit code of the gate.
pub fn run(root: &Path, args: &[String]) -> Result<u8, String> {
    let o = options(root, args)?;
    if !o.root.join("crates").is_dir() {
        return Err(format!("{} has no crates folder: nothing to judge", o.root.display()));
    }
    let now = summarize(&o.root)?;
    if let Some(path) = &o.csv {
        files::write(path, &csv(&now))?;
    }
    print_census(&now, o.json);
    if !now.stale.is_empty() && (o.check || o.write) {
        println!("stale allow-list entries (no such static):");
        for (file, name) in &now.stale {
            println!("  {file} {name}");
        }
        return Ok(1);
    }
    gate(&o, &now)
}

fn print_census(now: &Summary, as_json: bool) {
    let [statics, uses, accessor, refs] = &now.blocks;
    if as_json {
        let each: Vec<String> = now.blocks.iter().map(|(k, c)| format!("\"{k}\": {}", total(c))).collect();
        println!("{{{}}}", each.join(", "));
        return;
    }
    println!(
        "statics {}, global_uses {}, accessor_uses {}, refs {} (allowed statics: {})",
        total(&statics.1),
        total(&uses.1),
        total(&accessor.1),
        total(&refs.1),
        now.allowed
    );
    let (statics, uses) = (by_crate(&statics.1), by_crate(&uses.1));
    let mut crates: Vec<&String> = statics.keys().chain(uses.keys()).collect();
    crates.sort();
    crates.dedup();
    let row = |c: &&String| format!("'{c}': ({}, {})", statics.get(*c).unwrap_or(&0), uses.get(*c).unwrap_or(&0));
    println!("by crate (statics/uses): {{{}}}", crates.iter().map(row).collect::<Vec<_>>().join(", "));
}

fn csv(now: &Summary) -> String {
    let field = |text: &str| {
        if text.contains([',', '"', '\r', '\n']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text.to_string() }
    };
    let mut rows: Vec<_> = now.statics.iter().collect();
    rows.sort_by_key(|s| (&s.file, &s.name));
    let mut out = String::from("file,name,kind,uses\r\n");
    for s in rows {
        let uses = now.per_name.get(&s.name).unwrap_or(&0);
        out.push_str(&format!("{},{},{},{uses}\r\n", field(&s.file), field(&s.name), kind_of(&s.ty)));
    }
    out
}

fn document(base: Option<&Value>, now: &Summary) -> Result<Value, String> {
    let history = match base {
        None => None,
        Some(b) => b.as_object().ok_or("baseline: not an object")?.get("history").cloned(),
    };
    let mut doc = Map::new();
    doc.insert("schema".into(), json!("globals-baseline/1"));
    doc.insert("history".into(), history.unwrap_or_else(|| json!([])));
    doc.insert("note".into(), json!(NOTE));
    for (key, counts) in &now.blocks {
        doc.insert((*key).into(), json!({"total": total(counts), "by_crate": by_crate(counts), "by_file": counts}));
    }
    Ok(Value::Object(doc))
}

fn gate(o: &Options, now: &Summary) -> Result<u8, String> {
    let path = o.baseline.clone().unwrap_or_else(|| o.root.join("arch/globals_baseline.json"));
    let base = data::load(&path)?;
    if o.write {
        if let Some(base) = &base {
            let raised = compare(base, &now.blocks, false)?;
            if !raised.is_empty() {
                println!("refusing to raise the baseline:\n  {}", first(&raised, 20));
                return Ok(1);
            }
        }
        files::write(&path, &data::pretty(&document(base.as_ref(), now)?))?;
        println!("baseline written: {}", path.display());
    } else if o.check {
        let Some(base) = &base else {
            println!("no baseline at {}", path.display());
            return Ok(1);
        };
        let raised = compare(base, &now.blocks, true)?;
        if !raised.is_empty() {
            println!("globals ratchet violated:\n  {}", first(&raised, 40));
            return Ok(1);
        }
        println!("globals ratchet ok");
    }
    Ok(0)
}

fn first(messages: &[String], n: usize) -> String {
    messages[..messages.len().min(n)].join("\n  ")
}
