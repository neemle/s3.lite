use anyhow::{Result, anyhow};
use s3lite_time::Timestamp;
use crate::cmd::shared_with_handlers::proxy_request::zip_entry_options;

// 10 MiB



































/// ZipOut streams the admin exports (inspect, bucket and IAM metadata, profiles) as a zip. Entries carry data
/// descriptors, so the sink never has to seek; `close` writes the central directory and may be called twice.
pub struct ZipOut {
    archive: Option<zip::ZipWriter<zip::write::StreamWriter<Box<dyn std::io::Write + Send>>>>,
}

impl ZipOut {
    pub fn new(sink: Box<dyn std::io::Write + Send>) -> ZipOut {
        ZipOut { archive: Some(zip::ZipWriter::new_stream(sink)) }
    }

    /// add writes one entry (a name that ends in a slash is a directory).
    pub fn add(&mut self, name: &str, mode: u32, mtime: Timestamp, content: &mut dyn std::io::Read) -> Result<()> {
        let options = zip_entry_options(mode, mtime);
        let archive = self.archive.as_mut().ok_or_else(|| anyhow!("zip: writer closed"))?;
        if name.ends_with('/') {
            archive.add_directory(name, options)?;
            return Ok(());
        }
        archive.start_file(name, options)?;
        std::io::copy(content, archive)?;
        Ok(())
    }

    pub fn close(&mut self) -> Result<()> {
        if let Some(archive) = self.archive.take() {
            archive.finish()?;
        }
        Ok(())
    }
}
