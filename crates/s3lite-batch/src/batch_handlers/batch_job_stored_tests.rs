//! The form a job takes on a volume under another vendor name.
#![warn(unused_must_use)]
use super::*;
use crate::batch_replicate::batch_job_replicate_resource_remote;

#[path = "../../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;

#[test]
fn a_stored_job_names_a_server_of_the_same_product_after_the_vendor_of_the_volume() {
    let compat = vendor_fixture::compat_vendor();
    let mut job = BatchJobRequest { id: "job-1".to_string(), ..Default::default() };
    let mut replicate = BatchJobReplicateV1::default();
    replicate.source.type_ = batch_job_replicate_resource_remote();
    replicate.target.type_ = crate::BATCH_JOB_REPLICATE_RESOURCE_S3;
    job.replicate = Some(replicate);

    let stored = job.stored(&compat);
    let mut raw = BatchJobRequest::default();
    raw.unmarshal_msg(&stored).expect("the job is stored as msgp");
    let raw = raw.replicate.expect("a replicate job");
    assert_eq!((raw.source.type_.0.as_ref(), raw.target.type_.0.as_ref()), (compat.name(), "s3"));

    let loaded = BatchJobRequest::from_stored(&stored, &compat).expect("the job is read back").replicate.expect("a replicate job");
    assert!(loaded.source.type_ == batch_job_replicate_resource_remote() && loaded.target.type_ == crate::BATCH_JOB_REPLICATE_RESOURCE_S3);
}
