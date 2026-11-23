
// Options are the arguments of NewReader: the sizes, the reference MD5 and SHA256 digests and the checksum switches.
//
// If size resp. actualSize is unknown at the time of calling NewReader then it should be set to -1.
// When size is >=0 it *must* match the amount of data provided by the source.
// `disable_md5` is used by the FanOut API call mostly to disable the expensive md5sum calculation repeatedly under
// hash.Reader.
#[derive(Clone, Debug, Default)]
pub struct Options {
    pub md5_hex: String,
    pub sha256_hex: String,
    pub size: i64,
    pub actual_size: i64,
    pub disable_md5: bool,
    pub force_md5: Vec<u8>,
}
