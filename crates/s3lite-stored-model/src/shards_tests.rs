use crate::ShardError;

#[test]
fn a_shard_error_says_what_was_refused() {
    let refused: Box<dyn std::error::Error> = Box::new(ShardError::Invalid("no data shards"));
    assert_eq!(refused.to_string(), "invalid shard request: no data shards");
}

#[test]
fn a_shard_error_counts_the_shards_that_were_missing() {
    let short = ShardError::TooFewShards { sound: 1, needed: 2 };
    assert_eq!(short.to_string(), "1 sound shards, 2 needed");
}
