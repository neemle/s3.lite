use crate::cmd::storage_rest_client::MsgpReader;
use tokio::io::AsyncRead;

// The answer body of a REST call. The transport (`RestAdapter`) hands a body over whole, so it is read once when the call
// returns and is bytes from then on: nothing in the body can fail later.
pub(crate) struct StorageRespBody(pub(super) std::io::Cursor<Vec<u8>>);

impl StorageRespBody {
    pub(crate) fn new(bytes: Vec<u8>) -> Self {
        Self(std::io::Cursor::new(bytes))
    }

    // The body as the reader the msgp decoders take.
    pub(crate) fn into_reader(self) -> MsgpReader {
        self.0
    }
}

impl AsyncRead for StorageRespBody {
    fn poll_read(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>, buffer: &mut tokio::io::ReadBuf<'_>) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.0).poll_read(cx, buffer)
    }
}
