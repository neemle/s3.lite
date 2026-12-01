use crate::{AES_256_GCM, DEFAULT_BUF_SIZE, NOT_AUTHENTIC, SioError, TAG_SIZE};
use std::io::{self, Cursor, Read};

struct FaultingRead<'a> {
    input: Cursor<&'a [u8]>,
    next_error: Option<io::Error>,
}

impl Read for FaultingRead<'_> {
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

fn memory_source(input: &[u8]) -> FaultingRead<'_> {
    FaultingRead {
        input: Cursor::new(input),
        next_error: None,
    }
}

#[test]
fn stream_readers_preserve_input_across_partial_reads_and_fragment_boundaries() {
    let payload = vec![42; DEFAULT_BUF_SIZE + 17];
    let stream = AES_256_GCM.stream(&[4; 32]).unwrap();
    let nonce = [5; 8];
    let mut ciphertext = Vec::new();
    stream
        .encrypt_reader(memory_source(&payload), &nonce, Some(b"metadata"))
        .read_to_end(&mut ciphertext)
        .unwrap();
    assert_eq!(ciphertext.len(), payload.len() + 2 * TAG_SIZE);

    let mut plaintext = Vec::new();
    stream
        .decrypt_reader(memory_source(&ciphertext), &nonce, Some(b"metadata"))
        .read_to_end(&mut plaintext)
        .unwrap();
    assert_eq!(plaintext, payload);
}

#[test]
fn an_incomplete_tag_and_wrong_associated_data_keep_authentication_failed() {
    let stream = AES_256_GCM.stream(&[2; 32]).unwrap();
    let nonce = [3; 8];
    let mut ciphertext = Vec::new();
    stream
        .encrypt_reader(memory_source(b"config value"), &nonce, Some(b"config A"))
        .read_to_end(&mut ciphertext)
        .unwrap();

    for (input, ad) in [
        (&ciphertext[..TAG_SIZE - 1], b"config A"),
        (ciphertext.as_slice(), b"config B"),
    ] {
        let mut reader = stream.decrypt_reader(memory_source(input), &nonce, Some(ad));
        let mut output = [0; 16];
        for _ in 0..2 {
            let error = reader.read(&mut output).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::InvalidData);
            assert_eq!(
                error.get_ref().unwrap().downcast_ref::<SioError>(),
                Some(&NOT_AUTHENTIC)
            );
            assert_eq!(output, [0; 16]);
        }
    }
}
