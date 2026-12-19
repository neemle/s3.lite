use super::{DecodeRange, DecodeRequest, ReadPlan};
use crate::cmd::erasure_coding::new_erasure;
use s3lite_ctx::Ctx;
use s3lite_types::domain::types::typed_errors::RequestError;

#[tokio::test]
async fn an_overflowing_range_is_rejected_before_reading() {
    let ctx = Ctx::background();
    let erasure = new_erasure(&ctx, 2, 1, 1024).unwrap();
    let request = DecodeRequest {
        range: DecodeRange { offset: i64::MAX - 10, length: 11 },
        plan: ReadPlan { total_length: i64::MAX, prefer: &[] },
    };
    let mut output = Vec::new();
    let (written, error) = erasure.decode_value(&ctx, &mut output, Vec::new(), &request).await;
    assert_eq!(written, -1);
    assert!(matches!(error.unwrap().downcast_ref::<RequestError>(), Some(RequestError::InvalidArgument)));
    assert!(output.is_empty());
}

// A geometry the shard format refuses has no shard lengths: the readers are not built and nothing is read or written.
#[tokio::test]
async fn a_read_or_heal_with_a_geometry_without_shard_lengths_fails_before_reading() {
    let ctx = Ctx::background();
    let empty = crate::cmd::erasure_coding::Erasure::default();
    let request = DecodeRequest { range: DecodeRange { offset: 0, length: 1 }, plan: ReadPlan { total_length: 1, prefer: &[] } };
    let mut output = Vec::new();
    let (written, error) = empty.decode_value(&ctx, &mut output, Vec::new(), &request).await;
    assert_eq!((written, error.is_some(), output.is_empty()), (-1, true, true));

    let mut writers = Vec::new();
    assert!(empty.heal(&ctx, &mut writers, Vec::new(), &ReadPlan { total_length: 1, prefer: &[] }).await.is_err());

    let erasure = new_erasure(&ctx, 2, 1, 1024).unwrap();
    assert!(super::new_parallel_reader(Vec::new(), &empty, 0, 1, &[]).is_err());
    assert!(super::new_parallel_reader(Vec::new(), &erasure, 0, -2, &[]).is_err(), "a length that is no length");
}
