use crate::prelude::Result;
use crate::internal::grid::msg::Op;

// msgp.MarshalSizer + Op()
pub trait Sender: Send + Sync {
    fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>>;
    fn msgsize(&self) -> usize;
    fn op(&self) -> Op;
}
