//! ConfigApplier: the single writer of the reloadable configuration groups (AppState design: `applyDynamicConfig`).
//!
//! Every function that used to write `app().cfg.*` (and the worker/scanner/ILM knobs a reload also turns) now lives on
//! [`ConfigApplier`], which holds the state it writes. The process uses [`ConfigApplier::global`]; a test builds its own
//! `AppState`, applies a configuration and asserts that only that state changed.
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;
use std::sync::atomic::Ordering;
use crate::internal::config;
use crate::internal::config::api;
use crate::internal::config::batch;
use crate::internal::config::browser;
use crate::internal::config::callhome;
use crate::internal::config::compress;
use crate::internal::config::dns;
use crate::internal::config::drive;
use crate::internal::config::etcd;
use crate::internal::config::heal;
use crate::internal::config::ilm;
use crate::internal::config::lambda;
use crate::internal::config::notify;
use crate::internal::config::scanner;
use crate::internal::config::storageclass;
use crate::internal::config::subnet;
use crate::internal::crypto;
use crate::internal::http as xhttp;
use crate::internal::logger;
use crate::pkg::env;
use crate::vendor::errors;
use super::*;

/// The inputs of one dynamic-config application (keeps the per-group methods within the parameter limit).
pub struct ApplyArgs<'x> {
    pub ctx: &'x Ctx,
    pub s: &'x config::Config,
    /// Erasure stripe size of each pool (`ObjectLayer::SetDriveCounts`).
    pub driveCounts: Vec<i32>,
    /// `ObjectLayer::Legacy`.
    pub legacy: bool,
}

/// Outcome of one group: `Err` aborts the reload, `Ok(Some(e))` is reported after the server config was updated.
type Applied = Result<Option<Error>>;

pub struct ConfigApplier<'a> {
    app: &'a AppState,
}

impl ConfigApplier<'static> {
    /// The process-wide applier (callers that do not hold one yet; goes away with `app()`).
    pub fn global() -> ConfigApplier<'static> {
        ConfigApplier { app: app() }
    }
}

impl<'a> ConfigApplier<'a> {
    pub fn new(app: &'a AppState) -> Self {
        ConfigApplier { app }
    }

    /// applyDynamicConfig will apply dynamic config values.
    /// Dynamic systems should be in config.SubSystemsDynamic as well.
    pub async fn applyDynamicConfig(&self, ctx: &Ctx, objAPI: Option<&dyn ObjectLayer>, s: &config::Config) -> Result<()> {
        for subSys in config::SubSystemsDynamic.ToSlice() {
            self.applyDynamicConfigForSubSys(ctx, objAPI, s, &subSys).await?;
        }
        Ok(())
    }

    pub async fn applyDynamicConfigForSubSys(&self, ctx: &Ctx, objAPI: Option<&dyn ObjectLayer>, s: &config::Config, subSys: &str) -> Result<()> {
        let objAPI = match objAPI {
            None => return Err(PeerError::ServerNotInitialized.into()),
            Some(o) => o,
        };
        let args = ApplyArgs { ctx, s, driveCounts: objAPI.SetDriveCounts(), legacy: objAPI.Legacy() };
        self.applyWith(&args, subSys).await
    }

    /// The object-layer independent core of [`Self::applyDynamicConfigForSubSys`].
    pub async fn applyWith(&self, args: &ApplyArgs<'_>, subSys: &str) -> Result<()> {
        let soft = self.apply_group(args, subSys).await?;
        self.store_server_config(args.s, subSys);
        match soft.and_then(|e| errors::Join(vec![e])) {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }

    async fn apply_group(&self, a: &ApplyArgs<'_>, subSys: &str) -> Applied {
        match subSys {
            config::APISubSys | config::CompressionSubSys | config::StorageClassSubSys
            | config::SubnetSubSys | config::CallhomeSubSys | config::DriveSubSys => self.apply_basic(a, subSys),
            config::HealSubSys | config::BatchSubSys | config::ScannerSubSys
            | config::ILMSubSys | config::BrowserSubSys => Ok(self.apply_workers(a, subSys)),
            config::LoggerWebhookSubSys | config::AuditWebhookSubSys | config::AuditKafkaSubSys => {
                self.apply_logging(a, subSys).await;
                Ok(None)
            }
            _ => Ok(None),
        }
    }

    fn apply_basic(&self, a: &ApplyArgs<'_>, subSys: &str) -> Applied {
        match subSys {
            config::APISubSys => self.apply_api(a),
            config::CompressionSubSys => return self.apply_compress(a).map(|_| None),
            config::StorageClassSubSys => self.apply_storage_class(a),
            config::SubnetSubSys => self.apply_subnet(a),
            config::CallhomeSubSys => self.apply_callhome(a),
            _ => self.apply_drive(a),
        }
        Ok(None)
    }

    fn apply_workers(&self, a: &ApplyArgs<'_>, subSys: &str) -> Option<Error> {
        match subSys {
            config::HealSubSys => self.apply_heal(a),
            config::BatchSubSys => self.apply_batch(a),
            config::ScannerSubSys => self.apply_scanner(a),
            config::ILMSubSys => self.apply_ilm(a),
            _ => self.apply_browser(a),
        }
    }

    async fn apply_logging(&self, a: &ApplyArgs<'_>, subSys: &str) {
        match subSys {
            config::LoggerWebhookSubSys => apply_logger_webhook(self.app, a).await,
            config::AuditWebhookSubSys => apply_audit_webhook(self.app, a).await,
            _ => apply_audit_kafka(a).await,
        }
    }

    fn store_server_config(&self, s: &config::Config, subSys: &str) {
        let _g = self.app.cfg.server_config_mu.write();
        if let Some(cfg) = self.app.cfg.server_config.write().as_mut() {
            cfg.insert(subSys.to_string(), s.sub(subSys).clone());
        }
    }

    /// Initial load: DNS store, etcd, site, auto-encryption, target lists, then the dynamic groups.
    pub async fn lookupConfigs(&self, s: &mut config::Config, objAPI: Option<&dyn ObjectLayer>) {
        let ctx = &GlobalContext;
        self.lookup_dns_webhook(ctx).await;
        let etcdCfg = self.lookup_etcd(ctx, s).await;
        // Bucket federation is 'true' only when IAM assets are not namespaced
        // per tenant and all tenants interested in globally available users
        // if namespace was requested such as specifying etcdPathPrefix then
        // we assume that users are interested in global bucket support
        // but not federation.
        self.app.cfg.bucket_federation.store(etcdCfg.PathPrefix == "" && etcdCfg.Enabled, Ordering::SeqCst);
        self.lookup_site_and_crypto(ctx, s);
        self.lookup_targets(ctx, s).await;
        bootstrapTraceMsg(self.app, "applying the dynamic configuration");
        // Apply dynamic config values
        if let Err(err) = self.applyDynamicConfig(ctx, objAPI, s).await {
            configLogIf(ctx, Some(&err), &[]);
        }
    }

    async fn lookup_dns_webhook(&self, ctx: &Ctx) {
        let (dnsURL, dnsUser, dnsPass, mut err) = match env::LookupEnv(config::EnvDNSWebhook) {
            Ok((a, b, c)) => (a, b, c, None),
            Err(e) => (String::new(), String::new(), String::new(), Some(e)),
        };
        if let Some(e) = &err {
            configLogIf(ctx, Some(&anyhow!("Unable to initialize remote webhook DNS config {}", e)), &[]);
        }
        if err.is_none() && dnsURL != "" {
            bootstrapTraceMsg(self.app, "initialize remote bucket DNS store");
            let mut opts = vec![dns::Authentication(dnsUser.clone(), dnsPass.clone())];
            if let Some(rc) = globalRootCertStore() {
                opts.push(dns::RootCAs(rc));
            }
            match dns::NewOperatorDNS(&dnsURL, opts) {
                Ok(store) => {
                    *self.app.cfg.dns_config.write() = Some(store);
                }
                Err(e) => {
                    *self.app.cfg.dns_config.write() = None;
                    configLogIf(ctx, Some(&anyhow!("Unable to initialize remote webhook DNS config {}", e)), &[]);
                }
            }
        }
    }

    async fn lookup_etcd(&self, ctx: &Ctx, s: &config::Config) -> etcd::Config {
        let etcdCfg = match etcd::LookupConfig(s.kv(config::EtcdSubSys, config::Default), globalRootCertStore()) {
            Ok(c) => c,
            Err(e) => {
                configLogIf(ctx, Some(&anyhow!("Unable to initialize etcd config: {}", e)), &[]);
                etcd::Config::default()
            }
        };
        if etcdCfg.Enabled {
            bootstrapTraceMsg(self.app, "initialize etcd store");
            match etcd::New(etcdCfg.clone()).await {
                Ok(c) => {
                    *self.app.cfg.etcd_client.write() = c.map(|c| Arc::new(c.into_vendor()));
                }
                Err(e) => {
                    *self.app.cfg.etcd_client.write() = None;
                    configLogIf(ctx, Some(&anyhow!("Unable to initialize etcd config: {}", e)), &[]);
                }
            }
            self.lookup_core_dns(ctx, &etcdCfg).await;
        }
        etcdCfg
    }

    async fn lookup_core_dns(&self, ctx: &Ctx, etcdCfg: &etcd::Config) {
        let rt = &self.app.rt;
        let cfg = &self.app.cfg;
        if !(rt.domain_names.read().len() != 0 && !rt.domain_i_ps.read().IsEmpty() && cfg.etcd_client.read().is_some()) {
            return;
        }
        if cfg.dns_config.read().is_some() {
            // if global DNS is already configured, indicate with a warning, in case
            // users are confused.
            configLogIf(ctx, Some(&anyhow!("DNS store is already configured with {:?}, etcd is not used for DNS store", cfg.dns_config.read().as_ref().map(|d| "<dns store>"))), &[]);
            return;
        }
        let domainNames = rt.domain_names.read().clone();
        let domainIPs: std::collections::HashSet<String> = rt.domain_i_ps.read().iter().cloned().collect();
        let srvPort = rt.srv_port.read().clone();
        let opts = vec![
            dns::DomainNames(domainNames.clone()),
            dns::DomainIPs(domainIPs),
            dns::DomainPort(srvPort),
            dns::CoreDNSPath(&etcdCfg.CoreDNSPath),
        ];
        match dns::NewCoreDNS(etcdCfg.Config.clone(), opts).await {
            Ok(store) => {
                *cfg.dns_config.write() = Some(store);
            }
            Err(e) => {
                *cfg.dns_config.write() = None;
                configLogIf(ctx, Some(&anyhow!("Unable to initialize DNS config for {:?}: {}", domainNames, e)), &[]);
            }
        }
    }

    fn lookup_site_and_crypto(&self, ctx: &Ctx, s: &config::Config) {
        let siteCfg = match config::LookupSite(s.kv(config::SiteSubSys, config::Default), s.kv(config::RegionSubSys, config::Default)) {
            Ok(c) => c,
            Err(e) => {
                configLogIf(ctx, Some(&anyhow!("Invalid site configuration: {}", e)), &[]);
                Default::default()
            }
        };
        self.app.cfg.site.write().Update(siteCfg);

        self.app.cfg.auto_encryption.store(crypto::LookupAutoEncryption(), Ordering::SeqCst); // Enable auto-encryption if enabled
        if self.app.cfg.auto_encryption.load(Ordering::SeqCst) && self.app.cfg.kms.read().is_none() {
            logger::Fatal(&anyhow!("no KMS configured"), "S3LITE_KMS_AUTO_ENCRYPTION requires a valid KMS configuration", &[]);
        }
    }

    async fn lookup_targets(&self, ctx: &Ctx, s: &config::Config) {
        let transport = cfgHTTPClient();

        bootstrapTraceMsg(self.app, "initialize the event notification targets");
        match notify::FetchEnabledTargets(&GlobalContext.to_token(), s, transport.clone()).await {
            Ok(l) => {
                *self.app.notify.notify_target_list.write() = Some(l);
            }
            Err(e) => {
                *self.app.notify.notify_target_list.write() = None;
                configLogIf(ctx, Some(&anyhow!("Unable to initialize notification target(s): {}", e)), &[]);
            }
        }

        bootstrapTraceMsg(self.app, "initialize the lambda targets");
        match lambda::FetchEnabledTargets(&GlobalContext.to_token(), s, transport.clone()).await {
            Ok(l) => {
                *self.app.notify.lambda_target_list.write() = Some(Arc::new(l));
            }
            Err(e) => {
                *self.app.notify.lambda_target_list.write() = None;
                configLogIf(ctx, Some(&anyhow!("Unable to initialize lambda target(s): {}", e)), &[]);
            }
        }
    }

    /// Replace the in-memory server config (a fresh `newSrvConfig`).
    pub fn setServerConfig(&self, c: config::Config) {
        let _g = self.app.cfg.server_config_mu.write();
        *self.app.cfg.server_config.write() = Some(c);
    }

    fn apply_api(&self, a: &ApplyArgs<'_>) {
        let apiConfig = match api::LookupConfig(a.s.kv(config::APISubSys, config::Default)) {
            Ok(c) => c,
            Err(err) => {
                configLogIf(a.ctx, Some(&anyhow!("Invalid api configuration: {}", err)), &[]);
                Default::default()
            }
        };
        let counts: Vec<isize> = a.driveCounts.iter().map(|x| *x as isize).collect();
        self.app.cfg.api_config.init(self.app, apiConfig.clone(), &counts, a.legacy);
        setRemoteInstanceTransport(Arc::new(NewHTTPTransportWithTimeout(apiConfig.RemoteTransportDeadline.to_std_deadline())));
    }

    fn apply_compress(&self, a: &ApplyArgs<'_>) -> Result<()> {
        let cmpCfg = match compress::LookupConfig(a.s.kv(config::CompressionSubSys, config::Default)) {
            Ok(c) => c,
            Err(err) => return Err(anyhow!("Unable to setup Compression: {}", err)),
        };
        let _g = self.app.cfg.compress_config_mu.lock();
        *self.app.cfg.compress_config.write() = cmpCfg;
        Ok(())
    }

    fn apply_storage_class(&self, a: &ApplyArgs<'_>) {
        for (i, setDriveCount) in a.driveCounts.iter().enumerate() {
            let sc = match storageclass::LookupConfig(a.s.kv(config::StorageClassSubSys, config::Default), *setDriveCount) {
                Ok(sc) => sc,
                Err(err) => {
                    configLogIf(a.ctx, Some(&anyhow!("Unable to initialize storage class config: {}", err)), &[]);
                    break;
                }
            };
            if i == 0 {
                self.app.cfg.storage_class.write().Update(sc);
            }
        }
    }

    fn apply_subnet(&self, a: &ApplyArgs<'_>) {
        let transport = self.app.repl.remote_target_transport.read().as_ref().map(|_| reqwest::Client::new()) /* TODO(compile): subnet transport is a reqwest::Client, the global is a dyn net_http::RoundTripper */;
        match subnet::LookupConfig(a.s.kv(config::SubnetSubSys, config::Default), transport) {
            Err(err) => {
                configLogIf(a.ctx, Some(&anyhow!("Unable to parse subnet configuration: {}", err)), &[]);
            }
            Ok(subnetConfig) => {
                self.app.cfg.subnet_config.write().Update(subnetConfig, self.app.rt.is_cicd.load(Ordering::SeqCst));
                self.app.cfg.subnet_config.read().ApplyEnv(); // update environment settings for Console UI
            }
        }
    }

    fn apply_callhome(&self, a: &ApplyArgs<'_>) {
        match callhome::LookupConfig(a.s.kv(config::CallhomeSubSys, config::Default)) {
            Err(err) => {
                configLogIf(a.ctx, Some(&anyhow!("Unable to load callhome config: {}", err)), &[]);
            }
            Ok(mut callhomeCfg) => {
                if callhomeCfg.Enable {
                    configLogIf(a.ctx, Some(&anyhow!("callhome is configured but ignored: s3.lite does not upload diagnostics to s3.lite SUBNET")), &[]);
                }
                callhomeCfg.Enable = false;
                self.app.cfg.callhome_config.write().Update(callhomeCfg);
            }
        }
    }

    fn apply_drive(&self, a: &ApplyArgs<'_>) {
        match drive::LookupConfig(a.s.kv(config::DriveSubSys, config::Default)) {
            Err(err) => {
                configLogIf(a.ctx, Some(&anyhow!("Unable to load drive config: {}", err)), &[]);
            }
            Ok(driveConfig) => {
                if let Err(err) = self.app.cfg.drive_config.write().Update(driveConfig) {
                    configLogIf(a.ctx, Some(&anyhow!("Unable to update drive config: {}", err)), &[]);
                }
            }
        }
    }

    fn apply_browser(&self, a: &ApplyArgs<'_>) -> Option<Error> {
        match browser::LookupConfig(a.s.kv(config::BrowserSubSys, config::Default)) {
            Err(err) => Some(anyhow!("Unable to apply browser config: {}", err)),
            Ok(browserCfg) => {
                self.app.cfg.browser_config.write().Update(browserCfg);
                None
            }
        }
    }

    fn apply_heal(&self, a: &ApplyArgs<'_>) -> Option<Error> {
        match heal::LookupConfig(a.s.kv(config::HealSubSys, config::Default)) {
            Err(err) => Some(anyhow!("Unable to apply heal config: {}", err)),
            Ok(healCfg) => {
                self.app.heal.heal_config.write().Update(healCfg);
                None
            }
        }
    }

    fn apply_batch(&self, a: &ApplyArgs<'_>) -> Option<Error> {
        match batch::LookupConfig(a.s.kv(config::BatchSubSys, config::Default)) {
            Err(err) => Some(anyhow!("Unable to apply batch config: {}", err)),
            Ok(batchCfg) => {
                self.app.batch.batch_config.write().Update(batchCfg);
                None
            }
        }
    }

    fn apply_scanner(&self, a: &ApplyArgs<'_>) -> Option<Error> {
        let scannerCfg = match scanner::LookupConfig(a.s.kv(config::ScannerSubSys, config::Default)) {
            Err(err) => return Some(anyhow!("Unable to apply scanner config: {}", err)),
            Ok(c) => c,
        };
        // update dynamic scanner values.
        let sc = &self.app.scanner;
        sc.scanner_idle_mode.store(scannerCfg.IdleMode as i32, Ordering::SeqCst);
        sc.scanner_cycle.store(scannerCfg.Cycle.as_nanos() as i64, Ordering::SeqCst);
        sc.scanner_excess_object_versions.store(scannerCfg.ExcessVersions as i64, Ordering::SeqCst);
        sc.scanner_excess_folders.store(scannerCfg.ExcessFolders as i64, Ordering::SeqCst);
        configLogIf(a.ctx, sc.scanner_sleeper.Update(scannerCfg.Delay, scannerCfg.MaxWait).err().as_ref(), &[]);
        None
    }

    fn apply_ilm(&self, a: &ApplyArgs<'_>) -> Option<Error> {
        let ilmCfg = match { let (c, e) = ilm::LookupConfig(a.s.kv(config::ILMSubSys, config::Default)); e.map(|_| c) } {
            Err(err) => return Some(anyhow!("Unable to apply ilm config: {}", err)),
            Ok(c) => c,
        };
        if let Some(ts) = self.app.ilm.transition_state.read().as_ref() {
            ts.UpdateWorkers(ilmCfg.TransitionWorkers as i32);
        }
        if let Some(es) = self.app.ilm.expiry_state.read().as_ref() {
            es.ResizeWorkers(ilmCfg.ExpirationWorkers as i32);
        }
        self.app.ilm.ilm_config.update(ilmCfg);
        None
    }
}

async fn apply_logger_webhook(app: &AppState, a: &ApplyArgs<'_>) {
    let mut loggerCfg = match logger::LookupConfigForSubSys(a.ctx, a.s, config::LoggerWebhookSubSys) {
        Ok(c) => c,
        Err(err) => {
            configLogIf(a.ctx, Some(&anyhow!("Unable to load logger webhook config: {}", err)), &[]);
            Default::default()
        }
    };
    let userAgent = getUserAgent(getSrvMode(&app.rt));
    for (n, l) in loggerCfg.HTTP.iter_mut() {
        if l.Enabled {
            l.LogOnceIf = Some(configLogOnceConsoleFn());
            l.UserAgent = userAgent.clone();
            l.Transport = Some(Arc::new(xhttp::netHttpAdapter(NewHTTPTransportWithClientCerts(&l.ClientCert, &l.ClientKey).await)));
        }
    }
    // Webhook workers outlive the bounded configuration reload.
    let errs = logger::UpdateHTTPWebhooks(&GlobalContext, &loggerCfg.HTTP).await;
    if errs.len() > 0 {
        configLogIf(a.ctx, Some(&anyhow!("Unable to update logger webhook config: {:?}", errs)), &[]);
    }
}

async fn apply_audit_webhook(app: &AppState, a: &ApplyArgs<'_>) {
    let mut loggerCfg = match logger::LookupConfigForSubSys(a.ctx, a.s, config::AuditWebhookSubSys) {
        Ok(c) => c,
        Err(err) => {
            configLogIf(a.ctx, Some(&anyhow!("Unable to load audit webhook config: {}", err)), &[]);
            Default::default()
        }
    };
    let userAgent = getUserAgent(getSrvMode(&app.rt));
    for (n, l) in loggerCfg.AuditWebhook.iter_mut() {
        if l.Enabled {
            l.LogOnceIf = Some(configLogOnceConsoleFn());
            l.UserAgent = userAgent.clone();
            l.Transport = Some(Arc::new(xhttp::netHttpAdapter(NewHTTPTransportWithClientCerts(&l.ClientCert, &l.ClientKey).await)));
        }
    }

    // Both the queue worker and disk replay follow the server lifetime.
    let errs = logger::UpdateAuditWebhooks(&GlobalContext, &loggerCfg.AuditWebhook).await;
    if errs.len() > 0 {
        configLogIf(a.ctx, Some(&anyhow!("Unable to update audit webhook targets: {:?}", errs)), &[]);
    }
}

async fn apply_audit_kafka(a: &ApplyArgs<'_>) {
    let mut loggerCfg = match logger::LookupConfigForSubSys(a.ctx, a.s, config::AuditKafkaSubSys) {
        Ok(c) => c,
        Err(err) => {
            configLogIf(a.ctx, Some(&anyhow!("Unable to load audit kafka config: {}", err)), &[]);
            Default::default()
        }
    };
    for (n, l) in loggerCfg.AuditKafka.iter_mut() {
        if l.Enabled {
            if l.TLS.Enable {
                l.TLS.RootCAs = globalRootCertStore().map(|a| (*a).clone());
            }
            l.LogOnce = Some(configLogOnceFn());
        }
    }
    // The Kafka disk replay follows the server lifetime as well.
    let errs = logger::UpdateAuditKafkaTargets(&GlobalContext, &loggerCfg).await;
    if errs.len() > 0 {
        configLogIf(a.ctx, Some(&anyhow!("Unable to update audit kafka targets: {:?}", errs)), &[]);
    }
}
