use std::io::Read;

pub(super) struct Flaky {
    pub(super) script: Vec<std::io::Result<usize>>,
}

impl Read for Flaky {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        match self.script.remove(0) {
            Ok(n) => {
                buffer[..n].fill(b'x');
                Ok(n)
            }
            Err(error) => Err(error),
        }
    }
}
