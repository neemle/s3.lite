//! Differential tests of DOS-320: the code the server runs and the `s3lite-v1-*` crates over the same inputs. A case
//! named as a difference pins behaviour that keeps the crate from being wired in; it goes with the old code.

mod approved_behaviour;
mod layout_names;
mod layout_paths;
mod shard_coding;
mod shard_damage;
mod shard_placement;
mod shard_reads;
mod shard_support;
mod whole_file_digests;

/// `template` with the vendor name of the original server for `{v}`, `{V}` (capitalised) and `{U}` (upper case). The name is
/// read from the compatibility fixture, so that no Rust source holds it.
fn spelled(template: &str) -> &'static str {
    let name = include_str!("../../../../tests/fixtures/vendor_compat.txt").lines().next().expect("the fixture names the vendor");
    let title = name[..1].to_uppercase() + &name[1..];
    let text = template.replace("{v}", name).replace("{V}", &title).replace("{U}", &name.to_uppercase());
    Box::leak(text.into_boxed_str())
}
