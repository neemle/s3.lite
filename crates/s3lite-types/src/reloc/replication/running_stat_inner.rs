
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct RunningStatInner {
    pub(super) count: u64,
    pub(super) mean: f64,
    pub(super) max: f64,
}
