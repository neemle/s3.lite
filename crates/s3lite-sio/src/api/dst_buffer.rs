
/// Destination buffer of DecryptBuffer (Go: `dst []byte`, nil allowed).
pub trait DstBuffer {
    fn into_dst(self) -> Vec<u8>;
}

impl DstBuffer for Vec<u8> {
    fn into_dst(self) -> Vec<u8> {
        self
    }
}

impl DstBuffer for Option<Vec<u8>> {
    fn into_dst(self) -> Vec<u8> {
        self.unwrap_or_default()
    }
}
