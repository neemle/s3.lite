//! Unit tests of the parts that the public contract cannot reach (private constructors, helper seams).
use super::*;

fn stream() -> EncryptedStream {
    let w = NewWriter(Vec::<u8>::new());
    EncryptedStream {
        inner: Arc::new(parking_lot::Mutex::new(EncStreamInner { writer: w.inner.clone(), name: "s".into(), extra: Vec::new(), closed: false })),
    }
}

#[test]
fn every_estream_write_operation_reports_that_the_format_is_not_available() {
    let mut w = NewWriter(Vec::<u8>::new());
    let key = rsa::RsaPublicKey::new(rsa::BigUint::from(3233u32), rsa::BigUint::from(17u32)).unwrap();
    for e in [
        w.AddKeyEncrypted(&key).unwrap_err(),
        w.AddEncryptedStream("n", Some(b"extra")).err().unwrap(),
        w.AddError("msg").unwrap_err(),
        w.Close().unwrap_err(),
    ] {
        assert!(e.to_string().contains("is not implemented"), "{}", e);
    }
}

#[test]
fn an_encrypted_stream_refuses_writes_and_close() {
    let mut s = stream();
    let e = s.Write(b"data").unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::Unsupported);
    assert!(e.to_string().contains("EncryptedStream::Write"));
    assert!(std::io::Write::write(&mut s, b"data").is_err());
    assert!(std::io::Write::flush(&mut s).is_ok());
    assert!(s.Close().unwrap_err().to_string().contains("EncryptedStream::Close"));
    assert!(s.clone().Close().is_err());
}

#[test]
fn estream_constants_follow_the_container_format() {
    assert_eq!(Version, 2);
    assert_eq!([blockPlainKey, blockEncryptedKey, blockPlainStream, blockEncStream, blockEOS, blockEOF, blockError], [1, 2, 3, 4, 5, 6, 7]);
}

