use super::headers_key::{config_without_kms, customer_headers, info_of, stored};
use crate::cmd::{SSEDARE_PACKAGE_BLOCK_SIZE, SSEDARE_PACKAGE_META_SIZE, new_get_object_reader};
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::HTTPRangeSpec;
use s3lite_types::reloc::api_errors::TamperError;
use std::io::Cursor;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::io::AsyncReadExt;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_sse_customer_range_reads_the_appropriate_dare_package_and_unseals_it() {
    let host = config_without_kms();
    let headers = customer_headers(&[7; 32]);
    let first_package = SSEDARE_PACKAGE_BLOCK_SIZE as usize;
    let mut body = vec![0; first_package];
    body.extend_from_slice(b"retained-audit-record");
    let (metadata, bytes) = stored(host, headers.clone(), &body).await;
    let object = info_of(metadata, &bytes);
    let range = HTTPRangeSpec {
        start: (first_package + 1) as i64,
        end: (first_package + 7) as i64,
        ..Default::default()
    };
    let (mut wrap, start, length) =
        new_get_object_reader(host, Some(range), object.clone(), &ObjectOptions::default(), &headers)
            .await
            .unwrap();
    assert_eq!(start, SSEDARE_PACKAGE_BLOCK_SIZE + SSEDARE_PACKAGE_META_SIZE);
    assert_eq!(start + length, bytes.len() as i64);

    let encrypted_range = bytes[start as usize..(start + length) as usize].to_vec();
    let mut result = wrap(Box::new(Cursor::new(encrypted_range.clone())), &headers, Vec::new())
        .await
        .unwrap();
    let mut plaintext = Vec::new();
    result.reader.read_to_end(&mut plaintext).await.unwrap();
    assert_eq!(plaintext, &body[first_package + 1..=first_package + 7]);
    assert_eq!(result.obj_info.e_tag, object.e_tag);

    let closed = Arc::new(AtomicUsize::new(0));
    let observed = closed.clone();
    let cleanup = Box::new(move || {
        observed.fetch_add(1, Ordering::SeqCst);
    });
    let wrong_headers = customer_headers(&[9; 32]);
    assert!(
        wrap(Box::new(Cursor::new(encrypted_range)), &wrong_headers, vec![cleanup])
            .await
            .is_err()
    );
    assert_eq!(closed.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn encrypted_reads_refuse_unsatisfiable_ranges_and_corrupt_stored_sizes() {
    let host = config_without_kms();
    let headers = customer_headers(&[7; 32]);
    let (metadata, body) = stored(host, headers.clone(), b"audit record").await;
    let mut object = info_of(metadata, &body);
    let past_end = HTTPRangeSpec {
        start: 100,
        end: 199,
        ..Default::default()
    };
    let options = ObjectOptions::default();
    assert!(
        new_get_object_reader(host, Some(past_end), object.clone(), &options, &headers)
            .await
            .is_err()
    );

    object.size = SSEDARE_PACKAGE_META_SIZE - 1;
    let error = new_get_object_reader(host, None, object, &options, &headers)
        .await
        .err()
        .unwrap();
    assert!(s3lite_errkit::has(&error, &TamperError::ObjectTampered));
}
