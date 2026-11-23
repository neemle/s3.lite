use crate::common::*;
use s3lite_metacache::cmd::*;
use std::sync::Arc;
use crate::entries::name_directory::es;

#[test]
fn resolving_entries_that_agree_loosely_keeps_the_better_ranked_one() {
    let signed = |byte: u8| obj_edited("k", &[(1, 100, false)], move |_, header| header.signature = [byte; 4]);
    let loose = || MetadataResolutionParams { dir_quorum: 1, obj_quorum: 1, bucket: "bkt".to_string(), strict: false, ..Default::default() };
    let high = signed(2);
    let (got, ok) = es(vec![high.clone(), signed(1)]).resolve(&mut loose());
    assert!(ok);
    assert_eq!(got.unwrap().metadata, high.metadata, "the later entry ranks lower and does not replace the first");
    let (got, ok) = es(vec![signed(1), high.clone()]).resolve(&mut loose());
    assert!(ok);
    assert_eq!(got.unwrap().metadata, high.metadata, "the later entry ranks higher and replaces the first");
}

#[test]
fn forwarding_and_truncating_with_reusable_buffers_gives_the_buffers_back() {
    let reusing = || {
        let mut list = sorted(vec![live("a"), live("c"), live("e"), live("g")]);
        list.reuse = true;
        list
    };
    let mut forwarded = reusing();
    forwarded.forward_to("d");
    assert_eq!(names(&forwarded.entries), ["e", "g"]);
    let mut passed = reusing();
    passed.forward_past("c");
    assert_eq!(names(&passed.entries), ["e", "g"]);
    let mut truncated = reusing();
    truncated.truncate(1);
    assert_eq!(names(&truncated.entries), ["a"]);
}
