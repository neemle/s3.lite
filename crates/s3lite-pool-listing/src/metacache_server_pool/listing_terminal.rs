use crate::prelude::*;
use crate::*;
use s3lite_ctx::Ctx;
use tokio_util::sync::CancellationToken;

// The typed terminal result of the merged listing, published before either consumer observes EOF:
// mergeEntryChannels closes the input channel before listMerged has inspected the set errors.
pub struct ListingTerminal {
    pub(super) metadata: Arc<MetaCacheRPC>,
    pub(super) done: CancellationToken,
    pub(super) cache_error_done: std::sync::Mutex<Option<CancellationToken>>,
    pub(super) error: std::sync::Mutex<Option<Error>>,
}

impl ListingTerminal {
pub(super) fn new(metadata: Arc<MetaCacheRPC>) -> Self {
        Self { metadata, done: CancellationToken::new(), cache_error_done: std::sync::Mutex::new(None), error: std::sync::Mutex::new(None) }
    }

// Records how the merged listing ended; a failure other than the end of the stream is also written to the cache
    // record, and the cache writer is canceled once that is done.
    pub(super) async fn publish(&self, result: Result<()>, cancel: &Ctx) -> Option<String> {
        let failed = result.as_ref().is_err_and(|err| !s3lite_errkit::is_stream_end(err));
        let error_text = result.as_ref().err().map(std::string::ToString::to_string);
        *self.error.lock().unwrap() = result.err();
        if failed {
            *self.cache_error_done.lock().unwrap() = Some(CancellationToken::new());
        }
        self.done.cancel();
        if let Some(text) = error_text.as_ref().filter(|_| failed) {
            self.metadata.set_err(text).await;
            cancel.cancel();
            self.cache_error_done.lock().unwrap().as_ref().unwrap().cancel();
        }
        error_text
    }

// The error that ended a complete listing, unless it is the end of the stream.
    fn scan_error(&self) -> Option<Error> {
        if !self.done.is_cancelled() {
            return None;
        }
        s3lite_errkit::share_slot(&mut self.error.lock().unwrap()).filter(|err| !s3lite_errkit::is_stream_end(err))
    }

// The page a listing ends with: unless it failed, the error of the scan (else of the cache) takes its place. Full
    // pages may return before the scan ends; a final page has crossed the completion barrier and must preserve scan
    // errors.
    pub(super) async fn final_page(&self, entries: MetaCacheEntriesSorted, err: Option<Error>) -> (MetaCacheEntriesSorted, Option<Error>) {
        if err.as_ref().is_none_or(s3lite_errkit::is_stream_end) {
            let final_error = match self.scan_error() {
                Some(scan_error) => Some(scan_error),
                None => self.metadata.get_err().await,
            };
            if final_error.is_some() {
                return (entries, final_error);
            }
        }
        (entries, err)
    }
}
