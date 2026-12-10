use quote::ToTokens;
use syn::{ImplItem, Item};

// ---------------------------------------------------------------- naming

pub(super) fn snake(text: &str) -> String {
    let cs: Vec<char> = text.trim_start_matches("r#").chars().collect();
    let mut o = String::new();
    for (i, &c) in cs.iter().enumerate() {
        if c.is_ascii_uppercase() {
            if i > 0
                && (cs[i - 1].is_ascii_lowercase()
                    || cs[i - 1].is_ascii_digit()
                    || (cs[i - 1].is_ascii_uppercase() && cs.get(i + 1).map_or(false, |n| n.is_ascii_lowercase())))
            {
                o.push('_');
            }
            o.push(c.to_ascii_lowercase());
        } else if c.is_ascii_alphanumeric() {
            o.push(c);
        } else {
            o.push('_');
        }
    }
    while o.contains("__") {
        o = o.replace("__", "_");
    }
    let o = o.trim_matches('_').to_string();
    let o: String = o.chars().take(40).collect();
    if o.is_empty() { "x".into() } else { o }
}

pub(super) fn ts_str(t: &impl ToTokens) -> String {
    t.to_token_stream().to_string().replace(' ', "")
}

/// (kind, ident, file-name base)
pub(super) fn item_name(it: &Item) -> (&'static str, String, String) {
    let id = |i: &syn::Ident| i.to_string().trim_start_matches("r#").to_string();
    match it {
        Item::Fn(i) => ("fn", id(&i.sig.ident), id(&i.sig.ident)),
        Item::Struct(i) => ("struct", id(&i.ident), id(&i.ident)),
        Item::Enum(i) => ("enum", id(&i.ident), id(&i.ident)),
        Item::Union(i) => ("union", id(&i.ident), id(&i.ident)),
        Item::Const(i) => ("const", id(&i.ident), id(&i.ident)),
        Item::Static(i) => ("static", id(&i.ident), id(&i.ident)),
        Item::Type(i) => ("type", id(&i.ident), id(&i.ident)),
        Item::Trait(i) => ("trait", id(&i.ident), id(&i.ident)),
        Item::TraitAlias(i) => ("trait_alias", id(&i.ident), id(&i.ident)),
        Item::Mod(i) => ("mod", id(&i.ident), id(&i.ident)),
        Item::ExternCrate(i) => ("extern_crate", id(&i.ident), id(&i.ident)),
        Item::Macro(i) => match &i.ident {
            Some(n) => ("macro_rules", id(n), format!("macro_{}", id(n))),
            None => ("macro", ts_str(&i.mac.path), ts_str(&i.mac.path)),
        },
        Item::Impl(i) => {
            let ty = ts_str(&i.self_ty);
            let base = match &*i.self_ty {
                syn::Type::Path(p) => p.path.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(),
                _ => "ty".into(),
            };
            match &i.trait_ {
                Some((p, _)) => (
                    "impl",
                    format!("{}{} for {}", if i.modifiers.polarity.is_some() { "!" } else { "" }, ts_str(p), ty),
                    format!("impl_{}_{}", p.segments.last().map(|s| s.ident.to_string()).unwrap_or_default(), base),
                ),
                None => ("impl", ty, format!("impl_{}", base)),
            }
        }
        Item::ForeignMod(i) => ("extern", ts_str(&i.abi), "extern".into()),
        Item::Use(_) => ("use", String::new(), "use".into()),
        _ => ("other", String::new(), "other".into()),
    }
}

pub(super) fn member_name(m: &ImplItem) -> String {
    match m {
        ImplItem::Fn(f) => format!("fn:{}", f.sig.ident),
        ImplItem::Const(f) => format!("const:{}", f.ident),
        ImplItem::Type(f) => format!("type:{}", f.ident),
        ImplItem::Macro(f) => format!("macro:{}", ts_str(&f.mac.path)),
        _ => "other".into(),
    }
}

pub(super) fn lines(text: &str) -> usize {
    text.matches('\n').count() + if text.ends_with('\n') || text.is_empty() { 0 } else { 1 }
}

pub(super) fn nl(mut text: String) -> String {
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text
}
