//! Limits and rarely taken refusals: redaction in debug output, values too large to represent, a document that is not
//! the expected object and a file that may not be read.
use crate::common::{clean, kvs, scratch};
use s3lite_config::internal::config::ilm::{Config as IlmValues, IlmConfig};
use s3lite_config::internal::config::storageclass as sc;
use s3lite_config::internal::config::{self, heal};
use s3lite_config::pkg::quick;
use std::sync::Arc;

#[test]
fn the_debug_form_of_a_setting_hides_the_lookup_bind_password() {
    let secret = config::KV { key: "lookup_bind_password".into(), value: "hunter2".into(), ..Default::default() };
    let shown = format!("{secret:?}");
    assert!(shown.contains("*redacted*") && !shown.contains("hunter2"), "{shown}");
    let plain = config::KV { key: "server_addr".into(), value: "ldap:389".into(), ..Default::default() };
    assert!(format!("{plain:?}").contains("ldap:389"));
}

#[test]
fn a_bitrot_cycle_that_overflows_the_duration_is_refused() {
    let month = 30 * 24 * 3600 * 1_000_000_000i64;
    assert_eq!(heal::parse_bitrot_config("2m").unwrap(), 2 * month);
    let error = heal::parse_bitrot_config("4000m").unwrap_err();
    assert_eq!(error.to_string(), "bitrot cycle exceeds the maximum representable duration");
}

#[test]
fn the_lifecycle_workers_follow_an_update() {
    let settings = IlmConfig {
        mu: parking_lot::RwLock::new(()),
        cfg: parking_lot::RwLock::new(IlmValues { transition_workers: 3, expiration_workers: 5 }),
    };
    assert_eq!((settings.get_transition_workers(), settings.get_expiration_workers()), (3, 5));
    settings.update(IlmValues { transition_workers: 7, expiration_workers: 9 });
    assert_eq!((settings.get_transition_workers(), settings.get_expiration_workers()), (7, 9));
}

#[test]
fn an_inline_block_beyond_the_signed_range_is_refused() {
    let _e = clean();
    let error = sc::lookup_config(&kvs(&[("inline_block", "9223372036854775808")]), 4).err().expect("too large");
    assert!(error.to_string().contains("exceeds the maximum representable size"), "{error}");
}

mod internal {
    pub mod widget {
        #[derive(Default, serde::Serialize, serde::Deserialize)]
        pub struct Settings {
            pub version: String,
        }
    }
}

struct NoStore;

#[async_trait::async_trait]
impl quick::ConfigStore for NoStore {
    async fn get(&self, _: &str) -> anyhow::Result<Option<Vec<u8>>> {
        Ok(None)
    }

    fn endpoints(&self) -> Vec<String> {
        Vec::new()
    }
}

#[test]
fn a_document_that_is_a_boolean_names_the_package_of_the_expected_type() {
    let file = scratch("quick_boolean").join("flag.json");
    std::fs::write(&file, "true").unwrap();
    let mut settings = internal::widget::Settings::default();
    let none: Option<Arc<NoStore>> = None;
    let error = quick::load_config(&file.to_string_lossy(), &none, &mut settings).unwrap_err().to_string();
    assert!(error.contains("bool") && error.contains("widget.Settings"), "{error}");
}

#[cfg(target_os = "linux")]
#[test]
fn a_file_that_may_not_be_read_reports_permission_denied() {
    // a write-only kernel setting: reading it is refused to every user, the superuser included
    let path = "/proc/sys/vm/compact_memory";
    let none: Option<Arc<NoStore>> = None;
    let mut settings = internal::widget::Settings::default();
    let error = quick::load_config(path, &none, &mut settings).unwrap_err().to_string();
    assert_eq!(error, format!("open {path}: permission denied"));
}
