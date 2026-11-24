use s3lite_admin_types as admin_types;
use std::sync::Arc;
use crate::cmd::{
    ERR_TIER_ALREADY_EXISTS, ERR_TIER_NAME_NOT_UPPERCASE, ERR_TIER_NOT_FOUND,
    RefreshSchedule, SealRequest, TIER_CONFIG_FORMAT, TIER_CONFIG_PATH,
    TIER_CONFIG_VERSION, TierConfigEditing, TierConfigMgr, TierConfigReloading, TierLookup, new_encrypt_reader, new_warm_backend, tier_log_if,
};
use s3lite_service_core::cmd::ObjectInfoEncRange;
use anyhow::{Error, Result};
use futures::TryFutureExt;
use s3lite_kernel::domain::kernel::global_context::GLOBAL_CONTEXT;
use s3lite_ports::ports::object::{ObjectLayer, ObjectRef};
use s3lite_ports::ports::tier::WarmBackend;
use s3lite_types::reloc::usage::{
    AdminError, ERR_TIER_BACKEND_IN_USE, ERR_TIER_BACKEND_NOT_EMPTY,
};
use std::collections::HashMap;
use s3lite_types::cmd::ObjectInfo;
use s3lite_ports::cmd::{ObjectOptions, check_warm_backend};
use s3lite_types::reloc::readers::{PutObjReader, new_put_obj_reader};
use s3lite_kernel::domain::kernel::sysdirs::SysDirs;
use s3lite_kernel::domain::kernel::miscutil::utc_now;
use s3lite_rt::supervisor::spawn_supervised;
use s3lite_crypto::internal::{crypto, kms};
use s3lite_hash::internal::hash;
use s3lite_ctx::Ctx;
use crate::lowered::cmd_tier_impl_tier_config_mgr::apply_credentials::apply_new_credentials;

impl TierConfigMgr {
// isTierNameInUse returns tier type and true if there exists a remote tier by
    // name tierName, otherwise returns admin_types.Unsupported and false. N B this
    // function is meant for internal use, where the caller is expected to take
    // appropriate locks.
    pub fn is_tier_name_in_use(&self, tier_name: &str) -> (admin_types::TierType, bool) {
        if let Some(tier) = self.tiers.read().get(tier_name) {
            return (tier.type_, true);
        }
        (admin_types::UNSUPPORTED, false)
    }

// Bytes returns msgpack encoded config with format and version headers.
    pub fn bytes(&self) -> Result<Vec<u8>> {
        let _g = self.rw_mutex.read();
        let mut data: Vec<u8> = Vec::with_capacity(self.msgsize() + 4);
        data.extend_from_slice(&[0u8; 4]);

        // Initialize the header.
        data[0..2].copy_from_slice(&TIER_CONFIG_FORMAT.to_le_bytes());
        data[2..4].copy_from_slice(&TIER_CONFIG_VERSION.to_le_bytes());

        // Marshal the tier config
        self.marshal_msg(data)
    }

// MarshalMsg / UnmarshalMsg: see tier_gen.rs (hand port of tier_gen.go)

    pub fn msgsize(&self) -> usize {
        // TODO(port): msgp computes an upper bound; this is a rough estimate
        64 + self.tiers.read().len() * 512
    }

// configReader returns a PutObjReader and ObjectOptions needed to save config
    // using a PutObject API. PutObjReader encrypts json encoded tier configurations
    // if KMS is enabled, otherwise simply yields the json encoded bytes as is.
    // Similarly, ObjectOptions value depends on KMS' status.
    pub async fn config_reader(&self, ctx: &Ctx, sys_dirs: &SysDirs) -> Result<(PutObjReader, ObjectOptions)> {
        // The steps that cannot fail on their own are chained: the one failure of this function is the KMS that cannot seal the key.
        let plain = self.bytes().and_then(|data| {
            let payload_size = data.len() as i64;
            let source = Box::new(hash::PlainReader(Box::new(std::io::Cursor::new(data))));
            hash::new_reader(&ctx.clone(), source, hash::Options { size: payload_size, actual_size: payload_size, ..Default::default() }).map(|reader| (Arc::new(reader), payload_size))
        });
        if self.host.kms.kms().is_none() {
            return plain.map(|(hr, _)| (new_put_obj_reader(hr), ObjectOptions { max_parity: true, ..Default::default() }));
        }
        futures::future::ready(plain).and_then(|(hr, payload_size)| self.sealed_config_reader(ctx, sys_dirs, hr, payload_size)).await
    }

    // The reader of the configuration that the KMS seals: json encoded tier configurations are encrypted with a data key.
    async fn sealed_config_reader(&self, ctx: &Ctx, sys_dirs: &SysDirs, hr: Arc<hash::Reader>, payload_size: i64) -> Result<(PutObjReader, ObjectOptions)> {
        // Note: Local variables with names ek, oek, etc are named inline with
        // acronyms defined here -
        // https://blob/master/docs/security/README.md#acronyms
        let mut metadata: HashMap<String, String> = HashMap::new();
        let (enc_br, oek) = new_encrypt_reader(self.host, &GLOBAL_CONTEXT.to_token(), Box::new(hash::ArcReaderIo(hr.clone())), SealRequest { kind: Some(&crypto::S3 as &'static dyn crypto::Type), key_id: "", key: &[], bucket: sys_dirs.meta(), object: &TIER_CONFIG_PATH, crypto_ctx: kms::Context::default() }, &mut metadata).await?;

        let enc_size = ObjectInfo { size: payload_size, ..Default::default() }.encrypted_size();
        hash::new_reader(&ctx.clone(), Box::new(hash::PlainReader(enc_br)), hash::Options { size: enc_size, actual_size: enc_size, ..Default::default() })
            .map(Arc::new)
            .and_then(|enc_hr| {
                let mut p_reader = new_put_obj_reader(hr);
                let attached = p_reader.with_encryption(enc_hr, &oek).map(|_| ());
                attached.map(|()| p_reader)
            })
            .map(|p_reader| (p_reader, ObjectOptions { user_defined: metadata, m_time: utc_now(), max_parity: true, ..Default::default() }))
    }

pub async fn refresh_tier_config(&self, ctx: &Ctx, obj_api: &dyn ObjectLayer, schedule: RefreshSchedule) {
        // To avoid all s3.lite nodes reading the tier config object at the same
        // time.
        loop {
            tokio::select! {
                _ = ctx.cancelled() => {
                    return;
                }
                () = tokio::time::sleep(schedule.next_wait()) => {
                    let error = self.reload(ctx, obj_api).await;
                    if let Err(error) = error {
                        tier_log_if(ctx, Some(&error), &[]);
                    }
                }
            }
        }
    }

/// The periodic refresh of the tier config of a distributed setup, supervised: a panic restarts it.
    pub fn spawn_refresh(self: &Arc<Self>, ctx: &Ctx, obj_api: Arc<dyn ObjectLayer>) {
        let (config, refresh_ctx) = (self.clone(), ctx.clone());
        spawn_supervised("tier config refresh", ctx.to_token(), move || {
            let (config, refresh_ctx, obj_api) = (config.clone(), refresh_ctx.clone(), obj_api.clone());
            async move { config.refresh_tier_config(&refresh_ctx, &*obj_api, RefreshSchedule::PRODUCTION).await }
        });
    }
}

#[async_trait::async_trait]
impl TierLookup for TierConfigMgr {
    // Empty returns if tier targets are empty
    fn empty(&self) -> bool {
        // if config == nil { return true } -- receiver is never nil in Rust
        self.list_tiers().is_empty()
    }

    // TierType returns the type of tier
    fn tier_type(&self, name: &str) -> String {
        let _g = self.rw_mutex.read();

        let tiers = self.tiers.read();
        let Some(config) = tiers.get(name) else { return "internal".to_string() };
        config.type_.string()
    }

    // ListTiers lists remote tiers configured in this deployment.
    fn list_tiers(&self) -> Vec<admin_types::TierConfig> {
        // if config == nil { return nil } -- receiver is never nil in Rust

        let _g = self.rw_mutex.read();

        let mut tier_cfgs: Vec<admin_types::TierConfig> = Vec::new();
        for tier in self.tiers.read().values() {
            // This makes a local copy of tier config before
            // passing a reference to it.
            let tier = tier.duplicate();
            tier_cfgs.push(tier);
        }
        tier_cfgs
    }

    // IsTierValid returns true if there exists a remote tier by name tierName,
    // otherwise returns false.
    fn is_tier_valid(&self, tier_name: &str) -> bool {
        let _g = self.rw_mutex.read();
        let (_, valid) = self.is_tier_name_in_use(tier_name);
        valid
    }

    // getDriver returns a warmBackend interface object initialized with remote tier config matching tierName
    async fn get_driver(&self, _ctx: &Ctx, tier_name: &str) -> Result<Arc<dyn WarmBackend>> {
        // TODO(port): config.Lock() held for the whole call in Go; parking_lot guard can't cross await

        // Lookup in-memory drivercache
        let cached = self.drivercache.read().get(tier_name).cloned();
        if let Some(driver) = cached {
            return Ok(driver);
        }

        // Initialize driver from tier config matching tierName
        let tier_config = self.tiers.read().get(tier_name).cloned();
        let Some(tier_config) = tier_config else { return Err(Error::new(ERR_TIER_NOT_FOUND.clone())) };
        let driver: Arc<dyn WarmBackend> = Arc::from(new_warm_backend(self.repl, tier_config, false).await?);
        self.drivercache.write().insert(tier_name.to_string(), driver.clone());
        Ok(driver)
    }

}

#[async_trait::async_trait]
impl TierConfigEditing for TierConfigMgr {
    // Add adds tier to config if it passes all validations.
    async fn add_entry(&self, _ctx: &Ctx, tier: admin_types::TierConfig, ignore_in_use: bool) -> Result<()> {
        // TODO(port): config.Lock() held for the whole call in Go; parking_lot guard can't cross await

        // The version, the name and the backend section of the type (Go validates them when it decodes the request).
        tier.ensure_valid()?;

        // check if tier name is in all caps
        let tier_name = tier.name.clone();
        if tier_name != tier_name.to_uppercase() {
            return Err(Error::new(ERR_TIER_NAME_NOT_UPPERCASE.clone()));
        }

        // check if tier name already in use
        let (_, exists) = self.is_tier_name_in_use(&tier_name);
        if exists {
            return Err(Error::new(ERR_TIER_ALREADY_EXISTS.clone()));
        }

        let driver: Arc<dyn WarmBackend> = Arc::from(new_warm_backend(self.repl, tier.clone(), true).await?);

        if !ignore_in_use {
            // Check if warmbackend is in use by other s3.lite tenants
            let in_use = driver.in_use().await?;
            if in_use {
                return Err(Error::new(ERR_TIER_BACKEND_IN_USE.clone()));
            }
        }

        self.tiers.write().insert(tier_name.clone(), tier);
        self.drivercache.write().insert(tier_name, driver);

        Ok(())
    }

    // Edit replaces the credentials of the remote tier specified by tierName with creds.
    async fn edit(&self, _ctx: &Ctx, tier_name: &str, creds: admin_types::TierCreds) -> Result<()> {
        // TODO(port): config.Lock() held for the whole call in Go; parking_lot guard can't cross await

        // check if tier by this name exists
        let (tier_type, exists) = self.is_tier_name_in_use(tier_name);
        if !exists {
            return Err(Error::new(ERR_TIER_NOT_FOUND.clone()));
        }

        let mut config = self.tiers.read().get(tier_name).cloned().unwrap_or_default();
        apply_new_credentials(&mut config, tier_type, &creds)?;

        let driver: Arc<dyn WarmBackend> = Arc::from(new_warm_backend(self.repl, config.clone(), true).await?);
        self.tiers.write().insert(tier_name.to_string(), config);
        self.drivercache.write().insert(tier_name.to_string(), driver);
        Ok(())
    }

    // Remove removes tier if it is empty.
    async fn remove_entries(&self, ctx: &Ctx, tier: &str, force: bool) -> Result<()> {
        let driver = match self.get_driver(ctx, tier).await {
            Ok(driver) => driver,
            Err(err) if s3lite_errkit::find::<_, AdminError>(&err).is_some_and(|admin| admin.code == ERR_TIER_NOT_FOUND.code) => return Ok(()),
            Err(err) => return Err(err),
        };
        if !force && driver.in_use().await? {
            return Err(Error::new(ERR_TIER_BACKEND_NOT_EMPTY.clone()));
        }
        let _write_guard = self.rw_mutex.write();
        self.tiers.write().remove(tier);
        self.drivercache.write().remove(tier);
        Ok(())
    }

    // Verify verifies if tier's config is valid by performing all supported
    // operations on the corresponding warmbackend.
    async fn verify(&self, ctx: &Ctx, tier: &str) -> Result<()> {
        let driver = self.get_driver(ctx, tier).await?;
        check_warm_backend(&*driver).await
    }

    // Save saves tier configuration onto objAPI
    async fn save(&self, ctx: &Ctx, obj_api: &dyn ObjectLayer) -> Result<()> {
        // if objAPI == nil { return PeerError::ServerNotInitialized } -- &dyn is never nil in Rust

        let (pr, options) = self.config_reader(ctx, obj_api.sys_dirs()).await?;

        obj_api.put_object(ctx, ObjectRef::new(obj_api.sys_dirs().meta(), &TIER_CONFIG_PATH), pr, options).await?;
        Ok(())
    }

}
