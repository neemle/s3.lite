//! `ConfigApplier` (AppState step B, lane 2): a reload writes the state the applier was given and nothing else, so a
//! test can apply configuration to its own `AppState` without touching, or being touched by, the process state.
#![allow(non_snake_case)]
use s3lite_ctx::Ctx;
use s3lite_services::cmd::*;
use s3lite_services::internal::config;

fn parsed(lines: &[&str]) -> config::Config {
    initHelp(&app().rt);
    let defaults = config::DefaultKVS.read().clone();
    let mut c = config::New();
    for l in lines {
        c.SetKVS(l, &defaults).unwrap_or_else(|e| panic!("SetKVS({l}): {e}"));
    }
    c
}

fn apply<'a>(ctx: &'a Ctx, s: &'a config::Config) -> ApplyArgs<'a> {
    ApplyArgs { ctx, s, driveCounts: vec![4], legacy: false }
}

#[tokio::test]
async fn compression_lands_in_the_given_state_only() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let s = parsed(&["compression enable=on extensions=.zzz"]);
    ConfigApplier::new(&state).applyWith(&apply(&ctx, &s), config::CompressionSubSys).await.unwrap();
    let got = state.cfg.compress_config.read().clone();
    assert!(got.Enabled);
    assert_eq!(got.Extensions, vec![".zzz".to_string()]);
    assert!(!app().cfg.compress_config.read().Enabled, "the process state was not written");
}

#[tokio::test]
async fn the_server_config_records_the_applied_sub_system() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let s = parsed(&["compression enable=on extensions=.zzz"]);
    let applier = ConfigApplier::new(&state);
    applier.setServerConfig(config::New());
    applier.applyWith(&apply(&ctx, &s), config::CompressionSubSys).await.unwrap();
    let stored = state.cfg.server_config.read().clone().expect("server config installed");
    assert_eq!(stored.kv(config::CompressionSubSys, config::Default).Get("extensions"), ".zzz");
}

#[tokio::test]
async fn an_invalid_compression_config_aborts_before_the_server_config_is_touched() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let s = parsed(&["compression enable=notabool"]);
    let applier = ConfigApplier::new(&state);
    applier.setServerConfig(config::New());
    let before = state.cfg.server_config.read().clone().unwrap();
    let err = applier.applyWith(&apply(&ctx, &s), config::CompressionSubSys).await.unwrap_err();
    assert!(err.to_string().contains("Unable to setup Compression"), "{err}");
    let after = state.cfg.server_config.read().clone().unwrap();
    let key = |c: &config::Config| c.kv(config::CompressionSubSys, config::Default).Get("enable");
    assert_eq!(key(&before), key(&after));
    assert!(!state.cfg.compress_config.read().Enabled);
}

#[tokio::test]
async fn a_soft_error_is_returned_after_the_server_config_was_updated() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let s = parsed(&["batch replication_workers_wait=-1s"]);
    let applier = ConfigApplier::new(&state);
    applier.setServerConfig(config::New());
    let err = applier.applyWith(&apply(&ctx, &s), config::BatchSubSys).await.unwrap_err();
    assert!(err.to_string().contains("Unable to apply batch config"), "{err}");
    let stored = state.cfg.server_config.read().clone().unwrap();
    assert_eq!(stored.kv(config::BatchSubSys, config::Default).Get("replication_workers_wait"), "-1s");
}

#[tokio::test]
async fn a_sub_system_without_a_dynamic_handler_only_records_the_server_config() {
    let state = AppState::new();
    let ctx = Ctx::background();
    let s = parsed(&["site name=lane2"]);
    let applier = ConfigApplier::new(&state);
    applier.setServerConfig(config::New());
    applier.applyWith(&apply(&ctx, &s), config::SiteSubSys).await.unwrap();
    let stored = state.cfg.server_config.read().clone().unwrap();
    assert_eq!(stored.kv(config::SiteSubSys, config::Default).Get("name"), "lane2");
}

#[tokio::test]
async fn two_appliers_over_two_states_do_not_share_anything() {
    let (a, b) = (AppState::new(), AppState::new());
    let ctx = Ctx::background();
    let s = parsed(&["compression enable=on"]);
    ConfigApplier::new(&a).applyWith(&apply(&ctx, &s), config::CompressionSubSys).await.unwrap();
    assert!(a.cfg.compress_config.read().Enabled);
    assert!(!b.cfg.compress_config.read().Enabled);
}
