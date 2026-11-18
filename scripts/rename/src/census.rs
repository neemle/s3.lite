//! Identifier census for the abbreviation dictionary: how often every name is used as a parameter, a local binding, a closure
//! parameter or a private field, with the types parameters carry.  Names are shown after the case conversion of the codemod, so the
//! census of the renamed tree and of the original tree agree.
//!
//!   rename-tool census --root <tree> --out <tsv>
//!
//! TSV columns: name, total, params, locals, closure params, private fields, top parameter types (`Type:count`).

use crate::names;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use syn::visit::{self, Visit};
use syn::*;

#[derive(Default)]
struct Counts {
    params: usize,
    locals: usize,
    closure: usize,
    fields: usize,
    types: HashMap<String, usize>,
}

#[derive(Default)]
struct Census {
    names: BTreeMap<String, Counts>,
    /// structs that derive Serialize / Deserialize: their fields are wire names
    in_serde: bool,
}

fn type_name(t: &Type) -> String {
    match t {
        Type::Reference(r) => type_name(&r.elem),
        Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(),
        Type::Slice(_) => "[]".into(),
        Type::Array(_) => "[;]".into(),
        Type::Tuple(_) => "()".into(),
        Type::ImplTrait(_) => "impl".into(),
        Type::TraitObject(_) => "dyn".into(),
        Type::BareFn(_) => "fn".into(),
        _ => "?".into(),
    }
}

fn pat_names(p: &Pat, out: &mut Vec<String>) {
    struct P<'a>(&'a mut Vec<String>);
    impl<'a, 'ast> Visit<'ast> for P<'a> {
        fn visit_pat_ident(&mut self, p: &'ast PatIdent) {
            self.0.push(p.ident.to_string());
            visit::visit_pat_ident(self, p);
        }
    }
    P(out).visit_pat(p);
}

impl Census {
    fn conv(name: &str) -> Option<String> {
        let n = name.strip_prefix("r#").unwrap_or(name);
        if n.starts_with(|c: char| c.is_uppercase()) {
            return None;
        }
        Some(names::snake(n))
    }

    fn add(&mut self, name: &str, kind: u8, ty: Option<String>) {
        let Some(n) = Self::conv(name) else { return };
        if n == "self" || n.starts_with("__") {
            return;
        }
        let c = self.names.entry(n).or_default();
        match kind {
            0 => c.params += 1,
            1 => c.locals += 1,
            2 => c.closure += 1,
            _ => c.fields += 1,
        }
        if let Some(t) = ty {
            *c.types.entry(t).or_default() += 1;
        }
    }

    fn sig(&mut self, sig: &Signature) {
        for a in &sig.inputs {
            if let FnArg::Typed(pt) = a {
                let mut ns = Vec::new();
                pat_names(&pt.pat, &mut ns);
                let t = type_name(&pt.ty);
                for n in ns {
                    self.add(&n, 0, Some(t.clone()));
                }
            }
        }
    }
}

impl<'ast> Visit<'ast> for Census {
    fn visit_item_fn(&mut self, i: &'ast ItemFn) {
        self.sig(&i.sig);
        visit::visit_item_fn(self, i);
    }
    fn visit_impl_item_fn(&mut self, i: &'ast ImplItemFn) {
        self.sig(&i.sig);
        visit::visit_impl_item_fn(self, i);
    }
    fn visit_trait_item_fn(&mut self, i: &'ast TraitItemFn) {
        self.sig(&i.sig);
        visit::visit_trait_item_fn(self, i);
    }
    fn visit_local(&mut self, l: &'ast Local) {
        let mut ns = Vec::new();
        pat_names(&l.pat, &mut ns);
        for n in ns {
            self.add(&n, 1, None);
        }
        visit::visit_local(self, l);
    }
    fn visit_expr_closure(&mut self, c: &'ast ExprClosure) {
        for p in &c.inputs {
            let mut ns = Vec::new();
            pat_names(p, &mut ns);
            for n in ns {
                self.add(&n, 2, None);
            }
        }
        visit::visit_expr_closure(self, c);
    }
    fn visit_item_struct(&mut self, i: &'ast ItemStruct) {
        let serde = crate::visit::derives_serde(&i.attrs);
        if !serde {
            if let Fields::Named(f) = &i.fields {
                for fl in &f.named {
                    if matches!(fl.vis, Visibility::Inherited) {
                        if let Some(id) = &fl.ident {
                            self.add(&id.to_string(), 3, None);
                        }
                    }
                }
            }
        }
        let was = std::mem::replace(&mut self.in_serde, serde);
        visit::visit_item_struct(self, i);
        self.in_serde = was;
    }
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if p.is_dir() {
            if matches!(name.as_str(), ".git" | "node_modules" | "go-src" | ".check") || (name == "target" && p.join("CACHEDIR.TAG").exists()) || p.ends_with("scripts/rename") {
                continue;
            }
            walk(&p, out);
        } else if name.ends_with(".rs") {
            out.push(p);
        }
    }
}

pub fn run(root: &Path, out: &Path) {
    let mut files = Vec::new();
    walk(root, &mut files);
    files.sort();
    let mut c = Census::default();
    for f in &files {
        let Ok(src) = std::fs::read_to_string(f) else { continue };
        let Ok(file) = syn::parse_file(&src) else { continue };
        c.visit_file(&file);
    }
    let mut rows: Vec<(String, usize, &Counts)> = c.names.iter().map(|(n, k)| (n.clone(), k.params + k.locals + k.closure + k.fields, k)).collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut text = String::new();
    for (n, total, k) in rows {
        let mut ts: Vec<_> = k.types.iter().collect();
        ts.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let top: Vec<String> = ts.iter().take(4).map(|(t, c)| format!("{t}:{c}")).collect();
        text.push_str(&format!("{n}\t{total}\t{}\t{}\t{}\t{}\t{}\n", k.params, k.locals, k.closure, k.fields, top.join(",")));
    }
    std::fs::write(out, text).unwrap();
    eprintln!("census: {} files, {} distinct names", files.len(), c.names.len());
}
