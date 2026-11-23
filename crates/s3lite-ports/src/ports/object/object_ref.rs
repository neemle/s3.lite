
// ObjectRef addresses an object by bucket and key.
#[derive(Clone, Copy, Debug)]
pub struct ObjectRef<'a> {
    pub bucket: &'a str,
    pub object: &'a str,
}

impl<'a> ObjectRef<'a> {
pub fn new(bucket: &'a str, object: &'a str) -> Self {
        ObjectRef { bucket, object }
    }
}
