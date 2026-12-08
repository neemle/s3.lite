use crate::prelude::Result;

/// MsgpType is implemented by the types that have a reference msgp codec (the inherent MarshalMsg/UnmarshalMsg
/// of the *_gen.rs files) so that the REST call sites can encode and decode them generically.
pub trait MsgpType: Default {
    fn msgp_marshal(&self, bytes: Vec<u8>) -> Result<Vec<u8>>;
    fn msgp_unmarshal<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]>;
}
