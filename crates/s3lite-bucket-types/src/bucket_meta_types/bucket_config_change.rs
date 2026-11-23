use s3lite_time::Timestamp;

/// One change of a configuration file of a bucket, as the update of the bucket metadata takes it.
#[derive(Debug, Clone)]
pub struct BucketConfigChange<'change> {
    pub bucket: &'change str,
    pub file: &'change str,
    pub data: Vec<u8>,
    /// Whether the parsed configurations are built while the metadata loads for the change.
    pub parse: bool,
    /// Whether the data is derived from the stored lifecycle document: what remains of it after a deletion.
    pub lifecycle_delete: bool,
    /// The time stamp a site replication event carries.
    pub source_time: Option<Timestamp>,
}

impl<'change> BucketConfigChange<'change> {
pub fn new(bucket: &'change str, file: &'change str, data: Vec<u8>) -> Self {
        Self { bucket, file, data, parse: true, lifecycle_delete: false, source_time: None }
    }

/// The parsed configurations are not built for the change.
    pub fn unparsed(mut self) -> Self {
        self.parse = false;
        self
    }

/// The change comes from a site replication event with this time stamp.
    pub fn at_source_time(mut self, source_time: Timestamp) -> Self {
        self.source_time = Some(source_time);
        self
    }
}
