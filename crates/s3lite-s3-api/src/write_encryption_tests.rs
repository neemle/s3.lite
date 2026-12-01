use super::*;

#[test]
fn bucket_encryption_validation_records_the_read_error_fallback_pending_dos_181() {
    // Preserve the current fallback on a stored configuration read error pending DOS-181.
    let config = bucket_encryption_for_write(Err(anyhow::anyhow!("stored bucket encryption could not be read")));
    assert!(config.is_none());
    let mut headers = http::HeaderMap::new();
    sse::BucketSSEConfig::apply(config.as_ref(), &mut headers, sse::ApplyOptions::default());
    assert!(!headers.contains_key(xhttp::AMZ_SERVER_SIDE_ENCRYPTION));
}
