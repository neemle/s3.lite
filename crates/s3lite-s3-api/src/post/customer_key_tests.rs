use super::tests::{BYTES, form};
use super::*;
use crate::s3::Adapter;
use md5::{Digest, Md5};
use s3s::S3;

/// SSE-C key material in form fields is held to the same rule as in headers: it is accepted over TLS only.
#[tokio::test]
async fn a_form_with_a_customer_key_is_accepted_over_tls_only() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use s3lite_types::reloc::api_errors::ERR_INSECURE_SSE_CUSTOMER_REQUEST;
    use std::sync::atomic::Ordering;

    let key = STANDARD.encode([31; 32]);
    let digest = STANDARD.encode(Md5::digest([31; 32]));
    let fields = [
        ("x-amz-server-side-encryption-customer-algorithm", "AES256"),
        ("x-amz-server-side-encryption-customer-key", key.as_str()),
        ("x-amz-server-side-encryption-customer-key-md5", digest.as_str()),
    ];

    let (request, objects, notifier) = form(&fields);
    let error = Adapter.post_object(request).await.unwrap_err();

    assert_eq!(error.code(), from_code(ERR_INSECURE_SSE_CUSTOMER_REQUEST).code());
    assert!(error.message().unwrap().contains("secure connection"));
    assert!(objects.asked().is_empty());
    assert!(notifier.calls.lock().is_empty());

    let (request, objects, _) = form(&fields);
    Prepared::of(&request.extensions).state.cells.rt.is_tls.store(true, Ordering::SeqCst);

    Adapter.post_object(request).await.unwrap();

    assert_eq!(objects.asked(), ["put_object document"]);
    assert_ne!(objects.put_writes.lock()[0].bytes, BYTES, "the object is stored encrypted");
}
