//! PORT OF go-src/internal/event/target/mqtt.go (308 lines)
#![warn(unused_must_use)]
use crate::prelude::*;
use crate::internal::event;
use crate::internal::logger;
use crate::internal::once;
use crate::internal::store;
use crate::pkg::net as xnet; // xnet "pkg/net"
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

// TODO(port): github.com/eclipse/paho.mqtt.golang -> `rumqttc` crate (sync Client + a connection-driver thread).

pub const RECONNECT_INTERVAL: Duration = Duration::from_secs(5);
pub const STORE_PREFIX: &str = "minio";

// MQTT input constants
pub const MQTT_BROKER: &str = "broker";
pub const MQTT_TOPIC: &str = "topic";
pub const MQTT_QO_S: &str = "qos";
pub const MQTT_USERNAME: &str = "username";
pub const MQTT_PASSWORD: &str = "password";
pub const MQTT_RECONNECT_INTERVAL: &str = "reconnect_interval";
pub const MQTT_KEEP_ALIVE_INTERVAL: &str = "keep_alive_interval";
pub const MQTT_QUEUE_DIR: &str = "queue_dir";
pub const MQTT_QUEUE_LIMIT: &str = "queue_limit";

pub const ENV_MQTT_ENABLE: &str = "S3LITE_NOTIFY_MQTT_ENABLE";
pub const ENV_MQTT_BROKER: &str = "S3LITE_NOTIFY_MQTT_BROKER";
pub const ENV_MQTT_TOPIC: &str = "S3LITE_NOTIFY_MQTT_TOPIC";
pub const ENV_MQTT_QO_S: &str = "S3LITE_NOTIFY_MQTT_QOS";
pub const ENV_MQTT_USERNAME: &str = "S3LITE_NOTIFY_MQTT_USERNAME";
pub const ENV_MQTT_PASSWORD: &str = "S3LITE_NOTIFY_MQTT_PASSWORD";
pub const ENV_MQTT_RECONNECT_INTERVAL: &str = "S3LITE_NOTIFY_MQTT_RECONNECT_INTERVAL";
pub const ENV_MQTT_KEEP_ALIVE_INTERVAL: &str = "S3LITE_NOTIFY_MQTT_KEEP_ALIVE_INTERVAL";
pub const ENV_MQTT_QUEUE_DIR: &str = "S3LITE_NOTIFY_MQTT_QUEUE_DIR";
pub const ENV_MQTT_QUEUE_LIMIT: &str = "S3LITE_NOTIFY_MQTT_QUEUE_LIMIT";

// MQTTArgs - MQTT target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct MQTTArgs {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(rename = "broker")]
    pub broker: xnet::URL,
    #[serde(rename = "topic")]
    pub topic: String,
    #[serde(rename = "qos")]
    pub qo_s: u8,
    #[serde(rename = "username")]
    pub user: String,
    #[serde(rename = "password")]
    pub password: String,
    #[serde(rename = "reconnectInterval", with = "s3lite_time::go_duration")]
    pub max_reconnect_interval: Duration,
    #[serde(rename = "keepAliveInterval", with = "s3lite_time::go_duration")]
    pub keep_alive: Duration,
    #[serde(skip)] // json:"-"
    pub root_c_as: Option<Vec<u8>>, // *x509.CertPool (PEM)
    #[serde(rename = "queueDir")]
    pub queue_dir: String,
    #[serde(rename = "queueLimit")]
    pub queue_limit: u64,
}

impl MQTTArgs {
    // Validate MQTTArgs fields
    pub fn ensure_valid(&self) -> Result<()> {
        if !self.enable {
            return Ok(());
        }
        let url = xnet::parse_url(&self.broker.string())?;
        match url.scheme.as_str() {
            "ws" | "wss" | "tcp" | "ssl" | "tls" | "tcps" => {}
            _ => {
                return Err(anyhow!("unknown protocol in broker address"));
            }
        }
        if self.queue_dir != "" {
            if !Path::new(&self.queue_dir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }
            if self.qo_s == 0 {
                return Err(anyhow!("qos should be set to 1 or 2 if queueDir is set"));
            }
        }

        Ok(())
    }
}

// mqtt.Client (the part used here)
#[cfg(feature = "mqtt")]
pub struct MQTTClient {
    pub client: rumqttc::Client,
    pub connected: Arc<AtomicBool>,
}

#[cfg(feature = "mqtt")]
impl MQTTClient {
    pub fn is_connection_open(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    pub fn disconnect(&self, _quiesce: u32) {
        let _ = self.client.disconnect();
    }
}

// MQTTTarget - MQTT target.
#[cfg(feature = "mqtt")]
pub struct MQTTTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: MQTTArgs,
    pub client: std::sync::Mutex<Option<Arc<MQTTClient>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub quit_ch: tokio_util::sync::CancellationToken,
    pub logger_once: logger::LogOnce,
}

#[cfg(feature = "mqtt")]
impl MQTTTarget {
    // ID - returns target ID.
    pub fn id(&self) -> event::TargetID {
        self.id.clone()
    }

    // Name - returns the Name of the target.
    pub fn name(&self) -> String {
        self.id().string()
    }

    // Store returns any underlying store if set.
    pub fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|store| store as &dyn store::Store<event::Event>)
    }

    // IsActive - Return true if target is up and active
    pub fn is_active(&self) -> Result<bool> {
        self.init()?;
        self.check_active()
    }

    pub fn check_active(&self) -> Result<bool> {
        let client = self.client.lock().unwrap().clone().unwrap();
        if !client.is_connection_open() {
            return Err(store::StoreError::NotConnected.into());
        }
        Ok(true)
    }

    // send - sends an event to the mqtt.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let object_name = crate::pkg::url::query_unescape(&event_data.s3.object.key)?;
        let key = event_data.s3.bucket.name.clone() + "/" + &object_name;

        let data = serde_json::to_vec(&event::Log { event_name: event_data.event_name, key: key, records: vec![event_data] })?;

        let client = self.client.lock().unwrap().clone().unwrap();
        let qos = match self.args.qo_s {
            0 => rumqttc::QoS::AtMostOnce,
            1 => rumqttc::QoS::AtLeastOnce,
            _ => rumqttc::QoS::ExactlyOnce,
        };
        // token := Publish(...); token.WaitTimeout(reconnectInterval)
        // TODO(port): rumqttc publish() blocks until queued, not until acked; no per-token wait.
        match client.client.try_publish(self.args.topic.clone(), qos, false, data) {
            Ok(()) => Ok(()),
            Err(rumqttc::ClientError::TryRequest(_)) => Err(store::StoreError::NotConnected.into()),
            Err(error) => Err(error.into()),
        }
    }

    // SendFromStore - reads an event from store and sends it to MQTT.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()?;

        // Do not send if the connection is not active.
        self.check_active()?;

        let event_data = match self.store.as_ref().unwrap().get_value(&key) {
            Ok(value) => value,
            Err(error) => {
                // The last event key in a successful batch will be sent in the channel atmost once by the replayEvents()
                // Such events will not exist and wouldve been already been sent successfully.
                if crate::pkg::os::is_not_exist(&error) {
                    return Ok(());
                }
                return Err(error);
            }
        };

        self.send(event_data)?;

        // Delete the event from store.
        self.store.as_ref().unwrap().delete_key(&key)
    }

    // Save - saves the events to the store if queuestore is configured, which will
    // be replayed when the mqtt connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            state.put(event_data)?;
            return Ok(());
        }
        self.init()?;

        // Do not send if the connection is not active.
        self.check_active()?;

        self.send(event_data)
    }

    // Close - does nothing and available for interface compatibility.
    pub fn close(&self) -> Result<()> {
        if let Some(client) = self.client.lock().unwrap().as_ref() {
            client.disconnect(100);
        }
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_mqtt())
    }

    pub fn init_mqtt(&self) -> Result<()> {
        let (client, connection) = rumqttc::Client::new(mqtt_options(&self.args)?, 10);
        let connected = Arc::new(AtomicBool::new(false));
        spawn_connection_driver(connection, connected.clone());
        *self.client.lock().unwrap() = Some(Arc::new(MQTTClient { client, connected: connected.clone() }));

        wait_connected(&connected)?;

        let yes = self.check_active()?;
        if !yes {
            return Err(store::StoreError::NotConnected.into());
        }

        Ok(())
    }
}

// The rumqttc options for the broker of the target.
#[cfg(feature = "mqtt")]
fn mqtt_options(args: &MQTTArgs) -> Result<rumqttc::MqttOptions> {
    // Using hex here, to make sure we avoid 23
    // character limit on client_id according to
    // MQTT spec.
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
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
fn spawn_connection_driver(mut connection: rumqttc::Connection, connected: Arc<AtomicBool>) {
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
fn wait_connected(connected: &AtomicBool) -> Result<()> {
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

#[cfg(feature = "mqtt")]
impl store::Target for MQTTTarget {
    fn name(&self) -> String {
        MQTTTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        MQTTTarget::send_from_store(self, key)
    }
}
