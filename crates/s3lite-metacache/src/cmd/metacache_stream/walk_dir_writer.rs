
// TODO(port): Go io.Writer is mapped to an owned boxed AsyncWrite so the metacache writer task can own it.
pub type WalkDirWriter = Box<dyn tokio::io::AsyncWrite + Unpin + Send>;
