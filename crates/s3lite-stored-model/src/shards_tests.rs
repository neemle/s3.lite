use crate::ShardError;

#[test]
fn a_shard_error_says_what_was_refused() {
    let refused: Box<dyn std::error::Error> = Box::new(ShardError::Invalid("block size"));
    assert_eq!(refused.to_string(), "invalid shard request: block size");
}

#[test]
fn a_refusal_of_the_coder_reads_as_the_one_of_the_original_server() {
    let cases = [
        ("no data shards", "cannot create Encoder with less than one data shard or less than zero parity shards"),
        ("more than 256 shards", "cannot create Encoder with more than 256 data+parity shards"),
        ("shards of different lengths", "shard sizes do not match"),
        ("no shard has any bytes", "no shard data"),
        ("not one shard for every position", "too few shards given"),
    ];
    for (what, text) in cases {
        assert_eq!(ShardError::Invalid(what).to_string(), text);
    }
}

#[test]
fn a_shard_error_counts_the_shards_that_were_missing() {
    let short = ShardError::TooFewShards { sound: 1, needed: 2 };
    assert_eq!(short.to_string(), "too few shards given");
}
