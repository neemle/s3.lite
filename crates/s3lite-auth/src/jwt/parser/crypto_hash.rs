
// TODO(port): crypto.Hash stand-in
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CryptoHash {
    SHA256,
    SHA384,
    SHA512,
}
