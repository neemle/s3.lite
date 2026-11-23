
/// The names of the two sites of one heal step: the one with the latest state and the one that is healed.
pub(super) struct HealRoute<'route> {
    pub(super) source: &'route str,
    pub(super) target: &'route str,
}
