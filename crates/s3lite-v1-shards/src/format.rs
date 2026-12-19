use crate::coder::Coder;
use crate::placement;
use crate::digest::Digest;
use s3lite_ports::ports::shards::{ShardCoder, ShardDigest, ShardFormat};
use s3lite_stored_model::{SetPlacement, ShardError, ShardGeometry, WholeFileDigest};

/// The shard format of the current on-disk form.
#[derive(Debug, Clone, Copy, Default)]
pub struct V1Shards;

impl ShardFormat for V1Shards {
    fn set_of(&self, name: &[u8], placement: &SetPlacement) -> Result<usize, ShardError> {
        placement::set_of(name, placement)
    }

    fn distribution(&self, bucket: &str, name: &[u8], drives: usize) -> Result<Vec<u8>, ShardError> {
        placement::distribution(bucket, name, drives)
    }

    fn coder(&self, geometry: ShardGeometry) -> Result<Box<dyn ShardCoder>, ShardError> {
        Coder::new(geometry).map(|coder| Box::new(coder) as Box<dyn ShardCoder>)
    }

    fn digest(&self, which: WholeFileDigest) -> Box<dyn ShardDigest> {
        Box::new(Digest::new(which))
    }
}
