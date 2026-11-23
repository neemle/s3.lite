use anyhow::Result;

/// ZipIn is an uploaded zip held in memory (bucket metadata and IAM imports).
pub struct ZipIn {
    archive: zip::ZipArchive<std::io::Cursor<Vec<u8>>>,
}

impl ZipIn {
    pub fn new(data: Vec<u8>) -> Result<ZipIn> {
        Ok(ZipIn { archive: zip::ZipArchive::new(std::io::Cursor::new(data))? })
    }

    pub fn names(&self) -> Vec<String> {
        self.archive.file_names().flatten().map(std::borrow::Cow::into_owned).collect()
    }

    /// open returns the named entry; a missing one is an `io::ErrorKind::NotFound` error.
    pub fn open(&mut self, name: &str) -> Result<zip::read::ZipFile<'_, std::io::Cursor<Vec<u8>>>> {
        self.archive.by_name(name).map_err(|error| match error {
            zip::result::ZipError::FileNotFound => std::io::Error::new(std::io::ErrorKind::NotFound, format!("open {name}: file does not exist")).into(),
            error => anyhow::Error::from(error),
        })
    }

    pub fn size(&mut self, name: &str) -> i64 {
        self.open(name).map_or(0, |f| f.size() as i64)
    }
}
