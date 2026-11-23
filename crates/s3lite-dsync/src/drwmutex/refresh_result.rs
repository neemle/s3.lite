
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct RefreshResult {
    pub offline: bool,
    pub refreshed: bool,
}
