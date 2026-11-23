use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::{deliver_stored, log_message};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use crate::internal::event::target::mqtt::constants::{RECONNECT_INTERVAL, STORE_PREFIX};
use crate::internal::event::target::mqtt::mqtt_args::MQTTArgs;
#[cfg(feature = "mqtt")]
use crate::internal::event::target::mqtt::mqtt_target::MQTTTarget;

// The rumqttc options for the broker of the target.
#[cfg(feature = "mqtt")]
pub(super) fn mqtt_options(args: &MQTTArgs) -> Result<rumqttc::MqttOptions> {
    // Using hex here, to make sure we avoid 23
    // character limit on client_id according to
    // MQTT spec.
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_nanos());
    let client_id = format!("{nanos:x}");

    let broker = url::Url::parse(&args.broker.string())?;
    let host = broker.host_str().unwrap_or("").to_string();
    let tls = matches!(broker.scheme(), "ssl" | "tls" | "tcps" | "wss");
    let port = broker.port().unwrap_or(if tls { 8883 } else { 1883 });
    let mut options = rumqttc::MqttOptions::new(client_id, host, port);
    options.set_clean_session(true);
    options.set_credentials(args.user.clone(), args.password.clone());
    options.set_keep_alive(args.keep_alive);
    // TODO(port): SetMaxReconnectInterval(args.MaxReconnectInterval) has no rumqttc equivalent
    if tls {
        // SetTLSConfig(&tls.Config{RootCAs: args.RootCAs})
        // TODO(port): build rumqttc::TlsConfiguration from args.RootCAs
        options.set_transport(rumqttc::Transport::tls_with_default_config());
    }
    Ok(options)
}

// The connection driver (paho runs this internally): keeps `connected` in step with the broker.
#[cfg(feature = "mqtt")]
pub(super) fn spawn_connection_driver(mut connection: rumqttc::Connection, connected: Arc<AtomicBool>) {
    std::thread::spawn(move || {
        for notification in connection.iter() {
            match notification {
                Ok(rumqttc::Event::Incoming(rumqttc::Packet::ConnAck(_))) => connected.store(true, Ordering::SeqCst),
                Ok(_) => {}
                Err(_) => {
                    connected.store(false, Ordering::SeqCst);
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        }
    });
}

// token := target.client.Connect(); token.WaitTimeout(reconnectInterval)
#[cfg(feature = "mqtt")]
pub(super) fn wait_connected(connected: &AtomicBool) -> Result<()> {
    let start = std::time::Instant::now();
    while !connected.load(Ordering::SeqCst) {
        if start.elapsed() >= RECONNECT_INTERVAL {
            return Err(store::StoreError::NotConnected.into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

// NewMQTTTarget - creates new MQTT target.
#[cfg(feature = "mqtt")]
pub fn new_mqtt_target(id: &str, args: MQTTArgs, logger_once: logger::LogOnce) -> Result<Arc<MQTTTarget>> {
    let mut args = args;
    if args.max_reconnect_interval == Duration::ZERO {
        // Default interval
        // https://github.com/eclipse/paho.mqtt.golang/blob/master/options.go#L115
        args.max_reconnect_interval = Duration::from_mins(10);
    }

    if args.keep_alive == Duration::ZERO {
        args.keep_alive = Duration::from_secs(10);
    }

    let mut queue_store: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.queue_dir != "" {
        let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-mqtt-", id));
        let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
        if let Err(error) = qs.open() {
            return Err(anyhow!("unable to initialize the queue store of MQTT `{id}`: {error}"));
        }
        queue_store = Some(Arc::new(qs));
    }

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(MQTTTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "mqtt".to_string() },
        args,
        client: std::sync::Mutex::new(None),
        store: queue_store,
        quit_ch,
        logger_once,
    });

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}
