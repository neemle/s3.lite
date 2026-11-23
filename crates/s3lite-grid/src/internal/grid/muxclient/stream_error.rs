
// End of a mux stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum StreamError {
    #[error("stream EOF")]
    StreamEof,
}

impl s3lite_errkit::WireCode for StreamError {
    const ALL: &'static [StreamError] = &[
        StreamError::StreamEof,
    ];
}
