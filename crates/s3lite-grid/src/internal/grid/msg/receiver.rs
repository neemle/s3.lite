use crate::prelude::Result;
use crate::internal::grid::msg::Op;

// msgp.Unmarshaler + Op()
pub trait Receiver: Send + Sync {
    fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]>;
    fn op(&self) -> Op;
}
