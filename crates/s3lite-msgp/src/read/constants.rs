
/// Maximum nesting `skip` follows before it fails (a hostile peer must not be able to abort the node). Legitimate
/// messages nest a handful of levels; the reference limit (100k) overflows a Rust thread stack on hostile input.
pub(super) const MAX_SKIP_DEPTH: usize = 1_000;
