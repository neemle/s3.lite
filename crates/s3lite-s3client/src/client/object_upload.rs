use crate::client::object_ref::ObjectRef;

/// The object `Client.PutObject` uploads: where it goes, the reader that supplies it and its size (`-1`: unknown, streamed).
pub struct ObjectUpload<'a, R> {
    pub dest: ObjectRef<'a>,
    pub reader: R,
    pub size: i64,
}

impl<'a, R> ObjectUpload<'a, R> {
pub fn new(bucket_name: &'a str, object_name: &'a str, reader: R, size: i64) -> ObjectUpload<'a, R> {
        ObjectUpload { dest: ObjectRef::new(bucket_name, object_name), reader, size }
    }
}
