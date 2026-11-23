//! The uint8 newtypes (flags, handler id, op) share one codec.
use super::vm;
use crate::prelude::Result;
use crate::internal::grid::{Flags, HandlerID, Op};

macro_rules! uint8_newtype_codec {
    ($($t:ident),*) => {$(
        impl $t {
            /// MarshalMsg implements msgp.Marshaler
            pub fn marshal_msg(&self, bytes: Vec<u8>) -> Result<Vec<u8>> {
                Ok(vm::append_uint8(bytes, self.0))
            }

            /// UnmarshalMsg implements msgp.Unmarshaler
            pub fn unmarshal_msg<'a>(&mut self, bytes: &'a [u8]) -> Result<&'a [u8]> {
                let (value, rest) = vm::wrap(vm::read_uint8_bytes(bytes), &[])?;
                self.0 = value;
                Ok(rest)
            }

            /// Msgsize returns an upper bound estimate of the number of bytes occupied by the serialized message
            pub fn msgsize(&self) -> usize {
                vm::UINT8_SIZE
            }
        }
    )*};
}

uint8_newtype_codec!(Flags, HandlerID, Op);
