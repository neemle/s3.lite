use s3lite_ports::ports::object::ObjectRef;
use std::collections::HashMap;

/// The stored object whose stream is decrypted, with the sequence number the decryption starts at.
pub struct DecryptSource<'a> {
    pub object: ObjectRef<'a>,
    pub seq_number: u32,
    pub metadata: &'a HashMap<String, String>,
}
