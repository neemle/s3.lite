//! Small arms of the pool layer: the file of the rebalance state that is empty, cut or of another version, and the state of the
//! pools that is made again from one that remembers a pool.
use super::fixture::TestServer;
use crate::env::*;
use s3lite_ctx::Ctx;

#[tokio::test(flavor = "multi_thread")]
async fn a_rebalance_file_that_is_empty_cut_or_of_another_version_is_not_loaded() {
    let server = TestServer::start_pools("small-rebal-file", 2).await;
    let ctx = Ctx::background();
    let pool = server.pools().server_pools[0].clone();
    let header = |format: u16, version: u16| [format.to_le_bytes(), version.to_le_bytes()].concat();
    let cases: Vec<(Vec<u8>, bool)> = vec![
        (Vec::new(), false),
        (vec![1, 0, 1], true),
        (header(REBAL_META_FMT + 7, REBAL_META_VER), true),
        ([header(REBAL_META_FMT, REBAL_META_VER + 7), vec![0]].concat(), true),
        ([header(REBAL_META_FMT, REBAL_META_VER), vec![0xc1]].concat(), true),
    ];
    for (bytes, fails) in cases {
        save_config(&ctx, pool.as_ref(), REBAL_META_NAME, &bytes).await.unwrap();
        let loaded = RebalanceMeta::default().load(&ctx, pool.as_ref()).await;
        assert_eq!(loaded.is_err(), fails, "{bytes:?}: {loaded:?}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_state_of_the_pools_that_is_made_again_keeps_what_it_remembers_of_a_pool() {
    let server = TestServer::start_pools("small-pool-meta", 2).await;
    let pools = server.pools();
    let remembered = PoolStatus { cmd_line: pools.server_pools[0].endpoints.cmd_line.clone(), id: 5, ..Default::default() };
    let previous = PoolMeta { pools: vec![remembered], ..Default::default() };
    let made = new_pool_meta(&pools, &previous);
    assert_eq!(made.pools.len(), 2);
    assert_eq!(made.pools[0].id, 0, "the pool keeps its status and takes its position");
    assert_eq!(made.pools[1].id, 1);
}
