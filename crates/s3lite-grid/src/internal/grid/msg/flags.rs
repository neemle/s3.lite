use serde::{Deserialize, Serialize};
use crate::internal::grid::handlers::SubHandlerID;
use crate::internal::grid::manager::AuthFn;
use s3lite_types::cmd::byte_pool::{get_byte_buffer, put_byte_buffer};
use anyhow::anyhow;
use crate::prelude::Result;
use std::time::SystemTime;

// Flags is a set of flags set on a message.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, Hash, Serialize, Deserialize)]
pub struct Flags(pub u8);

impl std::ops::BitAnd for Flags {
    type Output = Flags;
    fn bitand(self, rhs: Flags) -> Flags {
        Flags(self.0 & rhs.0)
    }
}

impl std::ops::BitOr for Flags {
    type Output = Flags;
    fn bitor(self, rhs: Flags) -> Flags {
        Flags(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Flags {
    fn bitor_assign(&mut self, rhs: Flags) {
        self.0 |= rhs.0;
    }
}

impl std::ops::Not for Flags {
    type Output = Flags;
    fn not(self) -> Flags {
        Flags(!self.0)
    }
}

impl std::ops::BitAndAssign for Flags {
    fn bitand_assign(&mut self, rhs: Flags) {
        self.0 &= rhs.0;
    }
}

impl Flags {
// Set one or more flags on f.
    pub fn set(&mut self, flags: Flags) {
        *self |= flags;
    }

// Clear one or more flags on f.
    pub fn clear(&mut self, flags: Flags) {
        *self &= !flags;
    }
}
