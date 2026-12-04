use s3lite_logger::internal::store::Store;
use anyhow::anyhow;
use crate::prelude::Result;
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use crate::internal::{event, logger, store};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use crate::internal::event::target::mqtt::constants::{RECONNECT_INTERVAL, STORE_PREFIX};
use crate::internal::event::target::mqtt::MQTTArgs;
#[cfg(feature = "mqtt")]
use crate::internal::event::target::mqtt::MQTTTarget;
#[cfg(feature = "mqtt")]
use super::mqtt_client::MqttSession;
#[cfg(feature = "mqtt")]
use tokio_util::sync::CancellationToken;
#[cfg(feature = "mqtt")]
use s3lite_notify_adapters::mqtt::{DriverConnection, pause_before_reconnect, spawn_driver_thread};

#[cfg(all(test, feature = "mqtt"))]
#[path = "mqtt_driver_tests.rs"]
mod driver_tests;

// The rumqttc options for the broker of the target.
#[cfg(feature = "mqtt")]
pub(super) fn mqtt_options(args: &MQTTArgs) -> Result<rumqttc::MqttOptions> {
    args.validate_keep_alive()?;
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
        let transport = args.root_c_as.clone().map_or_else(rumqttc::Transport::tls_with_default_config, |ca| rumqttc::Transport::tls(ca, None, None));
        options.set_transport(transport);
    }
    Ok(options)
}

// The connection driver (paho runs this internally): keeps `connected` in step with the broker.
#[cfg(feature = "mqtt")]
pub(super) type SpawnDriver = Box<dyn Fn(rumqttc::Connection, Arc<MqttSession>, CancellationToken) + Send + Sync>;

#[cfg(feature = "mqtt")]
pub(super) fn spawn_connection_driver(connection: rumqttc::Connection, session: Arc<MqttSession>, quit: CancellationToken) {
    spawn_driver_thread(connection, move |connection| drive_session(&quit, &session, connection, pause_before_reconnect));
}

#[cfg(feature = "mqtt")]
fn drive_session(
    quit: &CancellationToken,
    session: &MqttSession,
    connection: &mut impl DriverConnection,
    mut reconnect_backoff: impl FnMut(),
) {
    drive_connection(quit, || {
        let Some(notification) = connection.next_event() else { return false };
        match notification {
            Ok(event) => session.observe(event),
            Err(_) => {
                session.disconnect(|| {
                    if session.durable {
                        // Replay starts from disk after a failed session.
                        connection.discard_pending_requests();
                    }
                });
                reconnect_backoff();
            }
        }
        true
    });
    session.disconnect(|| {});
}

#[cfg(feature = "mqtt")]
pub(super) fn drive_connection(quit: &CancellationToken, mut poll_connection: impl FnMut() -> bool) {
    poll_until_quit(quit, &mut poll_connection);
}

// One instance for every poller, so the loop is measured and tested as one function.
#[cfg(feature = "mqtt")]
fn poll_until_quit(quit: &CancellationToken, poll_connection: &mut dyn FnMut() -> bool) {
    while !quit.is_cancelled() && poll_connection() {}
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
        spawn_driver: Box::new(spawn_connection_driver),
        store: queue_store,
        quit_ch,
        logger_once,
    });

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}
