use std::sync::Arc;

// Writer used for control frame replies (shared with the writer loop).
pub(crate) type ConnWriterRef<'a> = Arc<tokio::sync::Mutex<dyn tokio::io::AsyncWrite + Unpin + Send + 'a>>;
