use s3lite_types::cmd::ObjectInfo;
use s3lite_types::reloc::readers::GetObjectReader;

/// Closes the reader (and so releases the namespace lock it holds) unless the body task took it over.
pub(super) struct Closing(Option<GetObjectReader>);

impl Closing {
    pub(super) fn new(reader: GetObjectReader) -> Self {
        Self(Some(reader))
    }

    pub(super) fn info(&self) -> ObjectInfo {
        crate::sure::sure(self.0.as_ref().ok_or("the reader is present until the guard is consumed")).obj_info.clone()
    }

    pub(super) fn into_reader(mut self) -> GetObjectReader {
        crate::sure::sure(self.0.take().ok_or("the reader is present until the guard is consumed"))
    }
}

impl Drop for Closing {
    fn drop(&mut self) {
        if let Some(mut gr) = self.0.take() {
            let _ = gr.close();
        }
    }
}
