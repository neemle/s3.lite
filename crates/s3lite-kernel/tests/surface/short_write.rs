use std::io::{Cursor, Write};

use s3lite_kernel::internal::ioutil::copy_aligned;

/// Accepts ten bytes of every write.
struct TenBytes;

impl Write for TenBytes {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        Ok(bytes.len().min(10))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_short_write_of_the_aligned_head_stops_before_the_tail() {
    let file = std::fs::File::open(std::env::current_exe().unwrap()).unwrap();
    let mut buffer = vec![0; 8192];
    let mut source = Cursor::new(vec![1u8; 4196]);
    let error = copy_aligned(&mut TenBytes, &mut source, &mut buffer, 4196, &file).unwrap_err();
    assert_eq!(error.to_string(), "short write");
}
