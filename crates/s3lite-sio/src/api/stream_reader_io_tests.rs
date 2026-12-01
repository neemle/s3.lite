use crate::AES_256_GCM;
use std::io::{self, Cursor, Read};

struct FaultingRead {
    input: Cursor<&'static [u8]>,
    next_error: Option<io::Error>,
}

impl Read for FaultingRead {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.input.position() == 0 {
            let amount = output.len().min(2);
            return self.input.read(&mut output[..amount]);
        }
        if let Some(error) = self.next_error.take() {
            return Err(error);
        }
        self.input.read(output)
    }
}

#[test]
fn a_source_timeout_remains_the_error_after_a_partial_read() {
    let data = b"previously staged contents";
    let input = FaultingRead {
        input: Cursor::new(data),
        next_error: Some(io::Error::new(io::ErrorKind::TimedOut, "temporary read timeout")),
    };
    let stream = AES_256_GCM.stream(&[6; 32]).unwrap();
    let nonce = [7; 8];
    let mut reader = stream.encrypt_reader(input, &nonce, None);

    for _ in 0..2 {
        let mut output = [0; 32];
        let error = reader.read(&mut output).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert_eq!(error.to_string(), "temporary read timeout");
        assert_eq!(output, [0; 32]);
        assert_eq!(reader.src.input.position(), 2);
    }
}

#[test]
fn a_read_interruption_can_resume_without_losing_buffered_input() {
    let data = b"previously staged contents";
    let input = FaultingRead {
        input: Cursor::new(data),
        next_error: Some(io::ErrorKind::Interrupted.into()),
    };
    let stream = AES_256_GCM.stream(&[6; 32]).unwrap();
    let nonce = [7; 8];
    let mut ciphertext = Vec::new();
    stream
        .encrypt_reader(input, &nonce, None)
        .read_to_end(&mut ciphertext)
        .unwrap();
    let mut restored = Vec::new();
    stream
        .decrypt_reader(Cursor::new(ciphertext), &nonce, None)
        .read_to_end(&mut restored)
        .unwrap();
    assert_eq!(restored, data);
}

#[test]
fn operating_system_errors_keep_the_raw_code() {
    let os_code = 13;
    let input = FaultingRead {
        input: Cursor::new(b"data"),
        next_error: Some(io::Error::from_raw_os_error(os_code)),
    };
    let stream = AES_256_GCM.stream(&[6; 32]).unwrap();
    let mut reader = stream.encrypt_reader(input, &[7; 8], None);

    for _ in 0..2 {
        let error = reader.read(&mut [0; 32]).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(os_code));
    }
}
