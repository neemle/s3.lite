//! The server's own answers behind the crate assertions the owner approved to rewrite (DOS-320).

use super::spelled;
use super::shard_support::old_coder;
use s3lite_ctx::Ctx;
use s3lite_erasure::cmd::new_erasure;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::objnames::{encode_dir_object, is_valid_object_prefix};
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_types::cmd::new_file_info;

#[test]
fn the_server_drops_every_trailing_dash_of_a_prefix_setting() {
    let vendor = Vendor::new(spelled("{v}")).unwrap();
    for value in [spelled("x-{v}-internal--"), "upstream--"] {
        let read = MetaPrefix::parse_for(&vendor, value).map(|prefix| prefix.lower().to_string());
        assert_eq!(read.ok().as_deref(), Some(spelled("x-{v}-internal-")), "{value}");
    }
}

#[test]
fn the_server_takes_a_leading_slash_and_refuses_the_other_unclean_keys() {
    for key in ["/a", "/"] {
        assert!(is_valid_object_prefix(key), "{key:?}");
    }
    for key in ["//", ".", "..", "./", "../", "a//b", "a//", "a/./b", "a/../b", "a/..", "../a", "a/.", "//a"] {
        assert!(!is_valid_object_prefix(key), "{key:?}");
    }
    assert_eq!(path_join(&["bucket", &encode_dir_object("/a")]), "bucket/a");
    assert_eq!(encode_dir_object("/"), "__XLDIR__");
}

#[test]
fn the_server_codes_up_to_256_shards_of_both_kinds() {
    for (data_shards, parity_shards) in [(2, 3), (9, 8), (128, 128)] {
        assert!(old_coder(data_shards, parity_shards).data_blocks > 0);
    }
    let refused = |data: usize, parity: usize| new_erasure(&Ctx::background(), data, parity, 64).is_err();
    assert!(refused(200, 57) && refused(255, 255) && refused(0, 0));
    assert!(new_file_info("bucket/name", 0, 0).erasure.distribution.is_empty());
}
