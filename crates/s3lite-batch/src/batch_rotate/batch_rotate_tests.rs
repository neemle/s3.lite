use super::*;
use crate::is_batch_job_unavailable;

#[test]
fn a_time_is_unset_at_the_epoch_and_in_the_year_one_and_set_otherwise() {
    assert!(is_unset(&Timestamp::from_unix(0, 0).unwrap()));
    assert!(is_unset(&Timestamp::from_unix(-62_135_596_800, 0).unwrap()), "the year one is the zero time of a Go program");
    assert!(!is_unset(&Timestamp::now()));
}

#[test]
fn an_object_that_is_being_moved_is_an_outage_of_the_job_and_any_other_error_stays_as_it_is() {
    let moving: Error = ERR_BATCH_ROTATE_MOVING.clone().into();
    assert!(is_batch_job_unavailable(&moving_as_unavailable(moving)));
    assert!(!is_batch_job_unavailable(&moving_as_unavailable(anyhow::anyhow!("a drive failed"))));
}

#[tokio::test]
async fn without_a_pool_layer_a_version_is_the_one_that_was_read() {
    let ctx = Ctx::background();
    let version = ObjectInfo { name: "key".into(), ..Default::default() };
    assert_eq!(batch_authoritative_version(None, &ctx, "bucket", "key", version.clone()).await.unwrap().name, "key");
    assert_eq!(batch_authoritative_read(None, &ctx, ObjRef { bucket: "bucket", object: "key" }, version).await.unwrap().name, "key");
}

#[test]
fn a_reader_tagged_by_another_is_tagged_with_the_etag_of_that_one() {
    use crate::batch_rotate::batch_rotate_tagged::BatchRotateTagged;
    use crate::internal::hash::{self, AnyReader};
    let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(b"abc".to_vec()))));
    let tag = std::sync::Arc::new(hash::new_reader(&Ctx::background(), source, hash::Options { size: 3, actual_size: 3, ..Default::default() }).unwrap());
    let tagged = BatchRotateTagged { inner: Box::new(std::io::Cursor::new(b"other bytes".to_vec())), tag: tag.clone() };
    assert!(tagged.is_tagger());
    assert_eq!(tagged.tagger_e_tag().map(|etag| etag.to_string()), Some(tag.e_tag().to_string()));
}
