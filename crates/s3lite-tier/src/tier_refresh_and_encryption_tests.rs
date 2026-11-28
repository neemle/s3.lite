use super::{TierConfigStore, config_manager, s3_tier, tier_config_layer_fixture::ConfigLayer};
use crate::{AppState, RefreshSchedule, TIER_CONFIG_PATH, TierConfigReloading, TierLookup, new_tier_config_mgr};
use s3lite_crypto::internal::{crypto, kms};
use s3lite_ctx::Ctx;
use s3lite_hash::internal::hash::ArcReaderIo;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use std::io::{Cursor, Read};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::AsyncReadExt;

fn manager_with_kms(mut kms: kms::KMS, default_key: &str) -> crate::TierConfigMgr {
    let app: &'static AppState = Box::leak(Box::new(AppState::new()));
    kms.default_key = default_key.to_owned();
    app.cells.cfg.kms.svc_set(Some(Arc::new(kms)));
    new_tier_config_mgr(&app.repl, app.host_ports())
}

#[tokio::test]
async fn saving_tier_config_with_kms_seals_bytes_and_stores_the_key_reference() {
    let kms = kms::new_builtin("tier-key", &[7; 32]).unwrap();
    let manager = manager_with_kms(*kms, "tier-key");
    let dirs = SysDirs::standard();
    let ctx = Ctx::background();
    manager.tiers.write().insert("COLD".into(), s3_tier("COLD"));
    let plain = manager.bytes().unwrap();

    let (data, options) = manager.config_reader(&ctx, &dirs).await.unwrap();
    assert!(options.max_parity);
    assert_eq!(options.user_defined[crypto::META_KEY_ID], "tier-key");
    let key = crate::decrypt_object_meta_with(manager.host, &[], dirs.meta(), &TIER_CONFIG_PATH, &options.user_defined)
        .await
        .unwrap();
    let mut ciphertext = Vec::new();
    let size = data.size();
    AsyncReadExt::read_to_end(&mut ArcReaderIo(data.reader.unwrap()), &mut ciphertext)
        .await
        .unwrap();
    assert_eq!(ciphertext.len() as i64, size);
    assert_ne!(ciphertext, plain);
    let config = crate::sio::Config {
        key,
        ..Default::default()
    };
    let mut decrypted: Box<dyn Read + Send> = crate::sio::decrypt_reader(Cursor::new(ciphertext), config).unwrap();
    let mut unsealed = Vec::new();
    decrypted.read_to_end(&mut unsealed).unwrap();
    assert_eq!(unsealed, plain);
}

#[tokio::test]
async fn a_missing_default_kms_key_prevents_preparing_a_tier_config_write() {
    let kms = kms::new_builtin("previous-key", &[7; 32]).unwrap();
    let manager = manager_with_kms(*kms, "missing-default");

    let result = manager.config_reader(&Ctx::background(), &SysDirs::standard()).await;

    let error = result.err().expect("the missing key prevents encryption");
    assert!(s3lite_errkit::has(&error, &kms::ERR_KEY_NOT_FOUND), "{error:#}");
}

#[tokio::test]
async fn a_refresh_retries_after_malformed_storage_and_adopts_the_next_valid_config() {
    let manager = config_manager();
    manager.tiers.write().insert("OLD".into(), s3_tier("OLD"));
    let replacement = config_manager();
    replacement.tiers.write().insert("COLD".into(), s3_tier("COLD"));
    let store = ConfigLayer(TierConfigStore::read_only(SysDirs::standard(), Some(vec![1, 0, 2, 0])));
    let ctx = Ctx::background();
    let schedule = RefreshSchedule {
        period: Duration::from_millis(1),
        jitter: Duration::ZERO,
    };
    let refresh = manager.refresh_tier_config(&ctx, &store, schedule);
    tokio::pin!(refresh);
    let initial = manager.refreshed_at();

    assert!(futures::poll!(refresh.as_mut()).is_pending());
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(futures::poll!(refresh.as_mut()).is_pending());
    assert_eq!(manager.refreshed_at(), initial);
    assert!(manager.is_tier_valid("OLD"));

    *store.0.body.lock().unwrap() = Some(replacement.bytes().unwrap());
    tokio::time::sleep(Duration::from_millis(10)).await;
    assert!(futures::poll!(refresh.as_mut()).is_pending());
    assert_ne!(manager.refreshed_at(), initial);
    assert!(manager.is_tier_valid("COLD"));
    assert!(!manager.is_tier_valid("OLD"));
    ctx.cancel();
    refresh.await;
}

#[tokio::test]
async fn cancelling_the_supervised_refresh_releases_its_config_and_storage() {
    let manager = Arc::new(config_manager());
    let store = Arc::new(ConfigLayer(TierConfigStore::read_only(SysDirs::standard(), None)));
    let ctx = Ctx::background();
    manager.spawn_refresh(&ctx, store.clone());
    ctx.cancel();

    tokio::time::timeout(Duration::from_secs(1), async {
        while Arc::strong_count(&manager) > 1 || Arc::strong_count(&store) > 1 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the refresh releases its state on shutdown");
}
