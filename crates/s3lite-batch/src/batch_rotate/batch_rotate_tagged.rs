use std::sync::Arc;
use crate::internal::{etag, hash};

// batchRotateTagged is etag.Wrap(inner, tag): inner's bytes, tag's ETag.
pub(crate) struct BatchRotateTagged {
    pub inner: Box<dyn std::io::Read + Send>,
    pub tag: Arc<hash::Reader>,
}

impl std::io::Read for BatchRotateTagged {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        self.inner.read(buffer)
    }
}

impl hash::AnyReader for BatchRotateTagged {
    fn is_tagger(&self) -> bool {
        true
    }
    fn tagger_e_tag(&self) -> Option<etag::ETag> {
        Some(self.tag.e_tag())
    }
}
