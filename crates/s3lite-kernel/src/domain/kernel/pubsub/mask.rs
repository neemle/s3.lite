//! PORT OF go-src/internal/pubsub/mask.go (66 lines)
#![warn(unused_must_use)]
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
pub const MASK_ALL: Mask = Mask(u64::MAX);

// MaskFromMaskable extracts mask from an interface.
pub fn mask_from_maskable<M: Maskable + ?Sized>(maskable: &M) -> Mask {
    Mask(maskable.mask())
}

impl Mask {
    // Contains returns whether *all* flags in other is present in t.
    pub fn includes(&self, other: Mask) -> bool {
        *self & other == other
    }

    // Overlaps returns whether *any* flags in t overlaps with other.
    pub fn overlaps(&self, other: Mask) -> bool {
        (*self & other).0 != 0
    }

    // SingleType returns whether t has a single type set.
    pub fn single_type(&self) -> bool {
        self.0.count_ones() == 1
    }

    // FromUint64 will set a mask to the uint64 value.
    pub fn from_uint64(&mut self, bits: u64) {
        *self = Mask(bits);
    }

    // Merge will merge other into t.
    pub fn merge(&mut self, other: Mask) {
        *self |= other;
    }

    // MergeMaskable will merge other into t.
    pub fn merge_maskable<M: Maskable + ?Sized>(&mut self, other: &M) {
        *self |= Mask(other.mask());
    }

    // SetIf will add other if b is true.
    pub fn set_if(&mut self, condition: bool, other: Mask) {
        if condition {
            *self |= other;
        }
    }

    // Mask returns the mask as a uint64.
    pub fn mask(&self) -> u64 {
        self.0
    }
}

// Maskable implementations must return their mask as a 64 bit uint.
pub trait Maskable {
    fn mask(&self) -> u64;
}

impl Maskable for Mask {
    fn mask(&self) -> u64 {
        self.0
    }
}
