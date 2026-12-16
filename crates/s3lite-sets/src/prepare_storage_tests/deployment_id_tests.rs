//! The deployment id of a format record when the sets of a pool are built.

use crate::{ErasureSetsInit, ObjectLayerDeps, new_erasure_sets};
use s3lite_erasure::cmd::new_format_erasure_v3;
use s3lite_types::cmd::{Endpoints, PoolEndpoints, new_endpoint};

// The reference server does not start on a deployment id that is no UUID.
#[tokio::test]
#[should_panic(expected = "uuid.MustParse")]
async fn a_deployment_id_that_is_no_uuid_stops_the_start() {
    let paths = ["/drive-a", "/drive-b", "/drive-c", "/drive-d"];
    let endpoints = Endpoints(paths.iter().map(|path| new_endpoint(path).unwrap()).collect());
    let mut format = new_format_erasure_v3(1, 4);
    format.format_meta_v1.id = "not-a-uuid".to_string();
    let pool = PoolEndpoints { endpoints, set_count: 1, drives_per_set: 4, ..Default::default() };
    let init = ErasureSetsInit { endpoints: pool, storage_disks: vec![None; 4], format, default_parity_count: 2, pool_index: 0 };
    new_erasure_sets(&s3lite_ctx::Ctx::background(), init, ObjectLayerDeps::standalone()).await;
}
