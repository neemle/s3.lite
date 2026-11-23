
// MatchSide names which of the two compared entries of `metaCacheEntry::matches` is preferred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MatchSide {
    This,
    Other,
}
