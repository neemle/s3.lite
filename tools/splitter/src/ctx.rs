use quote::ToTokens;
use proc_macro2::{LineColumn, TokenStream, TokenTree};
use syn::{AttrStyle, Attribute, Fields, ImplItem, Item, UseTree, Visibility};

pub(super) type R<T> = Result<T, String>;

pub(super) type Edit = (usize, usize, String);

// ---------------------------------------------------------------- source positions

pub(super) struct Ctx<'a> {
    src: &'a str,
    starts: Vec<usize>,
}

impl<'a> Ctx<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        let mut starts = vec![0];
        for (i, b) in source.bytes().enumerate() {
            if b == b'\n' {
                starts.push(i + 1);
            }
        }
        Ctx { src: source, starts }
    }
    pub(super) fn off(&self, lc: LineColumn) -> usize {
        let ls = self.starts[lc.line - 1];
        match self.src[ls..].char_indices().nth(lc.column) {
            Some((b, _)) => ls + b,
            None => self.src.len(),
        }
    }
    /// byte range of a token stream in the original source
    pub(super) fn range(&self, ts: TokenStream) -> (usize, usize) {
        let trees: Vec<TokenTree> = ts.into_iter().collect();
        let first = trees.first().expect("empty item");
        let last = trees.last().unwrap();
        let s = self.off(first.span().start());
        let e = match last {
            TokenTree::Group(g) => self.off(g.span_close().end()),
            t => self.off(t.span().end()),
        };
        (s, e)
    }
    pub(super) fn pos_after_attrs(&self, ts: TokenStream, attributes: &[Attribute]) -> usize {
        let n = attributes.iter().filter(|a| matches!(a.style, AttrStyle::Outer)).count() * 2;
        let t = ts.into_iter().nth(n).expect("no token after attrs");
        self.off(t.span().start())
    }

    // ------------------------------------------------------------ edits
    pub(super) fn vis_edit(&self, vis: &Visibility, ts: TokenStream, attributes: &[Attribute], ed: &mut Vec<Edit>) {
        match vis {
            Visibility::Inherited => {
                let p = self.pos_after_attrs(ts, attributes);
                ed.push((p, p, "pub(super) ".into()));
            }
            Visibility::Restricted(r) => {
                let (s, e) = self.range(r.path.to_token_stream());
                let first = r.path.segments.first().map(|x| x.ident.to_string()).unwrap_or_default();
                if r.in_token.is_none() {
                    if r.path.is_ident("super") {
                        ed.push((s, e, "in super::super::super".into()));
                    } else if r.path.is_ident("self") {
                        ed.push((s, e, "super".into()));
                    }
                } else if first == "super" {
                    ed.push((s, s, "super::super::".into()));
                }
            }
            Visibility::Public(_) => {}
        }
    }
    pub(super) fn fields_edits(&self, f: &Fields, ed: &mut Vec<Edit>) {
        for fl in f.iter() {
            self.vis_edit(&fl.vis, fl.to_token_stream(), &fl.attrs, ed);
        }
    }
    pub(super) fn item_edits(&self, it: &Item, ed: &mut Vec<Edit>) {
        macro_rules! v {
            ($i:expr) => {
                self.vis_edit(&$i.vis, $i.to_token_stream(), &$i.attrs, ed)
            };
        }
        match it {
            Item::Fn(i) => v!(i),
            Item::Struct(i) => {
                v!(i);
                self.fields_edits(&i.fields, ed);
            }
            Item::Union(i) => {
                v!(i);
                for fl in i.fields.named.iter() {
                    self.vis_edit(&fl.vis, fl.to_token_stream(), &fl.attrs, ed);
                }
            }
            Item::Enum(i) => v!(i),
            Item::Const(i) => {
                if i.ident != "_" {
                    v!(i)
                }
            }
            Item::Static(i) => v!(i),
            Item::Type(i) => v!(i),
            Item::Trait(i) => v!(i),
            Item::TraitAlias(i) => v!(i),
            Item::Mod(i) => {
                if i.content.is_some() {
                    v!(i)
                }
            }
            Item::Impl(im) if im.trait_.is_none() => {
                for m in &im.items {
                    match m {
                        ImplItem::Fn(f) => self.vis_edit(&f.vis, f.to_token_stream(), &f.attrs, ed),
                        ImplItem::Const(f) => self.vis_edit(&f.vis, f.to_token_stream(), &f.attrs, ed),
                        ImplItem::Type(f) => self.vis_edit(&f.vis, f.to_token_stream(), &f.attrs, ed),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    pub(super) fn use_edits(&self, t: &UseTree, ed: &mut Vec<Edit>) {
        match t {
            UseTree::Path(p) => {
                let s = self.off(p.ident.span().start());
                let e = self.off(p.ident.span().end());
                if p.ident == "super" {
                    ed.push((s, s, "super::super::".into()));
                } else if p.ident == "self" {
                    ed.push((s, e, "super".into()));
                }
            }
            UseTree::Group(g) => {
                for i in &g.items {
                    self.use_edits(i, ed);
                }
            }
            _ => {}
        }
    }
}
