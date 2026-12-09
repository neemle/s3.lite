//! The continuation marker under the compatibility profile, in a process of its own: it goes to the client, so its tag is the
//! product's own.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_metacache::cmd::*;
use vendor_fixture::install_compat;

#[test]
fn a_marker_carries_the_tag_of_the_product_both_ways() {
    install_compat();
    let mut options = ListPathOptions::default();
    assert_eq!(options.encode_marker("a/b"), "a/b[s3lite_cache:v2,return:]");
    options.marker = "a/b[s3lite_cache:v2,id:cache,p:3,s:7]".to_string();
    options.parse_marker();
    assert_eq!((options.marker.as_str(), options.id.as_str(), options.pool, options.set), ("a/b", "cache", 3, 7));
    assert_eq!(options.encode_marker("c"), "c[s3lite_cache:v2,id:cache,p:3,s:7]");
}
