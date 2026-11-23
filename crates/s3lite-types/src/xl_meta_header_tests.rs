//! The xl.meta file header, the algorithm and flag vocabulary, and the version headers that index the versions of a file.

use crate::cmd::xl_storage_format_v2::constants::DELETE_TYPE;
use crate::cmd::xl_storage_format_v2::erasure_algo::ErasureAlgo;
use crate::cmd::xl_storage_format_v2::constants::HIGHWAY_HASH;
use crate::cmd::xl_storage_format_v2::constants::INVALID_ERASURE_ALGO;
use crate::cmd::xl_storage_format_v2::constants::INVALID_VERSION_TYPE;
use crate::cmd::xl_storage_format_v2::constants::LAST_CHECKSUM_ALGO;
use crate::cmd::xl_storage_format_v2::constants::LAST_ERASURE_ALGO;
use crate::cmd::xl_storage_format_v2::constants::LEGACY_TYPE;
use crate::cmd::xl_storage_format_v2::constants::XL_VERSION_CURRENT;
use crate::cmd::xl_storage_format_v2::xl_flags::XlFlags;
use crate::cmd::xl_storage_format_v2::xl_meta_v2_version_header::XlMetaV2VersionHeader;
use crate::cmd::xl_storage_format_v2::sys_meta::check_xl2_v1;
use crate::cmd::xl_storage_format_v2::sys_meta::is_xl2_v1_format;
use crate::cmd::xl_storage_format_v2::constants::XL_HEADER;
use crate::cmd::xl_storage_format_v2::constants::LAST_VERSION_TYPE;
use crate::cmd::xl_storage_format_v2::constants::INVALID_CHECKSUM_ALGO;
use crate::cmd::xl_storage_format_v2::{


    OBJECT_TYPE, REED_SOLOMON, XL_FLAG_FREE_VERSION, XL_FLAG_INLINE_DATA, XL_FLAG_USES_DATA_DIR,

};

#[test]
fn the_vocabulary_is_valid_between_its_sentinels() {
    assert!(!INVALID_VERSION_TYPE.valid() && OBJECT_TYPE.valid() && DELETE_TYPE.valid() && LEGACY_TYPE.valid());
    assert!(!LAST_VERSION_TYPE.valid());
    assert!(!INVALID_ERASURE_ALGO.valid() && REED_SOLOMON.valid() && !LAST_ERASURE_ALGO.valid());
    assert!(!INVALID_CHECKSUM_ALGO.valid() && HIGHWAY_HASH.valid() && !LAST_CHECKSUM_ALGO.valid());
}

#[test]
fn an_erasure_algorithm_has_a_name_and_an_unknown_one_shows_its_number() {
    assert_eq!(REED_SOLOMON.string(), "ReedSolomon");
    assert_eq!(INVALID_ERASURE_ALGO.string(), "invalidErasureAlgo");
    assert_eq!(ErasureAlgo(9).string(), "ErasureAlgo(9)");
}

#[test]
fn flags_are_tested_and_combined_bitwise() {
    let mut flags = XlFlags(0);
    flags |= XL_FLAG_FREE_VERSION;
    flags |= XL_FLAG_INLINE_DATA;
    assert_eq!(flags, XlFlags(0b101));
    assert_eq!(XL_FLAG_FREE_VERSION | XL_FLAG_INLINE_DATA, flags);
    assert_eq!(flags & XL_FLAG_INLINE_DATA, XL_FLAG_INLINE_DATA);
    assert_eq!(flags & XL_FLAG_USES_DATA_DIR, XlFlags(0));
}

#[test]
fn a_file_without_the_header_or_with_a_newer_format_is_refused() {
    let current = XL_VERSION_CURRENT.to_vec();
    let with_payload = |header: &[u8], version: &[u8]| [header, version, b"payload".as_slice()].concat();

    let buffer = with_payload(&XL_HEADER, &current);
    let (payload, major, minor) = check_xl2_v1(&buffer).unwrap();
    assert_eq!((payload, major, minor), (b"payload".as_slice(), 1, 3));
    assert!(is_xl2_v1_format(&buffer));

    // The first layout has the text "1   " in place of the numbers and counts as 1.0.
    let first_layout = with_payload(&XL_HEADER, b"1   ");
    let (_, major, minor) = check_xl2_v1(&first_layout).unwrap();
    assert_eq!((major, minor), (1, 0));

    let short = check_xl2_v1(&XL_HEADER).unwrap_err();
    assert_eq!(short.to_string(), "xlMeta: no data");
    let eight_bytes = check_xl2_v1(&[XL_HEADER.as_slice(), &current].concat()).unwrap_err();
    assert_eq!(eight_bytes.to_string(), "xlMeta: no data", "a header without any payload holds nothing");

    let wrong_magic = check_xl2_v1(&with_payload(b"XL1 ", &current)).unwrap_err();
    assert!(wrong_magic.to_string().starts_with("xlMeta: unknown XLv2 header, expected [88, 76, 50, 32], got [88, 76, 49, 32]"), "{wrong_magic}");
    assert!(!is_xl2_v1_format(&with_payload(b"XL1 ", &current)));

    let future = check_xl2_v1(&with_payload(&XL_HEADER, &[2, 0, 0, 0])).unwrap_err();
    assert_eq!(future.to_string(), "xlMeta: unknown major version 2 found");
}

fn header(version: u8, modified: i64) -> XlMetaV2VersionHeader {
    XlMetaV2VersionHeader { version_id: [version; 16], mod_time: modified, type_: OBJECT_TYPE, ..Default::default() }
}

#[test]
fn erasure_coding_is_known_when_both_counts_are_set() {
    let coded = XlMetaV2VersionHeader { ec_n: 2, ec_m: 4, ..header(1, 1) };
    assert!(coded.has_ec());
    assert!(!XlMetaV2VersionHeader { ec_n: 2, ..header(1, 1) }.has_ec());
    assert!(!XlMetaV2VersionHeader { ec_m: 4, ..header(1, 1) }.has_ec());
}

#[test]
fn two_headers_match_when_version_type_and_erasure_coding_agree() {
    let coded = XlMetaV2VersionHeader { ec_n: 2, ec_m: 4, ..header(1, 10) };
    // The signature and the modification time of a version with an id do not take part.
    assert!(coded.matches_not_strict(XlMetaV2VersionHeader { signature: [1, 2, 3, 4], mod_time: 99, ..coded }));
    assert!(!coded.matches_not_strict(header(2, 10)), "another version");
    assert!(!coded.matches_not_strict(XlMetaV2VersionHeader { type_: DELETE_TYPE, ..coded }), "another type");
    assert!(!coded.matches_not_strict(XlMetaV2VersionHeader { ec_m: 5, ..coded }), "another erasure layout");
    assert!(!coded.matches_not_strict(XlMetaV2VersionHeader { ec_n: 3, ..coded }), "another erasure layout");
    assert!(coded.matches_not_strict(header(1, 10)), "an older file has no erasure coding in the header");
    assert!(XlMetaV2VersionHeader { ec_n: 0, ec_m: 0, ..coded }.matches_not_strict(coded));
}

#[test]
fn the_null_version_matches_only_with_the_same_modification_time() {
    let null = XlMetaV2VersionHeader { version_id: [0; 16], ..header(0, 10) };
    assert!(null.matches_not_strict(XlMetaV2VersionHeader { signature: [9; 4], ..null }));
    assert!(!null.matches_not_strict(XlMetaV2VersionHeader { mod_time: 11, ..null }));
}

#[test]
fn headers_sort_by_time_then_type_signature_id_and_flags() {
    let base = header(5, 100);
    assert!(!base.sorts_before(base), "a header does not sort before itself");

    assert!(XlMetaV2VersionHeader { mod_time: 200, ..base }.sorts_before(base), "the newest first");
    assert!(!base.sorts_before(XlMetaV2VersionHeader { mod_time: 200, ..base }));

    let delete = XlMetaV2VersionHeader { type_: DELETE_TYPE, ..base };
    assert!(base.sorts_before(delete), "the lower type first");
    assert!(!delete.sorts_before(base));

    let signed = XlMetaV2VersionHeader { signature: [0, 0, 0, 7], ..base };
    assert!(signed.sorts_before(base), "the greater signature first");
    assert!(!base.sorts_before(signed));
}

#[test]
fn headers_sort_by_id_and_flags_and_ignore_the_erasure_layout() {
    let base = header(5, 100);
    let other_id = XlMetaV2VersionHeader { version_id: [6; 16], ..base };
    assert!(other_id.sorts_before(base), "the greater id first");
    assert!(!base.sorts_before(other_id));

    let flagged = XlMetaV2VersionHeader { flags: XL_FLAG_INLINE_DATA, ..base };
    assert!(flagged.sorts_before(base), "the greater flags first");
    assert!(!base.sorts_before(flagged));

    let coded = XlMetaV2VersionHeader { ec_n: 1, ec_m: 2, ..base };
    assert!(!coded.sorts_before(base) && !base.sorts_before(coded), "the erasure layout does not order headers");
}

#[test]
fn the_flags_of_a_header_tell_free_versions_and_data_directories() {
    let plain = header(1, 1);
    assert!(!plain.free_version() && !plain.uses_data_dir());
    assert!(XlMetaV2VersionHeader { flags: XL_FLAG_FREE_VERSION, ..plain }.free_version());
    assert!(XlMetaV2VersionHeader { flags: XL_FLAG_USES_DATA_DIR, ..plain }.uses_data_dir());
}
