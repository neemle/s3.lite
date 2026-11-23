use crate::internal::grid::types::Recycler;
use crate::prelude::Result;

// RoundTripper provides an interface for type roundtrip serialization.
// (msgp.Unmarshaler + msgp.Marshaler + msgp.Sizer + comparable)
pub trait RoundTripper: Default + Send + Sync + 'static {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]>;
    fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>>;
    fn msgsize(&self) -> usize;

    // Go: `rAny.(Recycler)` type assertion. Override to return Some(self) for Recycler types.
    fn as_recycler(&mut self) -> Option<&mut dyn Recycler> {
        None
    }
}
