use super::NoBody;
use crate::internal::ioutil::IoCloser;
use std::io::Read;

#[test]
fn no_body_is_empty_and_closes_without_a_word() {
    let mut body = NoBody;
    let mut buffer = [0u8; 4];
    assert_eq!(body.read(&mut buffer).unwrap(), 0);
    body.close().unwrap();
}
