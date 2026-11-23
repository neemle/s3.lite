
// httptest.Server: a plain HTTP/1.1 listener dispatching to the MuxRouter by path.
pub struct HttpTestServer {
    pub handle: Option<tokio::task::JoinHandle<()>>,
}

impl HttpTestServer {
pub fn close(&self) {
        if let Some(handle) = &self.handle {
            handle.abort();
        }
    }
}
