//! PORT OF go-src/internal/http/close.go (44 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::ioutil as xioutil;
use crate::internal::ioutil::IoCloser;

// DrainBody close non nil response with any response Body.
// convenient wrapper to drain any remaining data on response body.
//
// Subsequently this allows golang http RoundTripper
// to reuse the same connection for future requests.
pub fn DrainBody(respBody: Option<Box<dyn xioutil::IoReadCloser>>) {
    // Callers should close resp.Body when done reading from it.
    // If resp.Body is not closed, the Client's underlying RoundTripper
    // (typically Transport) may not be able to reuse a persistent TCP
    // connection to the server for a subsequent "keep-alive" request.
    if let Some(mut respBody) = respBody {
        // Drain any remaining Body and then close the connection.
        // Without this closing connection would disallow re-using
        // the same connection for future uses.
        //  - http://stackoverflow.com/a/17961593/4465767
        // defer respBody.Close()
        xioutil::DiscardReader(&mut *respBody);
        let _ = respBody.Close();
    }
}
