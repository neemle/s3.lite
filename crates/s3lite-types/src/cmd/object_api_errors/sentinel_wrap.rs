use crate::prelude::Error;

// sentinelWrap is the error `fmt.Errorf("%w: %s", sentinel, description)` returns: shows `msg`, errors.Is finds the sentinel.
#[derive(Debug)]
pub(crate) struct SentinelWrap {
    pub msg: String,
    pub err: Error,
}

impl std::fmt::Display for SentinelWrap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.msg)
    }
}

impl std::error::Error for SentinelWrap {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        let source: &(dyn std::error::Error + Send + Sync + 'static) = self.err.as_ref();
        Some(source)
    }
}
