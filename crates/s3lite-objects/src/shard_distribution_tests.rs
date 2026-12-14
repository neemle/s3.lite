//! The shard distribution of a new version comes from the format crate the object layer was given.

use crate::object_layer_deps::ObjectLayerDeps;
use s3lite_ports::ports::shards::{ShardCoder, ShardFormat};
use s3lite_stored_model::{SetPlacement, ShardError, ShardGeometry};
use s3lite_types::cmd::new_file_info;
use std::sync::Arc;

/// Answers with the drives in reverse, or refuses a bucket of its own.
struct Reversed;

impl ShardFormat for Reversed {
    fn set_of(&self, _name: &[u8], _placement: &SetPlacement) -> Result<usize, ShardError> {
        Ok(0)
    }

    fn distribution(&self, bucket: &str, _name: &[u8], drives: usize) -> Result<Vec<u8>, ShardError> {
        if bucket == "refused" {
            return Err(ShardError::Invalid("refused"));
        }
        Ok((1..=drives as u8).rev().collect())
    }

    fn coder(&self, _geometry: ShardGeometry) -> Result<Box<dyn ShardCoder>, ShardError> {
        Err(ShardError::Invalid("no coder"))
    }
}

fn placed(deps: &ObjectLayerDeps, bucket: &str) -> Vec<usize> {
    let mut file_info = new_file_info("bucket/object", 2, 2);
    deps.place_shards(&mut file_info, bucket, "object");
    file_info.erasure.distribution
}

#[test]
fn a_chosen_format_places_the_shards_and_without_one_the_file_info_stays() {
    let made = new_file_info("bucket/object", 2, 2).erasure.distribution;
    let plain = ObjectLayerDeps::standalone();
    assert_eq!(placed(&plain, "bucket"), made);
    let shard_format = Some(Arc::new(Reversed) as Arc<dyn ShardFormat>);
    let chosen = ObjectLayerDeps {
        shard_format,
        ..(*plain).clone()
    };
    assert_eq!(placed(&chosen, "bucket"), [4, 3, 2, 1]);
    assert_eq!(placed(&chosen, "refused"), made);
}
