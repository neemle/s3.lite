//! What every per-disk copy of a copied object is stamped with: the new version, the inline
//! flag of the source, and the tier-free keys the template carried.
use crate::erasure_object::metadata_stamp::MetadataStamp;
use crate::object_version_revision_tests::object_info;
use crate::prelude::HashMap;
use s3lite_time::Timestamp;

#[test]
fn a_copy_keeps_the_inline_flag_and_the_free_version_of_its_template() {
    let mut template = object_info();
    template.set_inline_data();
    template.set_tier_free_version_id("the-free-version");
    template.set_tier_free_version();

    let mut metadata = template.metadata.clone();
    metadata.insert("content-type".to_string(), "text/csv".to_string());
    let stamp = MetadataStamp::new(&mut template, Timestamp::from_secs_nanos(1_700_000_100, 0), "the-new-version", &metadata);

    assert!(stamp.inline_data, "the template carried its data inside xl.meta");
    assert_eq!(stamp.free_version_id, "the-free-version");
    assert!(stamp.free_version_marker);
    assert_eq!((template.version_id.as_str(), template.mod_time), ("the-new-version", Timestamp::from_secs_nanos(1_700_000_100, 0)), "the template is stamped before the copies are made");

    let mut copy = object_info();
    copy.set_inline_data();
    copy.data = Some(b"the report".to_vec());

    stamp.apply(&mut copy);

    assert_eq!(copy.data.as_deref(), Some(&b"the report"[..]), "an inlined copy keeps its data");
    assert!(copy.inline_data(), "the inline flag is put back after the metadata was replaced");
    assert_eq!(copy.tier_free_version_id(), "the-free-version");
    assert!(copy.tier_free_version(), "the copy is tier-free like the template");
    assert_eq!((copy.version_id.as_str(), copy.mod_time), ("the-new-version", Timestamp::from_secs_nanos(1_700_000_100, 0)));
    assert_eq!(copy.metadata.get("content-type").map(String::as_str), Some("text/csv"), "the copy takes the metadata of the copy request");
}

#[test]
fn a_copy_that_is_not_inlined_loses_the_data_of_its_template() {
    let mut template = object_info();
    let stamp = MetadataStamp::new(&mut template, Timestamp::from_secs_nanos(1_700_000_200, 0), "the-second-version", &HashMap::new());

    assert!(!stamp.inline_data, "the template kept its data in the shards");
    assert!(stamp.free_version_id.is_empty(), "nothing of this object is tier-free");
    assert!(!stamp.free_version_marker);

    let mut copy = object_info();
    copy.data = Some(b"the report".to_vec());

    stamp.apply(&mut copy);

    assert!(copy.data.is_none(), "data of a non-inlined object never travels inside xl.meta");
    assert!(!copy.inline_data());
    assert!(copy.metadata.is_empty(), "the copy request carried no user metadata");
    assert_eq!(copy.version_id, "the-second-version");
}
