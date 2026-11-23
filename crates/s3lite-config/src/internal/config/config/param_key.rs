
/// A configuration parameter: its sub-system, target and key.
pub(super) struct ParamKey<'a> {
    pub(super) sub_sys: &'a str,
    pub(super) target: &'a str,
    pub(super) cfg_param: &'a str,
}
