//! ConfigApplier: the single writer of the reloadable configuration groups (AppState design: `applyDynamicConfig`).
//!
//! Every function that used to write the global config statics (and the worker/scanner/ILM knobs a reload also turns) now lives on
//! [`ConfigApplier`], which holds the state it writes. The process uses [`ConfigApplier::global`]; a test builds its own
//! `AppState`, applies a configuration and asserts that only that state changed.
#![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use crate::internal::config;
use crate::internal::config::api;
use crate::internal::config::batch;
use crate::internal::config::compress;
use crate::internal::config::dns;
use crate::internal::config::drive;
use crate::internal::config::etcd;
use crate::internal::config::heal;
use crate::internal::config::ilm;
use crate::internal::config::notify;
use crate::internal::config::scanner;
use crate::internal::config::storageclass;
use crate::internal::crypto;
use crate::internal::logger;
use crate::pkg::env;
use super::*;

/// The inputs of one dynamic-config application (keeps the per-group methods within the parameter limit).
pub struct ApplyArgs<'x> {
    pub ctx: &'x Ctx,
    pub s: &'x config::Config,
    /// Erasure stripe size of each pool (`ObjectLayer::SetDriveCounts`).
    pub drive_counts: Vec<i32>,
    /// `ObjectLayer::Legacy`.
    pub legacy: bool,
}

/// Outcome of one group: `Err` aborts the reload, `Ok(Some(e))` is reported after the server config was updated.
type Applied = Result<Option<Error>>;

pub struct ConfigApplier<'a> {
    app: &'a AppState,
}

impl<'a> ConfigApplier<'a> {
    pub fn new(app: &'a AppState) -> Self {
        ConfigApplier { app }
    }

    /// applyDynamicConfig will apply dynamic config values.
    /// Dynamic systems should be in config.SubSystemsDynamic as well.
    pub async fn apply_dynamic_config(&self, ctx: &Ctx, obj_api: Option<&dyn ObjectLayer>, s: &config::Config) -> Result<()> {
        for sub_sys in config::SUB_SYSTEMS_DYNAMIC.to_slice() {
            self.apply_dynamic_config_for_sub_sys(ctx, obj_api, s, &sub_sys).await?;
        }
        Ok(())
    }

    pub async fn apply_dynamic_config_for_sub_sys(&self, ctx: &Ctx, obj_api: Option<&dyn ObjectLayer>, s: &config::Config, sub_sys: &str) -> Result<()> {
        let Some(obj_api) = obj_api else {
            return Err(PeerError::ServerNotInitialized.into());
        };
        let args = ApplyArgs { ctx, s, drive_counts: obj_api.set_drive_counts(), legacy: obj_api.legacy() };
        self.apply_with(&args, sub_sys).await
    }

    /// The object-layer independent core of [`Self::applyDynamicConfigForSubSys`].
    pub async fn apply_with(&self, args: &ApplyArgs<'_>, sub_sys: &str) -> Result<()> {
        let soft = self.apply_group(args, sub_sys).await?;
        self.store_server_config(args.s, sub_sys);
        soft.and_then(|e| s3lite_errkit::ErrorSet::join([Some(e)]))
            .map_or(Ok(()), Err)
    }

    async fn apply_group(&self, apply_args: &ApplyArgs<'_>, sub_sys: &str) -> Applied {
        match sub_sys {
            config::API_SUB_SYS | config::COMPRESSION_SUB_SYS | config::STORAGE_CLASS_SUB_SYS
            | config::DRIVE_SUB_SYS => self.apply_basic(apply_args, sub_sys),
            config::HEAL_SUB_SYS | config::BATCH_SUB_SYS | config::SCANNER_SUB_SYS
            | config::ILM_SUB_SYS => Ok(self.apply_workers(apply_args, sub_sys)),
            config::LOGGER_WEBHOOK_SUB_SYS | config::AUDIT_WEBHOOK_SUB_SYS | config::AUDIT_KAFKA_SUB_SYS => {
                self.apply_logging(apply_args, sub_sys).await;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn apply_basic(&self, apply_args: &ApplyArgs<'_>, sub_sys: &str) -> Applied {
        match sub_sys {
            config::API_SUB_SYS => self.apply_api(apply_args),
            config::COMPRESSION_SUB_SYS => return self.apply_compress(apply_args).map(|_| None),
            config::STORAGE_CLASS_SUB_SYS => self.apply_storage_class(apply_args),
            _ => self.apply_drive(apply_args),
        }
        Ok(None)
    }

    fn apply_workers(&self, apply_args: &ApplyArgs<'_>, sub_sys: &str) -> Option<Error> {
        match sub_sys {
            config::HEAL_SUB_SYS => self.apply_heal(apply_args),
            config::BATCH_SUB_SYS => self.apply_batch(apply_args),
            config::SCANNER_SUB_SYS => self.apply_scanner(apply_args),
            _ => self.apply_ilm(apply_args),
        }
    }

    async fn apply_logging(&self, apply_args: &ApplyArgs<'_>, sub_sys: &str) {
        match sub_sys {
            config::LOGGER_WEBHOOK_SUB_SYS => apply_logger_webhook(self.app, apply_args).await,
            config::AUDIT_WEBHOOK_SUB_SYS => apply_audit_webhook(self.app, apply_args).await,
            _ => apply_audit_kafka(self.app, apply_args).await,
        }
    }

    fn store_server_config(&self, s: &config::Config, sub_sys: &str) {
        let _g = self.app.cfg.server_config_mu.write();
        if let Some(cfg) = self.app.cfg.server_config.write().as_mut() {
            cfg.insert(sub_sys.to_string(), s.sub(sub_sys).clone());
        }
    }

    /// Initial load: DNS store, etcd, site, auto-encryption, target lists, then the dynamic groups.
    pub(crate) async fn lookup_configs(&self, s: &mut config::Config, obj_api: Option<&dyn ObjectLayer>) {
        let ctx = &GLOBAL_CONTEXT;
        self.lookup_dns_webhook(ctx).await;
        let etcd_cfg = self.lookup_etcd(ctx, s).await;
        // Bucket federation is 'true' only when IAM assets are not namespaced
        // per tenant and all tenants interested in globally available users
        // if namespace was requested such as specifying etcdPathPrefix then
        // we assume that users are interested in global bucket support
        // but not federation.
        self.app.cfg.bucket_federation.store(etcd_cfg.path_prefix.is_empty() && etcd_cfg.enabled, Ordering::SeqCst);
        self.lookup_site_and_crypto(ctx, s);
        self.lookup_targets(ctx, s).await;
        bootstrap_trace_msg(self.app, "applying the dynamic configuration");
        // Apply dynamic config values
        if let Err(error) = self.apply_dynamic_config(ctx, obj_api, s).await {
            config_log_if(ctx, Some(&error), &[]);
        }
    }

    async fn lookup_dns_webhook(&self, ctx: &Ctx) {
        let (dns_url, dns_user, dns_pass, error) = match env::lookup_env(config::ENV_DNS_WEBHOOK) {
            Ok((a, b, c)) => (a, b, c, None),
            Err(e) => (String::new(), String::new(), String::new(), Some(e)),
        };
        if let Some(e) = &error {
            config_log_if(ctx, Some(&anyhow!("Unable to initialize remote webhook DNS config {e}")), &[]);
        }
        if error.is_none() && !dns_url.is_empty() {
            bootstrap_trace_msg(self.app, "initialize remote bucket DNS store");
            let mut options = vec![dns::authentication(dns_user, dns_pass)];
            if let Some(rc) = global_root_cert_store(&self.app.rt) {
                options.push(dns::root_c_as(rc));
            }
            match dns::new_operator_dns(&dns_url, options) {
                Ok(store) => {
                    *self.app.cfg.dns_config.write() = Some(store);
                }
                Err(e) => {
                    *self.app.cfg.dns_config.write() = None;
                    config_log_if(ctx, Some(&anyhow!("Unable to initialize remote webhook DNS config {e}")), &[]);
                }
            }
        }
    }

    async fn lookup_etcd(&self, ctx: &Ctx, s: &config::Config) -> etcd::Config {
        let etcd_cfg = match etcd::lookup_config(s.kv(config::ETCD_SUB_SYS, config::DEFAULT), global_root_ca_ders(&self.app.rt)) {
            Ok(c) => c,
            Err(e) => {
                config_log_if(ctx, Some(&anyhow!("Unable to initialize etcd config: {e}")), &[]);
                etcd::Config::default()
            }
        };
        if etcd_cfg.enabled {
            bootstrap_trace_msg(self.app, "initialize etcd store");
            match etcd::new(etcd_cfg.clone()).await {
                Ok(c) => {
                    *self.app.cfg.etcd_client.write() = c.map(Arc::new);
                }
                Err(e) => {
                    *self.app.cfg.etcd_client.write() = None;
                    config_log_if(ctx, Some(&anyhow!("Unable to initialize etcd config: {e}")), &[]);
                }
            }
            self.lookup_core_dns(ctx, &etcd_cfg).await;
        }
        etcd_cfg
    }

    async fn lookup_core_dns(&self, ctx: &Ctx, etcd_cfg: &etcd::Config) {
        let runtime = &self.app.rt;
        let cfg = &self.app.cfg;
        if !(!runtime.domain_names.read().is_empty() && !runtime.domain_i_ps.read().is_blank() && cfg.etcd_client.read().is_some()) {
            return;
        }
        if cfg.dns_config.read().is_some() {
            // if global DNS is already configured, indicate with a warning, in case
            // users are confused.
            config_log_if(ctx, Some(&anyhow!("DNS store is already configured with {:?}, etcd is not used for DNS store", cfg.dns_config.read().as_ref().map(|_d| "<dns store>"))), &[]);
            return;
        }
        let domain_names = runtime.domain_names.read().clone();
        let domain_i_ps: std::collections::HashSet<String> = runtime.domain_i_ps.read().iter().cloned().collect();
        let srv_port = runtime.srv_port.read().clone();
        let options = vec![
            dns::domain_names(domain_names.clone()),
            dns::domain_i_ps(domain_i_ps),
            dns::domain_port(srv_port),
            dns::core_dns_path(&etcd_cfg.core_dns_path),
        ];
        match dns::new_core_dns(etcd_cfg.config.clone(), options).await {
            Ok(store) => {
                *cfg.dns_config.write() = Some(store);
            }
            Err(e) => {
                *cfg.dns_config.write() = None;
                config_log_if(ctx, Some(&anyhow!("Unable to initialize DNS config for {domain_names:?}: {e}")), &[]);
            }
        }
    }

    fn lookup_site_and_crypto(&self, ctx: &Ctx, s: &config::Config) {
        let site_cfg = match config::lookup_site(s.kv(config::SITE_SUB_SYS, config::DEFAULT), s.kv(config::REGION_SUB_SYS, config::DEFAULT)) {
            Ok(c) => c,
            Err(e) => {
                config_log_if(ctx, Some(&anyhow!("Invalid site configuration: {e}")), &[]);
                Default::default()
            }
        };
        self.app.cfg.site.write().update(site_cfg);

        self.app.cfg.auto_encryption.store(crypto::lookup_auto_encryption(), Ordering::SeqCst); // Enable auto-encryption if enabled
        if self.app.cfg.auto_encryption.load(Ordering::SeqCst) && self.app.cfg.kms.read().is_none() {
            logger::log_fatal(&anyhow!("no KMS configured"), "S3LITE_KMS_AUTO_ENCRYPTION requires a valid KMS configuration", &[]);
        }
    }

    async fn lookup_targets(&self, ctx: &Ctx, s: &config::Config) {
        let transport = cfg_http_client(&self.app.rt);

        bootstrap_trace_msg(self.app, "initialize the event notification targets");
        match notify::fetch_enabled_targets(&GLOBAL_CONTEXT.to_token(), s, transport.clone()).await {
            Ok(l) => {
                *self.app.notify.notify_target_list.write() = Some(l);
            }
            Err(e) => {
                *self.app.notify.notify_target_list.write() = None;
                config_log_if(ctx, Some(&anyhow!("Unable to initialize notification target(s): {e}")), &[]);
            }
        }
    }

    /// Replace the in-memory server config (a fresh `newSrvConfig`).
    pub fn set_server_config(&self, c: config::Config) {
        let _g = self.app.cfg.server_config_mu.write();
        *self.app.cfg.server_config.write() = Some(c);
    }

    fn apply_api(&self, apply_args: &ApplyArgs<'_>) {
        let api_config = match api::lookup_config(apply_args.s.kv(config::API_SUB_SYS, config::DEFAULT)) {
            Ok(c) => c,
            Err(error) => {
                config_log_if(apply_args.ctx, Some(&anyhow!("Invalid api configuration: {error}")), &[]);
                Default::default()
            }
        };
        let counts: Vec<isize> = apply_args.drive_counts.iter().map(|x| *x as isize).collect();
        self.app.cfg.api_config.init(self.app, api_config.clone(), &counts, apply_args.legacy);
        self.app.repl.set_instance_transport(Arc::new(new_http_transport_with_timeout(&self.app.rt, api_config.remote_transport_deadline.to_std_deadline())));
    }

    fn apply_compress(&self, apply_args: &ApplyArgs<'_>) -> Result<()> {
        let cmp_cfg = match compress::lookup_config(apply_args.s.kv(config::COMPRESSION_SUB_SYS, config::DEFAULT)) {
            Ok(c) => c,
            Err(error) => return Err(anyhow!("Unable to setup Compression: {error}")),
        };
        let _g = self.app.cfg.compress_config_mu.lock();
        *self.app.cfg.compress_config.write() = cmp_cfg;
        Ok(())
    }

    fn apply_storage_class(&self, apply_args: &ApplyArgs<'_>) {
        for (i, set_drive_count) in apply_args.drive_counts.iter().enumerate() {
            let sc = match storageclass::lookup_config(apply_args.s.kv(config::STORAGE_CLASS_SUB_SYS, config::DEFAULT), *set_drive_count) {
                Ok(sc) => sc,
                Err(error) => {
                    config_log_if(apply_args.ctx, Some(&anyhow!("Unable to initialize storage class config: {error}")), &[]);
                    break;
                }
            };
            if i == 0 {
                self.app.cfg.storage_class.write().update(sc);
            }
        }
    }

    fn apply_drive(&self, apply_args: &ApplyArgs<'_>) {
        match drive::lookup_config(apply_args.s.kv(config::DRIVE_SUB_SYS, config::DEFAULT)) {
            Err(error) => {
                config_log_if(apply_args.ctx, Some(&anyhow!("Unable to load drive config: {error}")), &[]);
            }
            Ok(drive_config) => {
                if let Err(error) = self.app.cfg.drive_config.write().update(drive_config) {
                    config_log_if(apply_args.ctx, Some(&anyhow!("Unable to update drive config: {error}")), &[]);
                }
            }
        }
    }

    fn apply_heal(&self, apply_args: &ApplyArgs<'_>) -> Option<Error> {
        match heal::lookup_config(apply_args.s.kv(config::HEAL_SUB_SYS, config::DEFAULT)) {
            Err(err) => Some(anyhow!("Unable to apply heal config: {err}")),
            Ok(heal_cfg) => {
                self.app.heal.heal_config.write().update(heal_cfg);
                None
            }
        }
    }

    fn apply_batch(&self, apply_args: &ApplyArgs<'_>) -> Option<Error> {
        match batch::lookup_config(apply_args.s.kv(config::BATCH_SUB_SYS, config::DEFAULT)) {
            Err(err) => Some(anyhow!("Unable to apply batch config: {err}")),
            Ok(batch_cfg) => {
                self.app.batch.batch_config.write().update(batch_cfg);
                None
            }
        }
    }

    fn apply_scanner(&self, apply_args: &ApplyArgs<'_>) -> Option<Error> {
        let scanner_cfg = match scanner::lookup_config(apply_args.s.kv(config::SCANNER_SUB_SYS, config::DEFAULT)) {
            Err(err) => return Some(anyhow!("Unable to apply scanner config: {err}")),
            Ok(c) => c,
        };
        // update dynamic scanner values.
        let sc = &self.app.scanner;
        sc.scanner_idle_mode.store(scanner_cfg.idle_mode as i32, Ordering::SeqCst);
        sc.scanner_cycle.store(scanner_cfg.cycle.as_nanos() as i64, Ordering::SeqCst);
        sc.scanner_excess_object_versions.store(scanner_cfg.excess_versions as i64, Ordering::SeqCst);
        sc.scanner_excess_folders.store(scanner_cfg.excess_folders as i64, Ordering::SeqCst);
        config_log_if(apply_args.ctx, sc.scanner_sleeper.update(scanner_cfg.delay, scanner_cfg.max_wait).err().as_ref(), &[]);
        None
    }

    fn apply_ilm(&self, apply_args: &ApplyArgs<'_>) -> Option<Error> {
        let ilm_cfg = match { let (c, e) = ilm::lookup_config(apply_args.s.kv(config::ILM_SUB_SYS, config::DEFAULT)); e.map(|_| c) } {
            Err(err) => return Some(anyhow!("Unable to apply ilm config: {err}")),
            Ok(c) => c,
        };
        if let Some(ts) = self.app.ilm.transition_state.read().as_ref() {
            ts.update_workers(ilm_cfg.transition_workers as i32);
        }
        if let Some(es) = self.app.ilm.expiry_state.read().as_ref() {
            es.resize_workers(ilm_cfg.expiration_workers as i32);
        }
        self.app.ilm.ilm_config.update(ilm_cfg);
        None
    }
}

async fn apply_logger_webhook(app: &AppState, apply_args: &ApplyArgs<'_>) {
    let mut logger_cfg = match logger::lookup_config_for_sub_sys(apply_args.ctx, apply_args.s, config::LOGGER_WEBHOOK_SUB_SYS) {
        Ok(c) => c,
        Err(error) => {
            config_log_if(apply_args.ctx, Some(&anyhow!("Unable to load logger webhook config: {error}")), &[]);
            Default::default()
        }
    };
    let user_agent = get_user_agent(get_srv_mode(&app.rt));
    for (_n, l) in logger_cfg.http.iter_mut() {
        if l.enabled {
            l.log_once_if = Some(config_log_once_console_fn());
            l.user_agent = user_agent.clone();
            l.transport = Some(new_http_transport_with_client_certs(&app.rt, &l.client_cert, &l.client_key).await);
        }
    }
    // Webhook workers outlive the bounded configuration reload.
    let errs = logger::update_http_webhooks(&GLOBAL_CONTEXT, &logger_cfg.http).await;
    if !errs.is_empty() {
        config_log_if(apply_args.ctx, Some(&anyhow!("Unable to update logger webhook config: {errs:?}")), &[]);
    }
}

async fn apply_audit_webhook(app: &AppState, apply_args: &ApplyArgs<'_>) {
    let mut logger_cfg = match logger::lookup_config_for_sub_sys(apply_args.ctx, apply_args.s, config::AUDIT_WEBHOOK_SUB_SYS) {
        Ok(c) => c,
        Err(error) => {
            config_log_if(apply_args.ctx, Some(&anyhow!("Unable to load audit webhook config: {error}")), &[]);
            Default::default()
        }
    };
    let user_agent = get_user_agent(get_srv_mode(&app.rt));
    for (_n, l) in logger_cfg.audit_webhook.iter_mut() {
        if l.enabled {
            l.log_once_if = Some(config_log_once_console_fn());
            l.user_agent = user_agent.clone();
            l.transport = Some(new_http_transport_with_client_certs(&app.rt, &l.client_cert, &l.client_key).await);
        }
    }

    // Both the queue worker and disk replay follow the server lifetime.
    let errs = logger::update_audit_webhooks(&GLOBAL_CONTEXT, &logger_cfg.audit_webhook).await;
    if !errs.is_empty() {
        config_log_if(apply_args.ctx, Some(&anyhow!("Unable to update audit webhook targets: {errs:?}")), &[]);
    }
}

async fn apply_audit_kafka(app: &AppState, apply_args: &ApplyArgs<'_>) {
    let mut logger_cfg = match logger::lookup_config_for_sub_sys(apply_args.ctx, apply_args.s, config::AUDIT_KAFKA_SUB_SYS) {
        Ok(c) => c,
        Err(error) => {
            config_log_if(apply_args.ctx, Some(&anyhow!("Unable to load audit kafka config: {error}")), &[]);
            Default::default()
        }
    };
    for (_n, l) in logger_cfg.audit_kafka.iter_mut() {
        if l.enabled {
            if l.tls.enable {
                l.tls.root_c_as = global_root_cert_store(&app.rt).map(|apply_args| (*apply_args).clone());
            }
            l.log_once = Some(config_log_once_fn());
        }
    }
    // The Kafka disk replay follows the server lifetime as well.
    let errs = logger::update_audit_kafka_targets(&GLOBAL_CONTEXT, &logger_cfg).await;
    if !errs.is_empty() {
        config_log_if(apply_args.ctx, Some(&anyhow!("Unable to update audit kafka targets: {errs:?}")), &[]);
    }
}
