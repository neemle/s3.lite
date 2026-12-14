#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MergeRule {
    pub quorum: usize,
    pub strict: bool,
    pub wanted: usize,
}
