//! Shard files written by a server of the current format, byte for byte.

use super::archives::{Volume, fixture};
use super::support::{BLOCK, HASH, all_sound, coder, in_memory, on_drives, without};
use crate::V1Shards;
use md5::{Digest, Md5};
use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::{ScanDepth, ShardError, ShardSource, ShardState};

fn md5_hex(bytes: &[u8]) -> String {
    Md5::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What the drives of a set hold, put in shard order by the `EcDist` their record states.
fn placed(distribution: &[u8], drives: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let mut placed: Vec<(&u8, Vec<u8>)> = distribution.iter().zip(drives).collect();
    placed.sort_by_key(|(shard, _)| *shard);
    placed.into_iter().map(|(_, file)| file).collect()
}

/// The same, with the distribution computed from the name.
fn by_shard(bucket: &str, name: &str, drives: Vec<Vec<u8>>) -> Vec<Vec<u8>> {
    let distribution = V1Shards
        .distribution(bucket, name.as_bytes(), drives.len())
        .expect("a set");
    placed(&distribution, drives)
}

/// Decodes the stored files, writes them again and rebuilds them with `lost` gone.
fn reproduces(coder: &dyn ShardCoder, stored: u64, files: &[Vec<u8>], lost: u32) -> Vec<u8> {
    let healthy = coder.decode_part(stored, &on_drives(files)).expect("reads");
    assert!(all_sound(&healthy.states));
    for shard in on_drives(files) {
        assert_eq!(coder.scan(stored, ScanDepth::Deep, shard), Ok(ShardState::Sound));
    }
    assert_eq!(coder.encode_part(&healthy.data).as_deref(), Ok(files));
    let degraded = coder.decode_part(stored, &without(files, lost)).expect("rebuilds");
    assert_eq!(degraded.data, healthy.data);
    healthy.data
}

#[test]
fn five_drives_three_data_two_parity() {
    let drive = |number| {
        let object = "bucket/testobj/2b4f7e41-df82-4a5e-a3c1-8df87f83332f/part.1";
        fixture(&format!(
            "reference_golden/buildscripts/cicd-corpus/disk{number}/{object}"
        ))
    };
    // The corpus directory is not the name the object was stored under, so the order comes from its record.
    let files = placed(&[3, 4, 5, 1, 2], (1..=5).map(drive).collect());
    let coder = coder(3, 2, BLOCK);
    for lost in [0b00011, 0b00101, 0b11000] {
        let part = reproduces(coder.as_ref(), 644_520, &files, lost);
        assert_eq!(md5_hex(&part), "9587ddd31fead633830366f45d221d56");
    }
}

#[test]
fn four_drives_three_parts_of_several_blocks() {
    let volume = Volume::open("reference_iam/vol_plain.tgz");
    let coder = coder(2, 2, BLOCK);
    let mut digests = Vec::new();
    for (part, stored) in [(1, 5 * BLOCK), (2, 5 * BLOCK), (3, BLOCK)] {
        let object = format!("data1/big/multi.bin/68f7265e-d68a-416d-884e-ee00f4578563/part.{part}");
        let drive = |number| volume.file(&format!("d{number}/{object}")).to_vec();
        let files = by_shard("data1", "big/multi.bin", (1..=4).map(drive).collect());
        let data = reproduces(coder.as_ref(), stored as u64, &files, 0b0011);
        digests.extend_from_slice(&Md5::digest(&data));
    }
    assert_eq!(md5_hex(&digests), "5c516d3d16b4314f27341107721fd69b");
}

/// The one inline shard of a metadata file: after the checksum of the metadata block come the version byte, a map of
/// one entry, its key and its value (node 1A section 7).
fn inline_shard(record: &[u8]) -> Vec<u8> {
    let block = u32::from_be_bytes(record[9..13].try_into().expect("a bin32 length")) as usize;
    let section = &record[13 + block + 5..];
    assert_eq!(&section[..3], [0x01, 0x81, 0xd9]);
    let value = &section[4 + usize::from(section[3])..];
    assert_eq!(value[0], 0xc4);
    value[2..2 + usize::from(value[1])].to_vec()
}

#[test]
fn inline_shards_of_a_small_object() {
    let volume = Volume::open("reference_iam/vol_plain.tgz");
    let drive = |number| inline_shard(volume.file(&format!("d{number}/data1/public/hello.txt/xl.meta")));
    let files = by_shard("data1", "public/hello.txt", (1..=4).map(drive).collect());
    let part = reproduces(coder(2, 2, BLOCK).as_ref(), 12, &files, 0b0011);
    assert_eq!(md5_hex(&part), "92ca037b319195f6c8f3821ab0aa25b8");
    let held = coder(2, 2, BLOCK).decode_part(12, &in_memory(&files)).expect("reads");
    assert_eq!(held.data, part);
}

#[test]
fn one_drive_without_parity() {
    let volume = Volume::open("reference_oracle/single.tar.gz");
    let object = "sse/sses3-large/f71c29db-5511-4c79-b272-29c1c29ce575/part.1";
    let files = vec![volume.file(object).to_vec()];
    let part = reproduces(coder(1, 0, BLOCK).as_ref(), 307_360, &files, 0);
    assert_eq!(part, &files[0][HASH..]);
}

/// Five of the twelve drives of a 7 + 5 set are in the sample: each verifies, and they are two short of the data.
#[test]
fn five_shards_of_seven_data_verify_and_do_not_suffice() {
    let volume = Volume::open("reference_golden/cmd/testdata/undeleteable-object.tgz");
    let object = "bucket/2/77ff6859-03aa-466e-8018-c477288f1092/part.1";
    let drive = |number| volume.file(&format!("multisitea/data/disterasure/xl{number}/{object}"));
    let order = V1Shards.distribution("bucket", b"2", 12).expect("a set");
    let mut files = vec![ShardSource::Absent; 12];
    for number in 1..=5 {
        files[usize::from(order[number - 1]) - 1] = ShardSource::Drive(drive(number));
    }
    let refused = coder(7, 5, BLOCK).decode_part(5 * BLOCK as u64, &files);
    assert_eq!(refused, Err(ShardError::TooFewShards { sound: 5, needed: 7 }));
}
