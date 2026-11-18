//! PORT OF go-src/internal/http/close.go (44 lines)
#![warn(unused_must_use)]
use crate::internal::ioutil as xioutil;

// DrainBody close non nil response with any response Body.
// convenient wrapper to drain any remaining data on response body.
//
// Subsequently this allows golang http RoundTripper
// to reuse the same connection for future requests.
pub fn drain_body(resp_body: Option<Box<dyn xioutil::IoReadCloser>>) {
    // Callers should close resp.Body when done reading from it.
    // If resp.Body is not closed, the Client's underlying RoundTripper
    // (typically Transport) may not be able to reuse a persistent TCP
    // connection to the server for a subsequent "keep-alive" request.
    if let Some(mut resp_body) = resp_body {
        // Drain any remaining Body and then close the connection.
        // Without this closing connection would disallow re-using
        // the same connection for future uses.
        //  - http://stackoverflow.com/a/17961593/4465767
        // defer respBody.Close()
        xioutil::discard_reader(&mut *resp_body);
        let _ = resp_body.close();
    }
}
