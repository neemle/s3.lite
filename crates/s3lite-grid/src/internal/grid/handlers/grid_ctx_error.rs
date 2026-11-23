
// Cancellation causes the grid sends to its peers as text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum GridCtxError {
    #[error("context canceled")]
    Canceled,
    #[error("context deadline exceeded")]
    DeadlineExceeded,
}

impl s3lite_errkit::WireCode for GridCtxError {
    const ALL: &'static [GridCtxError] = &[
        GridCtxError::Canceled,
        GridCtxError::DeadlineExceeded,
    ];
}
