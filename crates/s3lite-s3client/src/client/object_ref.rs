
/// Bucket and key of an object.
#[derive(Debug, Clone, Copy)]
pub struct ObjectRef<'a> {
    pub bucket_name: &'a str,
    pub object_name: &'a str,
}

impl<'a> ObjectRef<'a> {
pub fn new(bucket_name: &'a str, object_name: &'a str) -> ObjectRef<'a> {
        ObjectRef { bucket_name, object_name }
    }
}
