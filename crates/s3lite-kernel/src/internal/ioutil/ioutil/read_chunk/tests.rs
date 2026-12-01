use super::DIRECTIO_ALIGN_SIZE;
use crate::internal::ioutil::copy_with_alignment;
use std::io::{self, Cursor, Write};

struct InterruptedDisk {
    committed: Vec<u8>,
}

impl Write for InterruptedDisk {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        // A write interrupted after writing one sector reports that sector as progress.
        let size = if self.committed.is_empty() { DIRECTIO_ALIGN_SIZE.min(bytes.len()) } else { bytes.len() };
        self.committed.extend_from_slice(&bytes[..size]);
        Ok(size)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn short_aligned_write_stops_before_switching_to_buffered_io() {
    let mut data = vec![0x19; 2 * DIRECTIO_ALIGN_SIZE];
    data.extend_from_slice(b"object tail");
    let mut disk = InterruptedDisk { committed: Vec::new() };
    let mut buffer = vec![0; data.len()];
    let mut switched_to_buffered = false;

    let error = copy_with_alignment(&mut disk, &mut Cursor::new(&data), &mut buffer, data.len() as i64, &mut || {
        switched_to_buffered = true;
        Ok(())
    }).unwrap_err();

    assert_eq!(error.to_string(), "short write");
    assert_eq!(disk.committed.len(), DIRECTIO_ALIGN_SIZE, "the object tail must not be written over missing aligned data");
    assert_eq!(disk.committed, data[..DIRECTIO_ALIGN_SIZE]);
    assert!(!switched_to_buffered, "after a short write the stream cannot continue at its tail");
}
