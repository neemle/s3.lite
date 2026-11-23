
/// The digests the caller of `Core.PutObject` already knows (empty: not given).
#[derive(Debug, Clone, Copy, Default)]
pub struct PayloadChecksums<'a> {
    pub md5_base64: &'a str,
    pub sha256_hex: &'a str,
}

impl<'a> PayloadChecksums<'a> {
pub fn new(md5_base64: &'a str, sha256_hex: &'a str) -> PayloadChecksums<'a> {
        PayloadChecksums { md5_base64, sha256_hex }
    }
}
