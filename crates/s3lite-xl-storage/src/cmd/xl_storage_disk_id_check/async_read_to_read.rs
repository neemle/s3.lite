
// AsyncReadToRead adapts a borrowed async reader to a blocking std::io::Read (xlStorage's sync CreateFile).
pub(crate) struct AsyncReadToRead<'a>(pub &'a mut (dyn tokio::io::AsyncRead + Unpin + Send));

impl std::io::Read for AsyncReadToRead<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        s3lite_rt::block_on(tokio::io::AsyncReadExt::read(&mut *self.0, buffer))
    }
}
