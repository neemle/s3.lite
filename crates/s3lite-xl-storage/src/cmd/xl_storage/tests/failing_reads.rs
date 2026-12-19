//! What the drive answers when the read of a file it opened fails half way: the bytes already read are never served
//! as a good read, a failing drive is told as a faulty one, and a file that is shorter than the size it was stat'ed
//! with is the end-of-file error. The reader stands in for the file, because the drive reads through `impl Read`.
use super::*;
use crate::cmd::xl_storage::err_error::read_verified;
use crate::cmd::xl_storage::xl_storage_read_check::read_exact_mapped;
use s3lite_types::reloc::erasure::{BitrotVerifier, SHA256};

/// Serves `bytes` until `fail_after` bytes were read, then fails with `errno`. Fewer bytes than `fail_after` end the
/// reader the way a short file does.
struct ScriptedReader {
    bytes: Vec<u8>,
    position: usize,
    fail_after: usize,
    errno: i32,
}

impl ScriptedReader {
    fn new(bytes: &[u8]) -> Self {
        Self { bytes: bytes.to_vec(), position: 0, fail_after: usize::MAX, errno: libc::EIO }
    }

    fn failing_after(mut self, fail_after: usize) -> Self {
        self.fail_after = fail_after;
        self
    }
}

impl std::io::Read for ScriptedReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if self.position >= self.fail_after {
            return Err(std::io::Error::from_raw_os_error(self.errno));
        }
        let end = self.bytes.len().min(self.fail_after).min(self.position + buffer.len());
        let served = end.saturating_sub(self.position);
        buffer[..served].copy_from_slice(&self.bytes[self.position..self.position + served]);
        self.position += served;
        Ok(served)
    }
}

/// Is interrupted by a signal once, in front of its first read, and serves like `ScriptedReader` after.
struct InterruptedOnce(ScriptedReader, bool);

impl std::io::Read for InterruptedOnce {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        if !std::mem::replace(&mut self.1, true) {
            return Err(std::io::ErrorKind::Interrupted.into());
        }
        self.0.read(buffer)
    }
}

const WHOLE: &[u8] = b"abcdefghij";

fn verifier_of(content: &[u8]) -> BitrotVerifier {
    let mut hasher = SHA256.new();
    hasher.write_from(content).unwrap();
    BitrotVerifier { algorithm: SHA256, sum: hasher.sum(&[]) }
}

#[test]
fn a_read_that_fails_is_a_faulty_drive_and_one_that_ends_early_is_the_end_of_the_file() {
    let mut buffer = [0u8; 4];

    read_exact_mapped(&mut ScriptedReader::new(WHOLE), &mut buffer).unwrap();
    assert_eq!(&buffer, b"abcd", "a read that works fills the buffer");

    let error = read_exact_mapped(&mut ScriptedReader::new(WHOLE).failing_after(2), &mut buffer).unwrap_err();
    assert!(is(&error, StorageError::FaultyDisk), "the EIO of a read is a faulty drive: {error:#}");

    let error = read_exact_mapped(&mut ScriptedReader::new(b"ab"), &mut buffer).unwrap_err();
    let kind = s3lite_errkit::find::<_, std::io::Error>(&error).map(std::io::Error::kind);
    assert_eq!(kind, Some(std::io::ErrorKind::UnexpectedEof), "a file shorter than its stat'ed size is the end of the file, as it is: {error:#}");
}

#[test]
fn a_verified_read_serves_its_bytes_only_when_the_whole_file_hashes_to_the_sum() {
    let mut verifier = verifier_of(WHOLE);
    let mut buffer = [0u8; 3];
    assert_eq!(read_verified(ScriptedReader::new(WHOLE), &mut buffer, 2, &mut verifier).unwrap(), 3);
    assert_eq!(&buffer, b"cde", "the bytes at the offset are served once the whole file is hashed");

    // a read that a signal interrupts is read again, as the copy of a file reads it
    let mut buffer = [0u8; 3];
    assert_eq!(read_verified(InterruptedOnce(ScriptedReader::new(WHOLE), false), &mut buffer, 2, &mut verifier).unwrap(), 3);
    assert_eq!(&buffer, b"cde");

    let mut wrong = verifier_of(b"abcdefghix");
    let error = read_verified(ScriptedReader::new(WHOLE), &mut buffer, 2, &mut wrong).unwrap_err();
    assert!(is(&error, StorageError::FileCorrupt), "a file that does not hash to the sum is bitrot, whatever its bytes at the offset: {error:#}");

    // The read fails while the bytes before the offset are hashed, while the bytes at the offset are read and while the
    // rest of the file is hashed: the failure of the file is the answer each time, and the sum is never compared.
    for fail_after in [1, 3, 5] {
        let error = read_verified(ScriptedReader::new(WHOLE).failing_after(fail_after), &mut buffer, 2, &mut verifier).unwrap_err();
        assert_eq!(carried_errno(&error), Some(libc::EIO), "a read that fails after {fail_after} bytes is the failure of the file: {error:#}");
    }

    // a number that is no algorithm hashes nothing: it is refused, whatever the file holds
    let mut unknown = BitrotVerifier { algorithm: s3lite_types::reloc::erasure::BitrotAlgorithm(99), sum: Vec::new() };
    let error = read_verified(ScriptedReader::new(WHOLE), &mut buffer, 2, &mut unknown).unwrap_err();
    assert!(is(&error, StorageError::BitrotHashAlgoInvalid), "{error:#}");

    let error = read_verified(ScriptedReader::new(b"abcd"), &mut buffer, 2, &mut verifier).unwrap_err();
    let kind = s3lite_errkit::find::<_, std::io::Error>(&error).map(std::io::Error::kind);
    assert_eq!(kind, Some(std::io::ErrorKind::UnexpectedEof), "a file that ends before the bytes asked for is the end of the file: {error:#}");
}
