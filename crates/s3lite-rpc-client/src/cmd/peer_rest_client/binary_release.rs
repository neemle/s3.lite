use s3lite_urlkit as url;

/// The release a peer is asked to verify: where it came from, its SHA-256 sum and the release description.
pub struct BinaryRelease<'a> {
    pub url: &'a url::URL,
    pub sha256_sum: &'a [u8],
    pub release_info: &'a str,
}
