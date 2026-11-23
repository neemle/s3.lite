
/// One configuration file of a bucket, and whether the bucket has object lock (it decides how versioning is normalized).
#[derive(Debug, Clone, Copy)]
pub struct BucketConfigFile<'file> {
    pub bucket: &'file str,
    pub file: &'file str,
    pub lock_enabled: bool,
}
