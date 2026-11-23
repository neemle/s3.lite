use parking_lot::Mutex as PMutex;
use crate::internal::s3select::jstream::errors::{DecoderError, ERR_MAX_DEPTH, ERR_SYNTAX, ERR_UNEXPECTED_EOF};
use crate::internal::s3select::jstream::scanner::{Scanner, new_scanner};
use crate::prelude::{Error, Result};
use std::sync::Arc;
use crate::internal::s3select::jstream::scratch::Scratch;
use std::io::Read;
use crossbeam_channel::{Receiver, Sender, bounded};
use std::sync::atomic::Ordering;
use crate::internal::s3select::jstream::decoder::decoder_core::DecoderCore;

/// Decoder wraps an io.Reader to provide incremental decoding of JSON values: the values of the top level are streamed,
/// objects keep the order of their keys, and nesting is limited to 100 levels.
///
/// NOTE(port): in Go the Decoder is shared between the caller and the decoding goroutine; here the
/// internals live in decoderCore, which moves into the goroutine on Stream(). err is shared.
pub struct Decoder {
    pub(super) core: Option<Box<DecoderCore>>,
    pub(super) meta_ch: Receiver<serde_json::Value>,
    pub(super) err: Arc<PMutex<Option<s3lite_errkit::Shared>>>,
}

impl Decoder {
/// SettleFills makes the decoder wait for the read-ahead thread after every fill request, so that the end of a short in-memory
    /// input is known when it is asked for, as in Go where the fill goroutine runs to its EOF before the decoder goroutine
    /// continues. (Decoders over a progress reader keep the race: there Go's decoder usually wins it.)
    pub(crate) fn settle_fills(mut self) -> Self {
        self.core.as_mut().unwrap().scanner.settle = true;
        self
    }

/// Stream begins decoding from the underlying reader and returns a
    /// streaming channel for the JSON values of the top level.
    pub(crate) fn stream(&mut self) -> Receiver<serde_json::Value> {
        let mut core = self.core.take().expect("Stream called twice");
        std::thread::spawn(move || core.decode());
        self.meta_ch.clone()
    }

/// Err returns the most recent decoder error if any, or nil
    pub fn err(&self) -> Option<Error> {
        (*self.err.lock()).as_ref().map(|error| match s3lite_errkit::find::<_, DecoderError>(&**error) {
                Some(de) => Error::new(de.clone()),
                None => error.error(),
            })
    }
}
