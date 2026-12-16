//! The cleaning of an object through the metadata port: the bytes it writes back and the spelling it writes with.
use super::*;
use crate::cmd::xl_storage::metadata_format::naming;
use crate::cmd::xl_storage::xl_storage_clean::forget_unreferenced_inline;
use s3lite_kernel::domain::kernel::metaprefix::MetaPrefix;
use s3lite_kernel::domain::kernel::vendor::Vendor;
use s3lite_ports::ports::metadata::MetadataFormat;
use s3lite_stored_model::{
    ChecksumAlgorithm, CodingAlgorithm, DataDirId, DeleteMarker, Erasure, InlineData, Journal, ObjectVersion, Parts,
    Version, VersionId,
};
use s3lite_types::cmd::ErasureAlgo;
use s3lite_v1_meta::V1MetadataFormat;

const DIR_A: &str = "77777777-7777-4777-8777-777777777777";
const PREFIX: &str = "x-s3lite-internal-";

/// An object with two versions, one inline and one with a data directory, under a delete marker.
fn three_versions(drive: &XlStorage) -> XlMetaV2 {
    let mut xl = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    xl.add_version(inline_upload("photos", "obj", VERSION_A, b"hello"))
        .unwrap();
    xl.add_version(staged_upload("photos", "obj", VERSION_B, DIR_A))
        .unwrap();
    let mut marker = new_file_info("obj", 2, 2);
    marker.deleted = true;
    marker.version_id = "88888888-8888-4888-8888-888888888888".to_string();
    marker.mod_time = s3lite_time::Timestamp::from_secs_nanos(1_800_000_000, 0);
    xl.add_version(marker).unwrap();
    xl
}

#[tokio::test]
async fn cleaning_writes_back_the_bytes_of_the_object_without_the_stale_entry() {
    let (drive, dir) = open_drive("clean-port-bytes", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    let mut xl = three_versions(&drive);
    let expected = xl.append_to(vec![]).unwrap();
    xl.data.replace(STALE_INLINE_DIR, b"leftover");
    std::fs::create_dir_all(dir.child(&format!("photos/obj/{DIR_A}"))).unwrap();
    std::fs::create_dir_all(dir.child(&format!("photos/obj/{STRAY_DIR}"))).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), xl.append_to(vec![]).unwrap()).unwrap();

    drive.clean_abandoned_data(&ctx, "photos", "obj").await.unwrap();

    assert_eq!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), expected);
    assert!(
        holds(&dir, &format!("photos/obj/{DIR_A}")),
        "the directory of a version stays"
    );
    assert!(!holds(&dir, &format!("photos/obj/{STRAY_DIR}")));
}

#[tokio::test]
async fn cleaning_keeps_the_data_of_a_version_whose_values_the_codec_does_not_accept() {
    let (drive, dir) = open_drive("clean-port-refused", FORMAT);
    let ctx = Ctx::background();
    drive.make_vol(&ctx, "photos").await.unwrap();
    let mut xl = XlMetaV2::with_settings(drive.host.xl_meta_settings());
    xl.add_version(staged_upload("photos", "obj", VERSION_B, DIR_A))
        .unwrap();
    let (_, mut version) = xl.stored_versions().unwrap().remove(0);
    version.object_v2.as_mut().unwrap().erasure_algorithm = ErasureAlgo(9);
    xl.versions[0].meta = version.encode_msg(Vec::new());
    let expected = xl.append_to(vec![]).unwrap();
    xl.data.replace(STALE_INLINE_DIR, b"leftover");
    std::fs::create_dir_all(dir.child(&format!("photos/obj/{DIR_A}"))).unwrap();
    std::fs::write(dir.child("photos/obj/xl.meta"), xl.append_to(vec![]).unwrap()).unwrap();

    drive.clean_abandoned_data(&ctx, "photos", "obj").await.unwrap();

    assert!(holds(&dir, &format!("photos/obj/{DIR_A}")));
    assert_eq!(std::fs::read(dir.child("photos/obj/xl.meta")).unwrap(), expected);
}

fn entry(key: &[u8]) -> InlineData {
    InlineData {
        key: key.to_vec(),
        shard: b"shard".to_vec(),
    }
}

#[test]
fn only_unreferenced_inline_entries_are_dropped_and_a_damaged_name_stays() {
    let mut journal = Journal {
        inline: vec![entry(b"kept"), entry(b"stale"), entry(b"\xff")],
        inline_tail: b"tail".to_vec(),
        ..Default::default()
    };
    assert!(forget_unreferenced_inline(
        &mut journal,
        &[b"kept".to_vec(), b"absent".to_vec()]
    ));
    assert_eq!(journal.inline, [entry(b"kept"), entry(b"\xff")]);
    assert!(
        journal.inline_tail.is_empty(),
        "a rewritten section holds its entries only"
    );

    journal.inline_tail = b"tail".to_vec();
    assert!(!forget_unreferenced_inline(&mut journal, &[b"kept".to_vec()]));
    assert_eq!(journal.inline_tail, b"tail");
}

fn vendor() -> Vendor {
    let profile = include_str!("../../../../../../tests/fixtures/vendor_compat.txt");
    Vendor::new(profile.lines().next().unwrap().trim()).unwrap()
}

fn sealing(written: MetaPrefix, profile: MetaPrefix) -> V1MetadataFormat {
    V1MetadataFormat::new(naming(written, profile), 10, || 0)
}

fn marker_keys(format: &V1MetadataFormat, key: &str) -> Vec<Vec<u8>> {
    let mut marker = DeleteMarker::new(VersionId([1; 16]), 1);
    marker.system = Some(vec![(key.as_bytes().to_vec(), Vec::new())]);
    let sealed = format.seal(Version::DeleteMarker(marker), 0).unwrap();
    sealed.version.system().iter().map(|(key, _)| key.clone()).collect()
}

#[test]
fn the_default_profile_reads_the_internal_keys_of_every_name_and_a_named_one_its_own() {
    let written = |name: &str| format!("{name}data").into_bytes();
    let upstream = MetaPrefix::upstream_of(&vendor());
    let default = sealing(MetaPrefix::S3lite, MetaPrefix::S3lite);
    let named = sealing(upstream, upstream);

    assert_eq!(marker_keys(&default, "x-other-internal-data"), [written(PREFIX)]);
    assert_eq!(
        marker_keys(&named, "x-other-internal-data"),
        [written("x-other-internal-")]
    );
    assert_eq!(
        marker_keys(&named, &format!("{PREFIX}data")),
        [written(upstream.lower())]
    );
}

#[test]
fn user_metadata_is_written_in_the_spelling_of_the_prefix() {
    let upstream = MetaPrefix::upstream_of(&vendor());
    let object = ObjectVersion {
        id: VersionId([1; 16]),
        data_dir: DataDirId([2; 16]),
        erasure: Erasure {
            coding: CodingAlgorithm::ReedSolomon,
            checksum: ChecksumAlgorithm::HighwayStreaming,
            data_shards: 2,
            parity_shards: 2,
            block_size: 1,
            shard_index: 1,
            distribution: vec![1, 2, 3, 4],
        },
        parts: Parts::default(),
        size: 0,
        modified_ns: 1,
        system: None,
        user: Some(vec![(b"x-s3lite-meta-a".to_vec(), Vec::new())]),
    };

    let sealed = sealing(upstream, upstream)
        .seal(Version::Object(Box::new(object)), 0)
        .unwrap();

    let Version::Object(object) = sealed.version else {
        panic!("an object")
    };
    let expected = format!("x-{}-meta-a", vendor().name()).into_bytes();
    assert_eq!(object.user.unwrap()[0].0, expected);
}
