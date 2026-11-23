//! The decrypter port of the object-info stems: a caller without a server passes `NoDecrypter`.
use s3lite_types::cmd::{MetaDecrypter, NoDecrypter};
use base64::Engine as _;

#[test]
fn a_decrypter_that_opens_nothing_leaves_the_checksum_sealed() {
    let dec = NoDecrypter;
    assert!(!dec.decrypts());
    assert!(dec.decrypt_object_meta(&Default::default(), &[], "k", vec![1]).is_err());
}
