
// BucketPrefix addresses the objects of a bucket under a key prefix.
#[derive(Clone, Copy, Debug)]
pub struct BucketPrefix<'a> {
    pub bucket: &'a str,
    pub prefix: &'a str,
}

impl<'a> BucketPrefix<'a> {
pub fn new(bucket: &'a str, prefix: &'a str) -> Self {
        BucketPrefix { bucket, prefix }
    }
}
