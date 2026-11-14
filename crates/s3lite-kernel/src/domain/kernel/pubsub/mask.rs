//! PORT OF go-src/internal/pubsub/mask.go (66 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;

// type Mask uint64
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize)]
pub struct Mask(pub u64);

impl std::ops::BitAnd for Mask {
    type Output = Mask;
    fn bitand(self, rhs: Mask) -> Mask {
        Mask(self.0 & rhs.0)
    }
}

impl std::ops::BitOr for Mask {
    type Output = Mask;
    fn bitor(self, rhs: Mask) -> Mask {
        Mask(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Mask {
    fn bitor_assign(&mut self, rhs: Mask) {
        self.0 |= rhs.0;
    }
}

// MaskAll is the mask for all entries.
pub const MaskAll: Mask = Mask(u64::MAX);

// MaskFromMaskable extracts mask from an interface.
pub fn MaskFromMaskable<M: Maskable + ?Sized>(m: &M) -> Mask {
    Mask(m.Mask())
}

impl Mask {
    // Contains returns whether *all* flags in other is present in t.
    pub fn Contains(&self, other: Mask) -> bool {
        *self & other == other
    }

    // Overlaps returns whether *any* flags in t overlaps with other.
    pub fn Overlaps(&self, other: Mask) -> bool {
        (*self & other).0 != 0
    }

    // SingleType returns whether t has a single type set.
    pub fn SingleType(&self) -> bool {
        self.0.count_ones() == 1
    }

    // FromUint64 will set a mask to the uint64 value.
    pub fn FromUint64(&mut self, m: u64) {
        *self = Mask(m);
    }

    // Merge will merge other into t.
    pub fn Merge(&mut self, other: Mask) {
        *self |= other;
    }

    // MergeMaskable will merge other into t.
    pub fn MergeMaskable<M: Maskable + ?Sized>(&mut self, other: &M) {
        *self |= Mask(other.Mask());
    }

    // SetIf will add other if b is true.
    pub fn SetIf(&mut self, b: bool, other: Mask) {
        if b {
            *self |= other;
        }
    }

    // Mask returns the mask as a uint64.
    pub fn Mask(&self) -> u64 {
        self.0
    }
}

// Maskable implementations must return their mask as a 64 bit uint.
pub trait Maskable {
    fn Mask(&self) -> u64;
}

impl Maskable for Mask {
    fn Mask(&self) -> u64 {
        self.0
    }
}
