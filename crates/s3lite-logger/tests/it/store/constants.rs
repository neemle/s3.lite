use std::sync::atomic::AtomicUsize;

pub(super) static SEQ: AtomicUsize = AtomicUsize::new(0);

/// The value text that cannot be written.
pub(super) const POISON: &str = "poison";
