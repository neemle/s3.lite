//! The HTTP stack of the KES client: the client is rebuilt exactly when the client certificate changes.
use super::*;
use parking_lot::Mutex;
use std::sync::Arc;

fn certificate_of(seed_byte: u8) -> Certificate {
    generate_certificate(&[seed_byte; 32])
}

/// A stack whose client certificate is whatever the test last stored in the returned cell.
fn stack_with(initial: Certificate) -> (KesHttp, Arc<Mutex<Certificate>>) {
    let current = Arc::new(Mutex::new(initial));
    let source = current.clone();
    (KesHttp::new(Vec::new(), Box::new(move || source.lock().clone())), current)
}

fn cached_fingerprint(stack: &KesHttp) -> Option<Vec<u8>> {
    stack.cache.lock().as_ref().map(|(fingerprint, _)| fingerprint.clone())
}

#[test]
fn the_client_is_built_once_per_certificate_and_rebuilt_when_the_certificate_rotates() {
    let (first, second) = (certificate_of(1), certificate_of(2));
    let (stack, current) = stack_with(first.clone());
    assert_eq!(cached_fingerprint(&stack), None, "nothing is built before the first request");

    stack.client().expect("a client for the first certificate");
    assert_eq!(cached_fingerprint(&stack), Some(first.certificate.concat()));
    stack.client().expect("the cached client");
    assert_eq!(cached_fingerprint(&stack), Some(first.certificate.concat()), "an unchanged certificate keeps the cached client");

    *current.lock() = second.clone();
    stack.client().expect("a client for the rotated certificate");
    assert_eq!(cached_fingerprint(&stack), Some(second.certificate.concat()), "the rotated certificate replaces the cached client");
}

#[test]
fn a_private_key_under_no_pem_label_leaves_the_cache_untouched() {
    let (stack, current) = stack_with(certificate_of(1));
    stack.client().expect("a client for a usable certificate");
    let kept = cached_fingerprint(&stack);

    *current.lock() = Certificate { certificate: certificate_of(2).certificate, private_key: vec![0u8; 8] };
    let error = stack.client().expect_err("an unusable private key");
    assert_eq!(error.to_string(), "kes: unable to use the client certificate / private key");
    assert_eq!(cached_fingerprint(&stack), kept, "the working client stays cached");
}
