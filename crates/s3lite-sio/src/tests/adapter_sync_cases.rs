use super::*;
use std::io::{self, Cursor, Read, Write};

#[derive(Default)]
struct Source {
    input: Cursor<Vec<u8>>,
    fail: bool,
}

impl Read for Source {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.fail {
            return Err(io::Error::other("source unavailable"));
        }
        self.input.read(output)
    }
}

#[derive(Default)]
struct Destination {
    output: Vec<u8>,
    fail: bool,
}

impl Write for Destination {
    fn write(&mut self, input: &[u8]) -> io::Result<usize> {
        if self.fail {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "destination closed"));
        }
        self.output.write(input)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn one_shot_operations_refuse_an_invalid_key_before_reading_or_writing() {
    let mut src = Source {
        fail: true,
        ..Default::default()
    };
    let mut dst = Destination {
        fail: true,
        ..Default::default()
    };
    let enc_error = encrypt(&mut dst, &mut src, Config::default()).unwrap_err();
    let dec_error = decrypt(&mut dst, &mut src, Config::default()).unwrap_err();
    assert_eq!(enc_error.downcast_ref::<SioError>(), Some(&ERR_INVALID_KEY_SIZE));
    assert_eq!(dec_error.downcast_ref::<SioError>(), Some(&ERR_INVALID_KEY_SIZE));
    assert!(dst.output.is_empty());
}

#[test]
fn one_shot_copy_preserves_source_and_destination_errors() {
    let mut src = Source {
        fail: true,
        ..Default::default()
    };
    let mut dst = Destination::default();
    let error = encrypt(&mut dst, &mut src, dare_config()).unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().to_string(),
        "source unavailable"
    );
    assert!(dst.output.is_empty());

    let mut src = Source {
        input: Cursor::new(b"payload".to_vec()),
        fail: false,
    };
    dst.fail = true;
    let error = encrypt(&mut dst, &mut src, dare_config()).unwrap_err();
    assert_eq!(
        error.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::BrokenPipe
    );

    src.input.set_position(0);
    dst.fail = false;
    let count = encrypt(&mut dst, &mut src, dare_config()).unwrap();
    assert_eq!(count, 39);
    let mut input = Source {
        input: Cursor::new(dst.output),
        fail: false,
    };
    let mut output = Destination::default();
    assert_eq!(decrypt(&mut output, &mut input, dare_config()).unwrap(), 7);
    assert_eq!(output.output, b"payload");
}

#[test]
fn reader_constructors_offer_a_concrete_encoder_and_a_boxed_decoder() {
    let source = || Cursor::new(b"object part".as_slice());
    let error = encrypt_reader::<_, DareReader<_>>(source(), Config::default())
        .err()
        .unwrap();
    assert_eq!(error.downcast_ref::<SioError>(), Some(&ERR_INVALID_KEY_SIZE));

    let mut reader: DareReader<_> = encrypt_reader(source(), dare_config()).unwrap();
    assert_eq!(reader.read(&mut []).unwrap(), 0);
    let mut ciphertext = Vec::new();
    reader.read_to_end(&mut ciphertext).unwrap();
    let input = || Cursor::new(ciphertext.as_slice());
    let error = decrypt_reader::<_, DareReader<_>>(input(), Config::default())
        .err()
        .unwrap();
    assert_eq!(error.downcast_ref::<SioError>(), Some(&ERR_INVALID_KEY_SIZE));

    let mut reader: Box<dyn Read + Send> = decrypt_reader(Cursor::new(ciphertext), dare_config()).unwrap();
    let mut plain = Vec::new();
    reader.read_to_end(&mut plain).unwrap();
    assert_eq!(plain, b"object part");
}

#[test]
fn decrypting_into_buffers_preserves_prefixes_and_accepts_an_absent_destination() {
    let ciphertext = seal_dare(b"part data", dare_config());
    let input = ciphertext.as_slice();
    let output = decrypt_buffer(b"prefix: ".to_vec(), input, dare_config()).unwrap();
    assert_eq!(output, b"prefix: part data");
    let output = decrypt_buffer(Some(b"prefix: ".to_vec()), input, dare_config()).unwrap();
    assert_eq!(output, b"prefix: part data");
    assert_eq!(decrypt_buffer(None, input, dare_config()).unwrap(), b"part data");
}

#[test]
fn the_sync_decoder_distinguishes_empty_reads_source_errors_and_truncated_packages() {
    let error = decrypt_reader::<_, DareReader<_>>(Source::default(), Config::default())
        .err()
        .unwrap();
    assert_eq!(error.downcast_ref::<SioError>(), Some(&ERR_INVALID_KEY_SIZE));

    let ciphertext = seal_dare(b"data", dare_config());
    let input = Source {
        input: Cursor::new(ciphertext.clone()),
        fail: false,
    };
    let mut reader: DareReader<_> = decrypt_reader(input, dare_config()).unwrap();
    assert_eq!(reader.read(&mut []).unwrap(), 0);
    let mut output = Vec::new();
    reader.read_to_end(&mut output).unwrap();
    assert_eq!(output, b"data");

    let input = Source {
        fail: true,
        ..Default::default()
    };
    let mut reader: DareReader<_> = decrypt_reader(input, dare_config()).unwrap();
    assert_eq!(reader.read(&mut [0; 8]).unwrap_err().to_string(), "source unavailable");

    let input = Source {
        input: Cursor::new(ciphertext[..15].to_vec()),
        fail: false,
    };
    let mut reader: DareReader<_> = decrypt_reader(input, dare_config()).unwrap();
    let mut buffer = [0; 8];
    let error = reader.read(&mut buffer).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::UnexpectedEof);
    assert_eq!(buffer, [0; 8]);
}
