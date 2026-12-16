use super::write_data_blocks;
use crate::cmd::ShardError;

#[tokio::test]
async fn a_span_beyond_the_data_shards_fails_before_writing() {
    let shards = [b"ab".to_vec(), b"cd".to_vec(), b"parity".to_vec()];
    for (offset, length) in [(0, 5), (3, 2)] {
        let mut destination = Vec::new();
        let error = write_data_blocks(&mut destination, &shards, 2, offset, length)
            .await
            .unwrap_err();
        assert_eq!(error.downcast_ref::<ShardError>(), Some(&ShardError::Invalid("not enough data to fill the requested span")));
        assert!(destination.is_empty());
    }
}
