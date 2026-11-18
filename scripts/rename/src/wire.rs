//! Static wire table: the effective serde names of every type that derives Serialize / Deserialize, computed from the source of two
//! trees (before and after the codemod) and compared item by item.  The codemod inserts `#[serde(rename = "Old")]` pins; this check
//! proves that every container name, field name and variant name that serde puts on the wire (or into the XML root element) is the
//! same before and after, for the whole workspace, independent of any sample value.
//!
//!   rename-tool wire --old <tree> --new <tree> --out <report dir>
//!
//! Items are matched by file path and by their order among the serde types of the file (the codemod never adds, removes or reorders
//! items).  Exit status 1 when a difference is found.

use crate::names::Rule;
use crate::visit::{derives_serde, nm, parse_serde, SerdeAttr};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use syn::visit::{self, Visit};
use syn::*;

#[derive(Default)]
struct Collect {
    items: Vec<String>,
}

fn eff_field(rule: Option<Rule>, own: Option<&str>, name: &str) -> String {
    own.map(str::to_string).unwrap_or_else(|| rule.map(|r| r.field(name)).unwrap_or_else(|| name.to_string()))
}

fn eff_variant(rule: Option<Rule>, own: Option<&str>, name: &str) -> String {
    own.map(str::to_string).unwrap_or_else(|| rule.map(|r| r.variant(name)).unwrap_or_else(|| name.to_string()))
}

fn fields_line(fields: &Fields, rs: Option<Rule>, rd: Option<Rule>, out: &mut String) {
    match fields {
        Fields::Named(n) => {
            for f in &n.named {
                let a: SerdeAttr = parse_serde(&f.attrs);
                let name = f.ident.as_ref().map(nm).unwrap_or_default();
                if a.skip {
                    let _ = write!(out, " {name}:skip");
                } else if a.flatten {
                    let _ = write!(out, " flatten");
                } else {
                    let _ = write!(out, " {}/{}", eff_field(rs, a.rename_ser.as_deref(), &name), eff_field(rd, a.rename_de.as_deref(), &name));
                }
            }
        }
        Fields::Unnamed(u) => {
            let _ = write!(out, " tuple{}", u.unnamed.len());
        }
        Fields::Unit => {
            let _ = write!(out, " unit");
        }
    }
}

impl<'ast> Visit<'ast> for Collect {
    fn visit_item_struct(&mut self, i: &'ast ItemStruct) {
        if derives_serde(&i.attrs) {
            let a = parse_serde(&i.attrs);
            let mut line = format!("struct {}/{}", a.rename_ser.clone().unwrap_or_else(|| nm(&i.ident)), a.rename_de.clone().unwrap_or_else(|| nm(&i.ident)));
            if a.transparent {
                line.push_str(" transparent");
            }
            fields_line(&i.fields, a.all_ser, a.all_de, &mut line);
            self.items.push(line);
        }
        visit::visit_item_struct(self, i);
    }

    fn visit_item_enum(&mut self, i: &'ast ItemEnum) {
        if derives_serde(&i.attrs) {
            let a = parse_serde(&i.attrs);
            let mut line = format!("enum {}/{}", a.rename_ser.clone().unwrap_or_else(|| nm(&i.ident)), a.rename_de.clone().unwrap_or_else(|| nm(&i.ident)));
            for v in &i.variants {
                let va = parse_serde(&v.attrs);
                let vn = nm(&v.ident);
                let _ = write!(line, " | {}/{}", eff_variant(a.all_ser, va.rename_ser.as_deref(), &vn), eff_variant(a.all_de, va.rename_de.as_deref(), &vn));
                fields_line(&v.fields, va.all_ser.or(a.all_fields_ser), va.all_de.or(a.all_fields_de), &mut line);
            }
            self.items.push(line);
        }
        visit::visit_item_enum(self, i);
    }
}

fn walk(dir: &Path, root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut es: Vec<_> = rd.flatten().collect();
    es.sort_by_key(|e| e.file_name());
    for e in es {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(name.as_str(), "target" | ".git" | "node_modules" | "go-src" | ".check" | "web") && (p.parent() == Some(root) || name != "target") || p.ends_with("scripts/rename") {
                continue;
            }
            walk(&p, root, out);
        } else if name.ends_with(".rs") {
            out.push(p);
        }
    }
}

fn table(root: &Path) -> BTreeMap<String, Vec<String>> {
    let mut files = Vec::new();
    walk(root, root, &mut files);
    let mut out = BTreeMap::new();
    for f in files {
        let rel = f.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/");
        let Ok(src) = std::fs::read_to_string(&f) else { continue };
        let Ok(file) = syn::parse_file(&src) else { continue };
        let mut c = Collect::default();
        c.visit_file(&file);
        if !c.items.is_empty() {
            out.insert(rel, c.items);
        }
    }
    out
}

pub fn run(old: &Path, new: &Path, out_dir: &Path) -> i32 {
    let (a, b) = (table(old), table(new));
    let mut report = String::new();
    let (mut items, mut diffs) = (0usize, 0usize);
    for (file, xs) in &a {
        items += xs.len();
        let Some(ys) = b.get(file) else {
            let _ = writeln!(report, "{file}: serde types missing in the new tree");
            diffs += 1;
            continue;
        };
        if xs.len() != ys.len() {
            let _ = writeln!(report, "{file}: {} serde types before, {} after", xs.len(), ys.len());
            diffs += 1;
            continue;
        }
        for (x, y) in xs.iter().zip(ys) {
            if x != y {
                diffs += 1;
                let _ = writeln!(report, "{file}\n  before: {x}\n  after:  {y}");
            }
        }
    }
    for file in b.keys().filter(|f| !a.contains_key(*f)) {
        let _ = writeln!(report, "{file}: serde types only in the new tree");
        diffs += 1;
    }
    std::fs::create_dir_all(out_dir).ok();
    let _ = std::fs::write(out_dir.join("wire-diff.txt"), &report);
    let summary = format!("serde types compared: {items} in {} files; differences: {diffs}\n", a.len());
    let _ = std::fs::write(out_dir.join("wire-summary.txt"), &summary);
    print!("{summary}");
    if diffs > 0 {
        eprint!("{}", report.lines().take(40).collect::<Vec<_>>().join("\n"));
        eprintln!();
        1
    } else {
        0
    }
}
