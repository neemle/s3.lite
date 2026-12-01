use super::*;

fn bytes_of(boxed: Box<dyn Any + Send + Sync>) -> Vec<u8> {
    *boxed.downcast::<Vec<u8>>().expect("every common spelling of a secret becomes a Vec<u8>")
}

#[test]
fn the_common_spellings_of_a_secret_all_reach_the_same_bytes() {
    assert_eq!(bytes_of("secret".into_key()), b"secret");
    assert_eq!(bytes_of(String::from("secret").into_key()), b"secret");
    assert_eq!(bytes_of((&String::from("secret")).into_key()), b"secret");
    assert_eq!(bytes_of(b"secret".as_slice().into_key()), b"secret");
    assert_eq!(bytes_of(b"secret".into_key()), b"secret", "an array reference is a key too");
    assert_eq!(bytes_of(vec![1u8, 2, 3].into_key()), vec![1u8, 2, 3]);
    assert_eq!(bytes_of((&vec![1u8, 2, 3]).into_key()), vec![1u8, 2, 3]);
}

#[test]
fn a_key_that_is_already_boxed_is_handed_through_unchanged() {
    let boxed: Box<dyn Any + Send + Sync> = Box::new(vec![7u8, 8]);
    assert_eq!(bytes_of(boxed.into_key()), vec![7u8, 8]);
}