//! The shard distribution of a new version comes from the format crate the object layer was given.

use crate::object_layer_deps::ObjectLayerDeps;
use crate::restore_generation_tests::object_upload::hello_body;
use crate::restore_generation_tests::{erasure_set, missing_version};
use crate::ErasureObjects;
use s3lite_ports::ports::shards::{ShardCoder, ShardDigest, ShardFormat};
use s3lite_stored_model::{SetPlacement, ShardError, ShardGeometry, WholeFileDigest};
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

    fn digest(&self, which: WholeFileDigest) -> Box<dyn ShardDigest> {
        s3lite_v1_shards::V1Shards.digest(which)
    }
}

fn placed(deps: &ObjectLayerDeps, bucket: &str) -> anyhow::Result<Vec<usize>> {
    let file_info = new_file_info("bucket/object", 2, 2);
    deps.place_shards(file_info, bucket, "object").map(|placed| placed.erasure.distribution)
}

#[test]
fn the_format_the_object_layer_was_given_places_the_shards() {
    let plain = ObjectLayerDeps::standalone();
    // the first drive is the CRC-32 of "bucket/object" over four drives (2), computed independently
    assert_eq!(placed(&plain, "bucket").unwrap(), [4, 1, 2, 3]);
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

/// A format that can number no set.
struct Unnumbered;

impl ShardFormat for Unnumbered {
    fn set_of(&self, _name: &[u8], _placement: &SetPlacement) -> Result<usize, ShardError> {
        Ok(0)
    }

    fn distribution(&self, _bucket: &str, _name: &[u8], _drives: usize) -> Result<Vec<u8>, ShardError> {
        Err(ShardError::Invalid("unnumbered"))
    }

    fn coder(&self, _geometry: ShardGeometry) -> Result<Box<dyn ShardCoder>, ShardError> {
        Err(ShardError::Invalid("no coder"))
    }

    fn digest(&self, which: WholeFileDigest) -> Box<dyn ShardDigest> {
        s3lite_v1_shards::V1Shards.digest(which)
    }
}

#[tokio::test]
async fn no_write_of_a_new_version_starts_on_a_set_the_format_cannot_number() {
    let set = erasure_set((0..4).map(|_| missing_version()).collect());
    let mut deps = (*set.deps).clone();
    deps.shard_format = Arc::new(Unnumbered);
    let set = ErasureObjects { deps: Arc::new(deps), ..set };

    let put = set.put_object("reports", "report.csv", &mut hello_body(), Default::default()).await.map(drop);
    let cached = set.put_metacache_object("blocks/0", &mut hello_body(), Default::default()).await.map(drop);
    let tiered = set.decom_tiered_object("reports", "report.csv", Default::default(), Default::default()).await;

    for refused in [put, cached, tiered] {
        let error = refused.unwrap_err();
        assert!(format!("{error:#}").contains("unnumbered"), "{error:#}");
    }
}
