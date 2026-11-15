//! Unit tests of the private DARE seam.
use super::*;

#[test]
fn an_unknown_dare_algorithm_id_is_rejected() {
    assert!(dareStream(0x7f, &[0u8; 32]).is_err());
    assert!(dareStream(aesGcm, &[0u8; 32]).is_ok());
    assert!(dareStream(c20p1305, &[0u8; 32]).is_ok());
}

#[test]
fn only_authenticity_failures_are_malicious_data() {
    let invalid = std::io::Error::new(std::io::ErrorKind::InvalidData, "bad package");
    assert_eq!(decryptError(invalid).to_string(), ErrMaliciousData().to_string());
    let io = std::io::Error::new(std::io::ErrorKind::BrokenPipe, "pipe closed");
    let err = decryptError(io);
    assert_eq!(err.to_string(), "pipe closed");
    assert_eq!(err.downcast_ref::<std::io::Error>().unwrap().kind(), std::io::ErrorKind::BrokenPipe);
}

#[test]
fn key_derivation_failures_name_the_cause() {
    assert_eq!(argonErr(argon2::Error::SaltTooShort).to_string(), "madmin: argon2: salt is too short");
    assert!(argon2IDKey(b"pw", b"x").is_err());
    assert_eq!(argon2IDKey(b"pw", &[1u8; 32]).unwrap().len(), 32);
}
