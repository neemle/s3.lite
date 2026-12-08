//! The continuation marker under the compatibility profile, in a process of its own: its tag is the one of the original server.
#[path = "../../../tests/vendor_fixture/mod.rs"]
mod vendor_fixture;
use s3lite_metacache::cmd::*;
use vendor_fixture::{expect, install_compat};

#[test]
fn a_marker_carries_the_tag_of_the_original_server_both_ways() {
    install_compat();
    let tag = expect("ident.metacache.LIST_CACHE_TAG");
    let mut options = ListPathOptions::default();
    assert_eq!(options.encode_marker("a/b"), format!("a/b[{tag}:v2,return:]"));
    options.marker = format!("a/b[{tag}:v2,id:cache,p:3,s:7]");
    options.parse_marker();
    assert_eq!((options.marker.as_str(), options.id.as_str(), options.pool, options.set), ("a/b", "cache", 3, 7));
    assert_eq!(options.encode_marker("c"), format!("c[{tag}:v2,id:cache,p:3,s:7]"));
}
