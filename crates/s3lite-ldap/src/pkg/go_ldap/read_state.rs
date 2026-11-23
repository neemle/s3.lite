
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ReadState {
    Attr,
    ExtensibleMatchingRule,
    Condition,
}
