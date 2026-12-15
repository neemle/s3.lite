//! The stored configuration an edit read stands for the one it saves over: a replacement in between is a conflict, not a lost update.
//! (Also the part of the configuration fixture that evaluates a condition of a write the way the object layer does.)
use s3lite_config_svc::cmd::{AppState, AuthCtx, ConfigApplier};
use crate::config_storage_fixture_tests::ConfigObjects;
use s3lite_config_svc::{SYS_CONFIG_FILE, SYS_CONFIG_PREFIX, read_server_config_for_edit, save_server_config_if_unchanged};
use anyhow::Result;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::{ObjectInfo, ObjectNotFound, PreConditionFailed};
use serde_json::{Value, json};
use std::time::UNIX_EPOCH;

#[path = "../../../../tests/vendor_fixture/mod.rs"]
pub(super) mod vendor_fixture;

/// A stand-in for the checksum of a document: equal documents have the same one.
pub(super) fn etag_of(data: &[u8]) -> String {
    format!("{}-{}", data.len(), data.iter().fold(7u64, |sum, byte| sum.wrapping_mul(31).wrapping_add(u64::from(*byte))))
}

impl ConfigObjects {
    /// A write that has the condition of `options` evaluated against the object that is stored, as the object layer does.
    pub(super) async fn put_checked(&self, name: &str, bytes: Vec<u8>, options: &ObjectOptions) -> Result<ObjectInfo> {
        if let Some(check) = &options.check_precond_fn {
            let stored = self.files.lock().unwrap().get(name).map(|(info, _)| info.clone());
            let Some(stored) = stored else {
                return Err(ObjectNotFound { bucket: self.sys.meta().into(), object: name.into(), ..Default::default() }.into());
            };
            if check(stored).await {
                return Err(PreConditionFailed {}.into());
            }
        }
        Ok(self.insert(name, bytes, UNIX_EPOCH))
    }
}

fn config_file() -> String {
    format!("{SYS_CONFIG_PREFIX}/{SYS_CONFIG_FILE}")
}

fn document(name: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({"site": {"_": [{"key": "name", "value": name}]}})).unwrap()
}

fn stored_name(store: &ConfigObjects) -> Value {
    let stored: Value = serde_json::from_slice(&store.bytes(&config_file()).unwrap()).unwrap();
    stored["site"]["_"][0]["value"].clone()
}

/// The two kinds of volume a save can go to: the product's own and the one of another server.
fn stores() -> Vec<ConfigObjects> {
    let mut other = ConfigObjects::default();
    other.sys = SysDirs::for_vendor(&vendor_fixture::compat_vendor());
    vec![ConfigObjects::default(), other]
}

#[tokio::test]
async fn an_edit_saves_over_the_configuration_it_read() {
    for store in stores() {
        let (state, ctx) = (AppState::new(), Ctx::background());
        store.insert(&config_file(), document("first"), UNIX_EPOCH);
        let (config, stored) = read_server_config_for_edit(&ConfigApplier::new(&state), &ctx, &store, &[]).await.unwrap();
        save_server_config_if_unchanged(&AuthCtx::of(&state), &ctx, &store, &config, stored.as_ref()).await.unwrap();
        assert_eq!(stored_name(&store), "first");
    }
}

#[tokio::test]
async fn a_replacement_between_the_read_and_the_save_is_a_conflict_and_survives() {
    for store in stores() {
        let (state, ctx) = (AppState::new(), Ctx::background());
        store.insert(&config_file(), document("first"), UNIX_EPOCH);
        let (config, stored) = read_server_config_for_edit(&ConfigApplier::new(&state), &ctx, &store, &[]).await.unwrap();
        // another call saved a configuration while this one was validating its change
        store.insert(&config_file(), document("newer"), UNIX_EPOCH);

        let error = save_server_config_if_unchanged(&AuthCtx::of(&state), &ctx, &store, &config, stored.as_ref()).await.unwrap_err();
        assert!(error.downcast_ref::<PreConditionFailed>().is_some(), "{error:#}");
        assert_eq!(stored_name(&store), "newer", "the newer configuration is not overwritten");
    }
}

#[tokio::test]
async fn a_configuration_removed_between_the_read_and_the_save_is_not_written_back() {
    for store in stores() {
        let (state, ctx) = (AppState::new(), Ctx::background());
        store.insert(&config_file(), document("first"), UNIX_EPOCH);
        let (config, stored) = read_server_config_for_edit(&ConfigApplier::new(&state), &ctx, &store, &[]).await.unwrap();
        store.files.lock().unwrap().clear();

        let error = save_server_config_if_unchanged(&AuthCtx::of(&state), &ctx, &store, &config, stored.as_ref()).await.unwrap_err();
        assert!(error.downcast_ref::<ObjectNotFound>().is_some(), "{error:#}");
        assert_eq!(store.bytes(&config_file()), None);
    }
}

#[tokio::test]
async fn a_save_after_a_read_that_found_nothing_is_not_conditional() {
    for store in stores() {
        let (state, ctx) = (AppState::new(), Ctx::background());
        let (config, stored) = read_server_config_for_edit(&ConfigApplier::new(&state), &ctx, &store, &[]).await.unwrap();
        assert!(stored.is_none());
        save_server_config_if_unchanged(&AuthCtx::of(&state), &ctx, &store, &config, stored.as_ref()).await.unwrap();
        assert!(store.bytes(&config_file()).is_some());
    }
}
