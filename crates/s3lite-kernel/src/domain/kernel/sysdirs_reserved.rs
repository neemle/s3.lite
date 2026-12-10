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
mod tests {
    use super::*;
    use crate::domain::kernel::vendor::Vendor;
    use crate::domain::kernel::vendor_tests::compat_fixture;

    #[test]
    fn a_volume_reserves_the_name_of_its_vendor_whichever_profile_runs() {
        let (compat, _) = compat_fixture();
        let own = SysDirs::for_vendor(&Vendor::default());
        let foreign = SysDirs::for_vendor(&compat);
        assert_eq!((own.reserved_bucket(), foreign.reserved_bucket()), (Some("s3lite"), Some(compat.name())));
        assert_eq!((own.reserves("s3lite"), own.reserves(compat.name())), (true, false), "the native volume reserves the native name");
        assert_eq!((foreign.reserves(compat.name()), foreign.reserves("s3lite")), (true, false), "on the other volume `s3lite` is a bucket like any");
        assert_eq!((own.reserves(""), own.reserves("s3lite2")), (false, false));
    }

    #[test]
    fn listing_and_loading_hide_the_name_of_the_volume_that_is_open() {
        use crate::domain::kernel::bucketname::is_reserved_or_invalid_bucket as hidden;
        let (compat, _) = compat_fixture();
        let (own, foreign) = (SysDirs::for_vendor(&Vendor::default()), SysDirs::for_vendor(&compat));
        for strict in [false, true] {
            assert_eq!((hidden("s3lite", strict, &own), hidden(compat.name(), strict, &own)), (true, false), "the native volume hides the native name only");
            assert_eq!((hidden(compat.name(), strict, &foreign), hidden("s3lite", strict, &foreign)), (true, false), "the other volume hides its own name only");
            assert!(hidden("s3lite/", strict, &own), "a listing entry ends with a slash");
        }
    }

    #[test]
    fn a_name_without_the_shape_of_a_vendor_volume_reserves_nothing() {
        for name in [".custom", ".sys", "..sys", ".x.y"] {
            let dirs = SysDirs::new(name).unwrap();
            assert_eq!(dirs.reserved_bucket(), None, "{name}");
            assert!(!dirs.reserves(""), "{name}");
        }
        assert_eq!(SysDirs::new(".custom.sys").unwrap().reserved_bucket(), Some("custom"));
    }
}
