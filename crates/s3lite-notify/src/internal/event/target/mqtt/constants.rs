use s3lite_kernel::domain::kernel::vendor::{self, Vendor};
use s3lite_kernel::domain::kernel::vendor_ident::Ident;
use std::path::{Path, PathBuf};
use std::time::Duration;

// TODO(port): github.com/eclipse/paho.mqtt.golang -> `rumqttc` crate (sync Client + a connection-driver thread).

pub(crate) const RECONNECT_INTERVAL: Duration = Duration::from_secs(5);

/// The first part of the name of a target's queue directory.
pub static STORE_PREFIX: Ident = Ident::name("");

/// The directory below `queue_dir` that holds the queued events of the target `id` of the kind `kind`.
pub fn store_dir(queue_dir: &str, kind: &str, id: &str) -> PathBuf {
    store_dir_of(vendor::active(), queue_dir, kind, id)
}

/// [`store_dir`] of a server of `vendor`. The default profile keeps using the directory an earlier build wrote for the same
/// target under another name, so that the events queued in it are still delivered.
pub(super) fn store_dir_of(vendor: &Vendor, queue_dir: &str, kind: &str, id: &str) -> PathBuf {
    let tail = format!("-{kind}-{id}");
    let own = Path::new(queue_dir).join(format!("{}{tail}", STORE_PREFIX.build(vendor)));
    if !vendor.is_default() || own.exists() {
        return own;
    }
    earlier_store_dir(queue_dir, &tail).unwrap_or(own)
}

/// The first directory in name order of the form `<vendor name><tail>` below `queue_dir`.
fn earlier_store_dir(queue_dir: &str, tail: &str) -> Option<PathBuf> {
    let named = |path: &PathBuf| {
        let name = path.file_name().and_then(|name| name.to_str()).and_then(|name| name.strip_suffix(tail));
        name.is_some_and(|name| Vendor::new(name).is_ok())
    };
    let entries = std::fs::read_dir(queue_dir).ok()?;
    entries.flatten().map(|entry| entry.path()).filter(|path| path.is_dir() && named(path)).min()
}

#[cfg(test)]
#[path = "store_dir_tests.rs"]
mod store_dir_tests;

// MQTT input constants
pub(crate) const MQTT_BROKER: &str = "broker";

pub(crate) const MQTT_TOPIC: &str = "topic";

pub(crate) const MQTT_QO_S: &str = "qos";

pub(crate) const MQTT_USERNAME: &str = "username";

pub(crate) const MQTT_PASSWORD: &str = "password";

pub(crate) const MQTT_RECONNECT_INTERVAL: &str = "reconnect_interval";

pub(crate) const MQTT_KEEP_ALIVE_INTERVAL: &str = "keep_alive_interval";

pub(crate) const MQTT_QUEUE_DIR: &str = "queue_dir";

pub(crate) const MQTT_QUEUE_LIMIT: &str = "queue_limit";

pub(crate) const ENV_MQTT_ENABLE: &str = "S3LITE_NOTIFY_MQTT_ENABLE";

pub(crate) const ENV_MQTT_BROKER: &str = "S3LITE_NOTIFY_MQTT_BROKER";

pub(crate) const ENV_MQTT_TOPIC: &str = "S3LITE_NOTIFY_MQTT_TOPIC";

pub(crate) const ENV_MQTT_QO_S: &str = "S3LITE_NOTIFY_MQTT_QOS";

pub(crate) const ENV_MQTT_USERNAME: &str = "S3LITE_NOTIFY_MQTT_USERNAME";

pub(crate) const ENV_MQTT_PASSWORD: &str = "S3LITE_NOTIFY_MQTT_PASSWORD";

pub(crate) const ENV_MQTT_RECONNECT_INTERVAL: &str = "S3LITE_NOTIFY_MQTT_RECONNECT_INTERVAL";

pub(crate) const ENV_MQTT_KEEP_ALIVE_INTERVAL: &str = "S3LITE_NOTIFY_MQTT_KEEP_ALIVE_INTERVAL";

pub(crate) const ENV_MQTT_QUEUE_DIR: &str = "S3LITE_NOTIFY_MQTT_QUEUE_DIR";

pub(crate) const ENV_MQTT_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_MQTT_QUEUE_LIMIT";
