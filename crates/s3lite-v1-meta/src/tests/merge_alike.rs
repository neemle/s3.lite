//! The merge of the lists of versions of the drives of a set, made by the server's code and by the codec from the same
//! records: the same versions, from the same drives, in the same order.
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{MergeRule, VersionEntry};
use s3lite_types::cmd::{FileInfo, XlMetaSettings, XlMetaV2, XlMetaV2ShallowVersion, merge_xlv2_versions};

use super::deleting::apart;
use super::deleting_support::record_of;
use super::writing_support::{FIRST, SECOND, THIRD, info, marker_info, prefixes, settings};
use crate::drive_format;

const IDS: [&str; 4] = ["", FIRST, SECOND, THIRD];

/// A list of numbers the cases are drawn from; the same for every run.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % sides
    }
}

/// The version of the id as one drive holds it: absent, newer, a marker, of another layout, of another directory, or as
/// the other drives hold it.
fn held(id: &str, base: i64, dice: &mut Dice) -> Option<FileInfo> {
    let mut found = info(id, base);
    match dice.roll(9) {
        0 => return None,
        1 => found = info(id, base + 1),
        2 => found = marker_info(id, base),
        3 => {
            found.erasure.data_blocks = 3;
            found.erasure.parity_blocks = 1;
        }
        4 => found = apart(id, base),
        _ => {}
    }
    Some(found)
}

fn drive(dice: &mut Dice, setup: XlMetaSettings) -> Option<Vec<u8>> {
    let infos: Vec<FileInfo> = IDS
        .iter()
        .zip([400, 300, 200, 100])
        .filter_map(|(id, base)| held(id, base, dice))
        .collect();
    (!infos.is_empty()).then(|| record_of(setup, &infos))
}

pub(super) fn server_list(setup: XlMetaSettings, record: &Option<Vec<u8>>) -> Vec<XlMetaV2ShallowVersion> {
    let Some(record) = record else { return Vec::new() };
    let mut server = XlMetaV2::with_settings(setup);
    server.load_or_convert(record).unwrap();
    server.versions.clone()
}

pub(super) fn codec_list(setup: XlMetaSettings, record: &Option<Vec<u8>>) -> Vec<VersionEntry> {
    let Some(record) = record else { return Vec::new() };
    drive_format(setup).decode(record).unwrap().versions
}

fn same(expected: &[XlMetaV2ShallowVersion], found: &[VersionEntry], case: &str) {
    assert_eq!(expected.len(), found.len(), "{case}: how many versions");
    for (at, (version, entry)) in expected.iter().zip(found).enumerate() {
        let header = &version.header;
        assert_eq!(header.version_id, entry.listed.id.0, "{case}: the id at {at}");
        assert_eq!(header.mod_time, entry.listed.modified_ns, "{case}: the time at {at}");
        assert_eq!(header.signature, entry.fingerprint, "{case}: the signature at {at}");
        assert_eq!(header.free_version(), entry.flags.free_version, "{case}: the free flag at {at}");
        assert_eq!((header.ec_n, header.ec_m), (entry.shards.parity, entry.shards.data), "{case}: the layout at {at}");
    }
}

fn merge_alike(setup: XlMetaSettings, drives: &[Option<Vec<u8>>], case: &str) {
    let server: Vec<Vec<XlMetaV2ShallowVersion>> = drives.iter().map(|record| server_list(setup, record)).collect();
    let codec: Vec<Vec<VersionEntry>> = drives.iter().map(|record| codec_list(setup, record)).collect();
    let lists: Vec<&[VersionEntry]> = codec.iter().map(Vec::as_slice).collect();
    for quorum in 1..=drives.len() + 1 {
        for strict in [false, true] {
            for wanted in [0, 1, 2, 3] {
                let expected = merge_xlv2_versions(quorum, strict, wanted, &server);
                let found = drive_format(setup).merge(&lists, MergeRule { quorum, strict, wanted });
                same(&expected, &found, &format!("{case}, quorum {quorum}, strict {strict}, wanted {wanted}"));
            }
        }
    }
}

#[test]
fn the_lists_of_drives_that_agree_merge_as_the_server_merges_them() {
    for prefix in prefixes() {
        let setup = settings(prefix, i64::MAX);
        let all = record_of(setup, &[info(THIRD, 400), info(SECOND, 300), info(FIRST, 200), info("", 100)]);
        let short = record_of(setup, &[info(SECOND, 300), info(FIRST, 200)]);
        for count in 1..=5 {
            let same_everywhere: Vec<Option<Vec<u8>>> = (0..count).map(|_| Some(all.clone())).collect();
            merge_alike(setup, &same_everywhere, "the same everywhere");
            let mut one_short = same_everywhere.clone();
            one_short[count - 1] = Some(short.clone());
            merge_alike(setup, &one_short, "one drive short");
            let mut one_gone = same_everywhere.clone();
            one_gone[0] = None;
            merge_alike(setup, &one_gone, "one drive without any");
        }
    }
}

#[test]
fn the_lists_of_drives_that_differ_merge_as_the_server_merges_them() {
    let setup = settings(s3lite_kernel::domain::kernel::metaprefix::MetaPrefix::S3lite, i64::MAX);
    for seed in 1..=150u64 {
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let count = 1 + dice.roll(5) as usize;
        let drives: Vec<Option<Vec<u8>>> = (0..count).map(|_| drive(&mut dice, setup)).collect();
        merge_alike(setup, &drives, &format!("seed {seed}"));
    }
}
