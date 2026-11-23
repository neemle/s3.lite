use crate::cmd::config_log_if;
use anyhow::{Error, anyhow};
use std::sync::atomic::Ordering;
use crate::internal::config;
use s3lite_config::internal::config::{batch, drive, heal, ilm, scanner, storageclass};
use crate::lowered::cmd_config_current_config_applier::apply_args::ApplyArgs;
use crate::lowered::cmd_config_current_config_applier::config_applier::ConfigApplier;

impl<'a> ConfigApplier<'a> {
pub fn apply_storage_class(&self, apply_args: &ApplyArgs<'_>) {
        for (i, set_drive_count) in apply_args.drive_counts.iter().enumerate() {
            let sc = match storageclass::lookup_config(apply_args.server_config.kv(config::STORAGE_CLASS_SUB_SYS, config::DEFAULT), *set_drive_count) {
                Ok(sc) => sc,
                Err(error) => {
                    config_log_if(apply_args.ctx, Some(&anyhow!("Unable to initialize storage class config: {error}")), &[]);
                    break;
                }
            };
            if i == 0 {
                self.app.cells.cfg.storage_class.write().update(sc);
            }
        }
    }

pub fn apply_drive(&self, apply_args: &ApplyArgs<'_>) {
        match drive::lookup_config(apply_args.server_config.kv(config::DRIVE_SUB_SYS, config::DEFAULT)) {
            Err(error) => {
                config_log_if(apply_args.ctx, Some(&anyhow!("Unable to load drive config: {error}")), &[]);
            }
            Ok(drive_config) => {
                if let Err(error) = self.app.cells.cfg.drive_config.write().update(drive_config) {
                    config_log_if(apply_args.ctx, Some(&anyhow!("Unable to update drive config: {error}")), &[]);
                }
            }
        }
    }

pub fn apply_heal(&self, apply_args: &ApplyArgs<'_>) -> Option<Error> {
        match heal::lookup_config(apply_args.server_config.kv(config::HEAL_SUB_SYS, config::DEFAULT)) {
            Err(err) => Some(anyhow!("Unable to apply heal config: {err}")),
            Ok(heal_cfg) => {
                self.app.heal.heal_config.write().update(heal_cfg);
                None
            }
        }
    }

pub fn apply_batch(&self, apply_args: &ApplyArgs<'_>) -> Option<Error> {
        match batch::lookup_config(apply_args.server_config.kv(config::BATCH_SUB_SYS, config::DEFAULT)) {
            Err(err) => Some(anyhow!("Unable to apply batch config: {err}")),
            Ok(batch_cfg) => {
                self.app.batch.batch_config.write().update(batch_cfg);
                None
            }
        }
    }

pub fn apply_scanner(&self, apply_args: &ApplyArgs<'_>) -> Option<Error> {
        let scanner_cfg = match scanner::lookup_config(apply_args.server_config.kv(config::SCANNER_SUB_SYS, config::DEFAULT)) {
            Err(err) => return Some(anyhow!("Unable to apply scanner config: {err}")),
            Ok(scanner_config) => scanner_config,
        };
        // update dynamic scanner values.
        let sc = &self.app.scanner;
        sc.scanner_idle_mode.store(scanner_cfg.idle_mode as i32, Ordering::SeqCst);
        sc.scanner_cycle.store(scanner_cfg.cycle.as_nanos() as i64, Ordering::SeqCst);
        sc.scanner_excess_object_versions.store(scanner_cfg.excess_versions as i64, Ordering::SeqCst);
        sc.scanner_excess_folders.store(scanner_cfg.excess_folders as i64, Ordering::SeqCst);
        sc.scanner_sleeper.update(scanner_cfg.delay, scanner_cfg.max_wait);
        None
    }

pub fn apply_ilm(&self, apply_args: &ApplyArgs<'_>) -> Option<Error> {
        let ilm_cfg = match { let (ilm_config, err) = ilm::lookup_config(apply_args.server_config.kv(config::ILM_SUB_SYS, config::DEFAULT)); err.map(|_| ilm_config) } {
            Err(err) => return Some(anyhow!("Unable to apply ilm config: {err}")),
            Ok(ilm_config) => ilm_config,
        };
        if let Some(ts) = self.app.ilm.transition_state.as_ref() {
            ts.set_worker_count(ilm_cfg.transition_workers as i32);
        }
        if let Some(es) = self.app.ilm.expiry_state.as_ref() {
            es.set_worker_count(ilm_cfg.expiration_workers as i32);
        }
        self.app.ilm.ilm_config.update(ilm_cfg);
        None
    }
}
