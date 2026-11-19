//! The record delimiters of the input become newlines, also when a two-byte delimiter is cut in half by the end of a read.
use super::RecordTransform;
use std::io::Read;

/// A source that hands out its chunks one read at a time (a chunk longer than the buffer of the read is split), then fails
/// or ends.
struct Chunks {
    chunks: Vec<Vec<u8>>,
    fail_at_the_end: bool,
}

impl Read for Chunks {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.chunks.is_empty() {
            return if self.fail_at_the_end { Err(std::io::Error::other("the source broke")) } else { Ok(0) };
        }
        let chunk = &mut self.chunks[0];
        let count = chunk.len().min(buffer.len());
        buffer[..count].copy_from_slice(&chunk[..count]);
        chunk.drain(..count);
        if chunk.is_empty() {
            self.chunks.remove(0);
        }
        Ok(count)
    }
}

fn transform(chunks: &[&[u8]], delimiter: &[u8], fail_at_the_end: bool) -> std::io::Result<Vec<u8>> {
    let source = Chunks { chunks: chunks.iter().map(|chunk| chunk.to_vec()).collect(), fail_at_the_end };
    let mut reader = RecordTransform { reader: Box::new(source), record_delimiter: delimiter.to_vec(), one_byte: vec![0u8; delimiter.len() - 1], use_one_byte: false };
    let mut out = Vec::new();
    let mut buffer = [0u8; 8];
    loop {
        match reader.read(&mut buffer)? {
            0 => return Ok(out),
            count => out.extend_from_slice(&buffer[..count]),
        }
    }
}

#[test]
fn a_newline_delimiter_is_left_alone() {
    assert_eq!(transform(&[b"a\nb\n"], b"\n", false).unwrap(), b"a\nb\n");
}

#[test]
fn a_one_byte_delimiter_becomes_a_newline() {
    assert_eq!(transform(&[b"a;b;", b";c"], b";", false).unwrap(), b"a\nb\n\nc");
}

#[test]
fn a_two_byte_delimiter_becomes_a_newline() {
    assert_eq!(transform(&[b"a||b||"], b"||", false).unwrap(), b"a\nb\n");
    assert_eq!(transform(&[b"a\r\nb"], b"\r\n", false).unwrap(), b"a\nb");
}

#[test]
fn a_two_byte_delimiter_cut_by_the_end_of_a_read_is_found_again() {
    assert_eq!(transform(&[b"a|", b"|b"], b"||", false).unwrap(), b"a\nb");
    // the first byte of the delimiter followed by something else stays what it is
    assert_eq!(transform(&[b"a|", b"xb"], b"||", false).unwrap(), b"a|xb");
    // and at the end of the input
    assert_eq!(transform(&[b"a|"], b"||", false).unwrap(), b"a|");
}

#[test]
fn an_error_after_the_first_byte_of_a_delimiter_is_reported_by_the_next_read() {
    let mut reader = RecordTransform { reader: Box::new(Chunks { chunks: vec![b"a|".to_vec()], fail_at_the_end: true }), record_delimiter: b"||".to_vec(), one_byte: vec![0], use_one_byte: false };
    let mut buffer = [0u8; 8];
    assert_eq!(reader.read(&mut buffer).unwrap(), 2);
    assert_eq!(&buffer[..2], b"a|");
    assert_eq!(reader.read(&mut buffer).unwrap_err().to_string(), "the source broke");
}

#[test]
fn an_error_of_the_source_is_passed_on() {
    assert_eq!(transform(&[], b";", true).unwrap_err().to_string(), "the source broke");
}
