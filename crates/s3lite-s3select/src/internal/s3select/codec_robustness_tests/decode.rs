
pub(super) type Decode<'a> = &'a dyn Fn(Vec<u8>) -> std::io::Result<Vec<u8>>;
