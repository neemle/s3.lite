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

fn placed(deps: &ObjectLayerDeps, bucket: &str) -> anyhow::Result<Vec<usize>> {
    let file_info = new_file_info("bucket/object", 2, 2);
    deps.place_shards(file_info, bucket, "object").map(|placed| placed.erasure.distribution)
}

#[test]
fn the_format_the_object_layer_was_given_places_the_shards() {
    let plain = ObjectLayerDeps::standalone();
    let mut by_default = placed(&plain, "bucket").unwrap();
    by_default.sort_unstable();
    assert_eq!(by_default, [1, 2, 3, 4], "the V1 format numbers every drive once");
    let shard_format = Arc::new(Reversed) as Arc<dyn ShardFormat>;
    let chosen = ObjectLayerDeps {
        shard_format,
        ..(*plain).clone()
    };
    assert_eq!(placed(&chosen, "bucket").unwrap(), [4, 3, 2, 1]);
}

#[test]
fn a_set_the_format_cannot_number_is_an_error_and_not_a_default() {
    let chosen = ObjectLayerDeps {
        shard_format: Arc::new(Reversed),
        ..(*ObjectLayerDeps::standalone()).clone()
    };
    let refused = placed(&chosen, "refused").unwrap_err();
    assert!(format!("{refused:#}").contains("refused"), "{refused:#}");
    let too_wide = ObjectLayerDeps::standalone().place_shards(new_file_info("bucket/object", 200, 100), "bucket", "object");
    assert!(too_wide.is_err(), "300 drives hold more shards than a shard number can name");
}
