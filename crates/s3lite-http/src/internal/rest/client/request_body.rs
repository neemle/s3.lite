use bytes::Bytes;
use crate::internal::ioutil::IoReadCloser;

/// RequestBody - the `io.Reader` handed to Call; the variants mirror the type switch in newRequest
/// (*bytes.Buffer, *bytes.Reader, *strings.Reader, default).
pub enum RequestBody {
    Buffer(Bytes),
    BytesReader(Bytes),
    StringsReader(Bytes),
    Reader(Box<dyn IoReadCloser + Send>),
}
