use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::{SetPlacement, ShardError, ShardGeometry};

const PENDING: ShardError = ShardError::Invalid("not implemented");

#[derive(Debug, Clone, Copy, Default)]
pub struct V1Shards;

impl ShardFormat for V1Shards {
    fn set_of(&self, _name: &[u8], _placement: &SetPlacement) -> Result<usize, ShardError> {
        Err(PENDING)
    }

    fn distribution(&self, _bucket: &str, _name: &[u8], _drives: usize) -> Result<Vec<u8>, ShardError> {
        Err(PENDING)
    }

    fn coder(&self, _geometry: ShardGeometry) -> Result<Box<dyn ShardCoder>, ShardError> {
        Err(PENDING)
    }
}
