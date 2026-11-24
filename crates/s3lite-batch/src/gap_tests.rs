//! The wire forms of the two type names of the batch jobs.
use crate::batch_replicate::BatchJobReplicateResourceType;
use crate::BatchKeyRotationType;
use std::borrow::Cow;

#[test]
fn the_type_names_of_the_batch_jobs_are_marshaled_and_read_back() {
    let rotation = BatchKeyRotationType(Cow::Borrowed("sse-s3"));
    let bytes = rotation.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchKeyRotationType(Cow::Borrowed(""));
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.0, "sse-s3");

    let resource = BatchJobReplicateResourceType(Cow::Borrowed("remote"));
    let bytes = resource.marshal_msg(Vec::new()).unwrap();
    let mut read = BatchJobReplicateResourceType(Cow::Borrowed(""));
    assert!(read.unmarshal_msg(&bytes).unwrap().is_empty());
    assert_eq!(read.0, "remote");
}
