
/// Flags - how a string condition compares: ignoring case, over base64 decoded values, negating the result.
#[derive(Clone, Copy)]
pub(super) struct Flags {
    pub(super) ignore_case: bool,
    pub(super) base64: bool,
    pub(super) negate: bool,
}
