use super::{ShardCoder, ShardError};
use reed_solomon_erasure::{Error, galois_8::ReedSolomon};

#[test]
fn padding_and_reconstruction_agree_for_a_short_block() {
    let coder = ShardCoder::new(3, 1).unwrap();
    let mut shards = coder.split(b"cabde").unwrap();
    assert_eq!(shards, [b"ca", b"bd", b"e\0", b"\0\0"].map(|bytes| bytes.to_vec()));
    coder.encode(&mut shards).unwrap();
    let original = shards.clone();
    shards[1].clear();
    coder.reconstruct_data(&mut shards).unwrap();
    assert_eq!(shards, original);
    shards[3].clear();
    coder.reconstruct_data(&mut shards).unwrap();
    assert!(shards[3].is_empty());
    coder.reconstruct(&mut shards).unwrap();
    assert_eq!(shards, original);
}

#[test]
fn data_only_layout_preserves_its_payload_and_refuses_a_missing_shard() {
    let coder = ShardCoder::new(2, 0).unwrap();
    let mut shards = coder.split(b"loft").unwrap();
    coder.encode(&mut shards).unwrap();
    assert_eq!(shards, [b"lo", b"ft"].map(|bytes| bytes.to_vec()));
    coder.reconstruct(&mut shards).unwrap();
    shards[1].clear();
    assert_eq!(coder.reconstruct(&mut shards), Err(ShardError::TooFewShards));
    assert_eq!(shards[0], b"lo");
}

#[test]
fn rejects_a_write_or_repair_when_the_shard_set_cannot_yield_a_codeword() {
    let coder = ShardCoder::new(2, 1).unwrap();
    assert_eq!(coder.split(b""), Err(ShardError::ShortData));
    let mut two_shards = vec![b"abc".to_vec(), b"def".to_vec()];
    assert_eq!(coder.encode(&mut two_shards), Err(ShardError::TooFewShards));
    assert_eq!(coder.reconstruct(&mut two_shards), Err(ShardError::TooFewShards));

    let mut shards = [b"abc".to_vec(), b"def".to_vec(), Vec::new()];
    assert_eq!(coder.encode(&mut shards), Err(ShardError::ShardNoData));
    shards[2] = b"gh".to_vec();
    assert_eq!(coder.reconstruct(&mut shards), Err(ShardError::ShardSize));

    shards[1].clear();
    shards[2].clear();
    assert_eq!(coder.reconstruct_data(&mut shards), Err(ShardError::TooFewShards));
    shards[0].clear();
    assert_eq!(coder.reconstruct(&mut shards), Err(ShardError::ShardNoData));
}

#[test]
fn translates_errors_from_the_underlying_reed_solomon_codec() {
    assert!(matches!(ShardCoder::new(0, 1), Err(ShardError::InvShardNum)));
    let codec = ReedSolomon::new(2, 1).unwrap();
    let too_few_slots = codec.encode(&mut [vec![0]]).unwrap_err();
    assert_eq!(ShardError::from(too_few_slots), ShardError::TooFewShards);
    let different_lengths = codec.encode(&mut [vec![0], vec![0, 1], vec![0]]).unwrap_err();
    assert_eq!(ShardError::from(different_lengths), ShardError::ShardSize);
    let empty = codec
        .encode(&mut [Vec::<u8>::new(), Vec::new(), Vec::new()])
        .unwrap_err();
    assert_eq!(ShardError::from(empty), ShardError::ShardNoData);
    let excess_slots = codec.encode(&mut [vec![0], vec![1], vec![2], vec![3]]).unwrap_err();
    assert_eq!(ShardError::from(excess_slots), ShardError::Codec(Error::TooManyShards));
}
