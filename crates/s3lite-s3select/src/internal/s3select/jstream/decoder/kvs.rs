use crate::internal::s3select::jstream::decoder::KV;
use crate::internal::s3select::jstream::decoder::wire_marshal::{wire_marshal_key, wire_marshal_value};

/// KVS - represents key values in an JSON object
#[derive(Debug, Clone, Default)]
pub struct KVS(pub Vec<KV>);

impl KVS {
/// MarshalJSON - implements converting a KVS datastructure into a JSON
    /// object with multiple keys and values.
    pub fn marshal_json(&self) -> Vec<u8> {
        let kvs = &self.0;
        let mut bytes: Vec<u8> = Vec::new();
        bytes.extend_from_slice(b"{");
        for (i, kv) in kvs.iter().enumerate() {
            wire_marshal_key(&kv.key, &mut bytes);
            bytes.push(b':');
            wire_marshal_value(&kv.value, &mut bytes);
            if i < kvs.len() - 1 {
                bytes.extend_from_slice(b",");
            }
        }
        bytes.extend_from_slice(b"}");
        bytes
    }
}
