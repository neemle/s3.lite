//! An S2 block announces its decoded length in a varint (up to 2 GiB): the length never sizes the output buffer.
use s3lite_s2 as s2;

#[test]
fn an_s2_block_cannot_reserve_its_announced_decoded_size() {
    // varint 2^31 (the largest accepted decoded length), no payload behind it
    assert!(s2::decode_value(&[0x80, 0x80, 0x80, 0x80, 0x08]).is_err());
    // one more than the largest accepted length is refused outright
    assert!(s2::decode_value(&[0x81, 0x80, 0x80, 0x80, 0x08]).is_err());
    // a legitimate block: decoded length 5, literal "hello"
    assert_eq!(s2::decode_value(&[0x05, 0x10, b'h', b'e', b'l', b'l', b'o']).unwrap(), b"hello");
}
