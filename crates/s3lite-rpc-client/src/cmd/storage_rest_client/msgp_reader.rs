
// where we keep old *Readers
// TODO(port): bpool::Pool<*msgp.Reader>; msgp.Reader is replaced by an in-memory cursor (the msgp codecs of the
// *_gen.rs files decode from the buffered bytes).
pub(crate) type MsgpReader = std::io::Cursor<Vec<u8>>;
