//! The bucket name a system volume reserves for its server: the vendor name inside `.<vendor>.sys`.
use super::sysdirs::{SYS_SUFFIX, SysDirs};

impl SysDirs {
    /// The bucket name the server of this volume keeps to itself: the vendor name in `.<vendor>.sys`, which is what the original
    /// reserves on its own volume (`.acme.sys` reserves `acme`, `.s3lite.sys` reserves `s3lite`). It follows the volume that is
    /// opened and not the profile that runs: a profile that falls back to the native volume reserves the native name. None
    /// for a name that has not the shape of a vendor volume.
    pub fn reserved_bucket(&self) -> Option<&str> {
        // a system volume name always begins with the dot (`SysDirs::new` refuses any other)
        let name = self.meta()[1..].strip_suffix(SYS_SUFFIX)?;
        (!name.is_empty()).then_some(name)
    }

    /// Whether `bucket` is the name this volume reserves (see [`Self::reserved_bucket`]).
    pub fn reserves(&self, bucket: &str) -> bool {
        self.reserved_bucket() == Some(bucket)
    }
}

#[cfg(test)]
#[path = "sysdirs_reserved_tests.rs"]
mod tests;
