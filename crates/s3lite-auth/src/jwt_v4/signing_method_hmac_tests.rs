use super::*;
use crate::jwt_v4::get_signing_method;

fn method(alg: &str, hash: crypto::Hash) -> SigningMethodHMAC {
    SigningMethodHMAC { name: alg.to_string(), hash }
}

#[test]
fn an_hmac_signature_round_trips_for_every_hash() {
    for (alg, hash, size) in [("HS256", crypto::SHA256, 32usize), ("HS384", crypto::SHA384, 48), ("HS512", crypto::SHA512, 64)] {
        let method = method(alg, hash);
        assert_eq!(method.alg(), alg);
        let signature = method.sign("a.b", &b"secret".to_vec()).expect("hmac signs with bytes");
        assert_eq!(decode_segment(&signature).expect("the signature is base64url").len(), size, "{alg} signs to its digest");
        method.verify("a.b", &signature, &b"secret".to_vec()).expect("the same key verifies");
    }
}

#[test]
fn every_spelling_of_the_secret_signs_and_verifies_the_same_way() {
    let method = method("HS256", crypto::SHA256);
    let signature = method.sign("a.b", &b"secret".to_vec()).expect("signing works");
    let boxed: Box<[u8]> = b"secret".to_vec().into_boxed_slice();
    let static_slice: &'static [u8] = b"secret";
    method.verify("a.b", &signature, &String::from("secret")).expect("a String key verifies");
    method.verify("a.b", &signature, &boxed).expect("a boxed slice verifies");
    method.verify("a.b", &signature, &static_slice).expect("a static slice verifies");
    assert_eq!(method.sign("a.b", &String::from("secret")).expect("a String key signs"), signature);
    assert_eq!(method.sign("a.b", &boxed).expect("a boxed slice signs"), signature);
    assert_eq!(method.sign("a.b", &static_slice).expect("a static slice signs"), signature);
}

#[test]
fn another_key_or_another_message_never_verifies() {
    let method = method("HS256", crypto::SHA256);
    let signature = method.sign("a.b", &b"secret".to_vec()).expect("signing works");
    for (message, signature, key) in [
        ("a.b", signature.clone(), b"other".to_vec()),
        ("a.c", signature.clone(), b"secret".to_vec()),
        ("a.b", encode_segment(&vec![0u8; 32]), b"secret".to_vec()),
        ("a.b", encode_segment(&vec![0u8; 10]), b"secret".to_vec()),
    ] {
        let error = method.verify(message, &signature, &key).err().expect("this signature is not valid here");
        assert_eq!(error.to_string(), "signature is invalid", "a signature of another length is simply not this signature");
    }
}

#[test]
fn a_signature_that_is_not_base64url_is_reported_as_such() {
    let method = method("HS256", crypto::SHA256);
    let error = method.verify("a.b", "!!!", &b"secret".to_vec()).err().expect("not base64url");
    assert!(error.downcast_ref::<base64::DecodeError>().is_some(), "the decoder says why: {error}");
}

#[test]
fn a_key_that_is_not_a_secret_is_refused_before_anything_is_computed() {
    let method = method("HS256", crypto::SHA256);
    let error = method.sign("a.b", &42u32).err().expect("a number is not a key");
    assert_eq!(error.to_string(), "key is of invalid type");
    let error = method.verify("a.b", "AAA", &42u32).err().expect("the same for verification");
    assert_eq!(error.to_string(), "key is of invalid type");
}

#[test]
fn a_hash_without_an_hmac_implementation_cannot_be_used() {
    let method = method("HS999", crypto::SHA3_256);
    assert_eq!(method.alg(), "HS999", "the name is whatever the method was registered under");
    let error = method.sign("a.b", &b"secret".to_vec()).err().expect("SHA3 has no hmac here");
    assert_eq!(error.to_string(), "the requested hash function is unavailable");
    let error = method.verify("a.b", "AAA", &b"secret".to_vec()).err().expect("and it cannot verify either");
    assert_eq!(error.to_string(), "the requested hash function is unavailable");
}

#[test]
fn a_cloned_method_is_the_same_method() {
    let method = method("HS256", crypto::SHA256);
    let cloned = method.clone_arc();
    assert_eq!(cloned.alg(), "HS256");
    let signature = cloned.sign("a.b", &b"secret".to_vec()).expect("the clone signs");
    method.verify("a.b", &signature, &b"secret".to_vec()).expect("the original verifies the clone's signature");
    assert_eq!(get_signing_method("HS256").expect("the registry builds the same method").alg(), method.alg());
}
