
/// Which recounts of ordinary null versions the original streams allow.
#[derive(Clone, Copy)]
pub(super) struct NullRecount {
    pub(super) single_null: bool,
    pub(super) mixed_ec_null: bool,
}
