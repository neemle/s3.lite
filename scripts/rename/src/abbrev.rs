//! Abbreviation phase of the codemod (owner rule: meaningful full-word names).  A reviewed dictionary (`abbreviations.toml`) expands
//! cryptic names of parameters, local bindings, closure parameters and private fields.  The phase is part of the same run and is
//! switched off by omitting `--abbrev`.  Expansions are decided per function (`local_ov`), so a name that collides inside one
//! function is skipped there and nowhere else; wire names, public API names and item names are never touched.

use crate::names;
use crate::visit::*;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

#[derive(Default, Clone)]
pub struct Dict {
    pub keep: HashSet<String>,
    pub word: HashMap<String, String>,
    pub typed: HashMap<String, HashMap<String, String>>,
    pub field: HashMap<String, String>,
}

pub fn parse(text: &str) -> Result<Dict, String> {
    let t: toml::Table = text.parse().map_err(|e| format!("abbreviations: {e}"))?;
    let mut d = Dict::default();
    if let Some(toml::Value::Table(k)) = t.get("keep") {
        if let Some(toml::Value::Array(a)) = k.get("names") {
            d.keep = a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect();
        }
    }
    if let Some(toml::Value::Table(w)) = t.get("word") {
        for (k, v) in w {
            if let Some(v) = v.as_str() {
                d.word.insert(k.clone(), v.to_string());
            }
        }
    }
    if let Some(toml::Value::Table(w)) = t.get("typed") {
        for (k, v) in w {
            if let toml::Value::Table(m) = v {
                d.typed.insert(k.clone(), m.iter().filter_map(|(t, e)| e.as_str().map(|e| (t.clone(), e.to_string()))).collect());
            }
        }
    }
    if let Some(toml::Value::Table(w)) = t.get("field") {
        for (k, v) in w {
            if let Some(v) = v.as_str() {
                d.field.insert(k.clone(), v.to_string());
            }
        }
    }
    Ok(d)
}

/// What the plan produced, for the reports.
#[derive(Default)]
pub struct Plan {
    /// (name, expansion) -> bindings expanded
    pub applied: BTreeMap<(String, String), usize>,
    pub skipped: Vec<String>,
}

pub fn plan(sh: &mut Shared, d: &Dict) -> Plan {
    let mut out = Plan::default();
    // bindings per function scope
    let mut by_scope: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (g, scope, name) in &sh.scoped {
        if *g == VAR && scope.starts_with("fn:") {
            by_scope.entry(scope.clone()).or_default().insert(name.clone());
        }
    }
    for (scope, olds) in &by_scope {
        let mut taken: HashSet<String> = HashSet::new();
        for id in sh.fn_idents.get(scope).into_iter().flatten() {
            taken.insert(id.clone());
            // the spelling the identifier gets from the case conversion (a function `Error` becomes `error`)
            if let Some(&mask) = sh.d.get(id) {
                for g in ALL {
                    if mask & g != 0 {
                        taken.insert(sh.new_name(g, id));
                    }
                }
            }
        }
        for o in olds {
            taken.insert(o.clone());
            if sh.d.get(o).is_some_and(|m| m & VAR != 0) {
                taken.insert(sh.new_name(VAR, o));
            }
        }
        for old in olds {
            if old.starts_with(|c: char| c.is_uppercase()) || sh.local_ov.contains_key(&(scope.clone(), old.clone())) {
                continue;
            }
            let key = names::snake(old);
            if d.keep.contains(&key) {
                continue;
            }
            let ty = sh.params.get(&(scope.clone(), old.clone()));
            let mut exp: Option<String> = None;
            if let (Some(ty), Some(m)) = (ty, d.typed.get(&key)) {
                exp = m.get(ty).or_else(|| m.get("*")).cloned();
            }
            if exp.is_none() {
                exp = d.word.get(&key).cloned();
            }
            let Some(mut e) = exp else { continue };
            match e.as_str() {
                "@skip" | "@keep" => continue,
                "@type" => match ty {
                    Some(t) if t.chars().any(char::is_alphabetic) && !matches!(t.as_str(), "?" | "[]" | "()" | "impl" | "dyn" | "fn" | "[;]" | "Arc" | "Rc" | "Box" | "Vec" | "Option" | "Result" | "Cow" | "Mutex" | "RwLock" | "HashMap" | "HashSet" | "BTreeMap" | "String" | "str" | "Self") && t.len() > 2 => e = names::snake(t),
                    _ => continue,
                },
                _ => {}
            }
            if e == key || e == *old {
                continue;
            }
            if names::KEYWORDS.contains(&e.as_str()) || taken.contains(&e) {
                out.skipped.push(format!("{scope}\t{old}\t{e}\tcollision"));
                continue;
            }
            taken.insert(e.clone());
            sh.local_ov.insert((scope.clone(), old.clone()), e.clone());
            *sh.d.entry(old.clone()).or_default() |= VAR;
            *out.applied.entry((key, e)).or_default() += 1;
        }
    }
    // private fields: a global spelling for names whose every definition is private and outside the serde types
    for (name, exp) in &d.field {
        let Some(&(all_private, wire)) = sh.field_info.get(name) else { continue };
        if !all_private || wire || sh.d.get(name).is_some_and(|m| m & FIELD != 0) || sh.user_overrides.contains(&(FIELD, name.clone())) {
            continue;
        }
        let clash = sh.scoped.iter().any(|(g, scope, n)| *g == FIELD && scope.starts_with("struct:") && n == exp);
        if clash {
            // a struct that already has a field of the new name
            let structs_with_old: HashSet<&String> = sh.scoped.iter().filter(|(g, _, n)| *g == FIELD && n == name).map(|(_, s, _)| s).collect();
            if sh.scoped.iter().any(|(g, scope, n)| *g == FIELD && n == exp && structs_with_old.contains(scope)) {
                out.skipped.push(format!("-\t{name}\t{exp}\tfield collision"));
                continue;
            }
        }
        sh.overrides.insert((FIELD, name.clone()), exp.clone());
        *sh.d.entry(name.clone()).or_default() |= FIELD;
        *out.applied.entry((name.clone(), exp.clone())).or_default() += 1;
    }
    out
}

pub fn report(p: &Plan) -> (String, String) {
    let mut a = String::new();
    let mut rows: Vec<_> = p.applied.iter().collect();
    rows.sort_by(|x, y| y.1.cmp(x.1).then(x.0.cmp(y.0)));
    for ((k, e), n) in rows {
        let _ = writeln!(a, "{k}\t{e}\t{n}");
    }
    (a, p.skipped.join("\n"))
}
