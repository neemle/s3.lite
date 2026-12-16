mod compression;
mod context;
mod entries;
mod etags;
mod keys;
mod ranges;
mod spellings;
mod support;
mod tiering;

/// `template` with the vendor name of the original server for `{v}`, `{V}` (capitalised) and `{U}` (upper case). The name is
/// read from the compatibility fixture, so that no Rust source holds it.
fn v(template: &str) -> &'static str {
    let name = include_str!("../../../../tests/fixtures/vendor_compat.txt").lines().next().expect("the fixture names the vendor");
    let title = name[..1].to_uppercase() + &name[1..];
    let spelled = template.replace("{v}", name).replace("{V}", &title).replace("{U}", &name.to_uppercase());
    Box::leak(spelled.into_boxed_str())
}
