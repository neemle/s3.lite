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
