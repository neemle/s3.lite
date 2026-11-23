use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::readers::GetObjectReader;

/// Closes the reader (and so releases the namespace lock it holds) unless the body task took it over.
pub(super) struct Closing(pub(super) Option<GetObjectReader>);

impl Closing {
pub(super) fn info(&self) -> ObjectInfo {
        self.0.as_ref().map(|opened| opened.obj_info.clone()).unwrap_or_default()
    }

pub(super) fn take(&mut self) -> Option<GetObjectReader> {
        self.0.take()
    }
}

impl Drop for Closing {
    fn drop(&mut self) {
        if let Some(mut gr) = self.0.take() {
            let _ = gr.close();
        }
    }
}
