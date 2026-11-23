use std::io::Write;

// writerOnly hides an io.Writer value's optional ReadFrom method
// from io.Copy.
pub struct WriterOnly<'a> {
    pub writer: &'a mut dyn Write,
}

impl<'a> Write for WriterOnly<'a> {
    fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
        self.writer.write(buffer)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}
