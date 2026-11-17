//! PORT OF go-src/internal/event/target/mqtt.go (308 lines)
#![allow(unused, dead_code)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use crate::internal::event;
use crate::internal::logger;
use crate::internal::once;
use crate::internal::store;
use crate::pkg::net as xnet; // xnet "pkg/net"
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

// TODO(port): github.com/eclipse/paho.mqtt.golang -> `rumqttc` crate (sync Client + a connection-driver thread).

pub const reconnectInterval: Duration = Duration::from_secs(5);
pub const storePrefix: &str = "minio";

// MQTT input constants
pub const MqttBroker: &str = "broker";
pub const MqttTopic: &str = "topic";
pub const MqttQoS: &str = "qos";
pub const MqttUsername: &str = "username";
pub const MqttPassword: &str = "password";
pub const MqttReconnectInterval: &str = "reconnect_interval";
pub const MqttKeepAliveInterval: &str = "keep_alive_interval";
pub const MqttQueueDir: &str = "queue_dir";
pub const MqttQueueLimit: &str = "queue_limit";

pub const EnvMQTTEnable: &str = "S3LITE_NOTIFY_MQTT_ENABLE";
pub const EnvMQTTBroker: &str = "S3LITE_NOTIFY_MQTT_BROKER";
pub const EnvMQTTTopic: &str = "S3LITE_NOTIFY_MQTT_TOPIC";
pub const EnvMQTTQoS: &str = "S3LITE_NOTIFY_MQTT_QOS";
pub const EnvMQTTUsername: &str = "S3LITE_NOTIFY_MQTT_USERNAME";
pub const EnvMQTTPassword: &str = "S3LITE_NOTIFY_MQTT_PASSWORD";
pub const EnvMQTTReconnectInterval: &str = "S3LITE_NOTIFY_MQTT_RECONNECT_INTERVAL";
pub const EnvMQTTKeepAliveInterval: &str = "S3LITE_NOTIFY_MQTT_KEEP_ALIVE_INTERVAL";
pub const EnvMQTTQueueDir: &str = "S3LITE_NOTIFY_MQTT_QUEUE_DIR";
pub const EnvMQTTQueueLimit: &str = "S3LITE_NOTIFY_MQTT_QUEUE_LIMIT";

// MQTTArgs - MQTT target arguments.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct MQTTArgs {
    #[serde(rename = "enable")]
    pub Enable: bool,
    #[serde(rename = "broker")]
    pub Broker: xnet::URL,
    #[serde(rename = "topic")]
    pub Topic: String,
    #[serde(rename = "qos")]
    pub QoS: u8,
    #[serde(rename = "username")]
    pub User: String,
    #[serde(rename = "password")]
    pub Password: String,
    #[serde(rename = "reconnectInterval", with = "s3lite_time::go_duration")]
    pub MaxReconnectInterval: Duration,
    #[serde(rename = "keepAliveInterval", with = "s3lite_time::go_duration")]
    pub KeepAlive: Duration,
    #[serde(skip)] // json:"-"
    pub RootCAs: Option<Vec<u8>>, // *x509.CertPool (PEM)
    #[serde(rename = "queueDir")]
    pub QueueDir: String,
    #[serde(rename = "queueLimit")]
    pub QueueLimit: u64,
}

impl MQTTArgs {
    // Validate MQTTArgs fields
    pub fn Validate(&self) -> Result<()> {
        if !self.Enable {
            return Ok(());
        }
        let u = xnet::ParseURL(&self.Broker.String())?;
        match u.Scheme.as_str() {
            "ws" | "wss" | "tcp" | "ssl" | "tls" | "tcps" => {}
            _ => {
                return Err(anyhow!("unknown protocol in broker address"));
            }
        }
        if self.QueueDir != "" {
            if !Path::new(&self.QueueDir).is_absolute() {
                return Err(anyhow!("queueDir path should be absolute"));
            }
            if self.QoS == 0 {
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
    pub fn IsConnectionOpen(&self) -> bool {
        self.connected.load(Ordering::SeqCst)
    }

    pub fn Disconnect(&self, quiesce: u32) {
        let _ = self.client.disconnect();
    }
}

// MQTTTarget - MQTT target.
#[cfg(feature = "mqtt")]
pub struct MQTTTarget {
    pub initOnce: once::Init,

    pub id: event::TargetID,
    pub args: MQTTArgs,
    pub client: std::sync::Mutex<Option<Arc<MQTTClient>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub quitCh: tokio_util::sync::CancellationToken,
    pub loggerOnce: logger::LogOnce,
}

#[cfg(feature = "mqtt")]
impl MQTTTarget {
    // ID - returns target ID.
    pub fn ID(&self) -> event::TargetID {
        self.id.clone()
    }

    // Name - returns the Name of the target.
    pub fn Name(&self) -> String {
        self.ID().String()
    }

    // Store returns any underlying store if set.
    pub fn Store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|s| s as &dyn store::Store<event::Event>)
    }

    // IsActive - Return true if target is up and active
    pub fn IsActive(&self) -> Result<bool> {
        self.init()?;
        self.isActive()
    }

    pub fn isActive(&self) -> Result<bool> {
        let client = self.client.lock().unwrap().clone().unwrap();
        if !client.IsConnectionOpen() {
            return Err(store::StoreError::NotConnected.into());
        }
        Ok(true)
    }

    // send - sends an event to the mqtt.
    pub fn send(&self, eventData: event::Event) -> Result<()> {
        let objectName = crate::pkg::url::QueryUnescape(&eventData.S3.Object.Key)?;
        let key = eventData.S3.Bucket.Name.clone() + "/" + &objectName;

        let data = serde_json::to_vec(&event::Log { EventName: eventData.EventName, Key: key, Records: vec![eventData] })?;

        let client = self.client.lock().unwrap().clone().unwrap();
        let qos = match self.args.QoS {
            0 => rumqttc::QoS::AtMostOnce,
            1 => rumqttc::QoS::AtLeastOnce,
            _ => rumqttc::QoS::ExactlyOnce,
        };
        // token := Publish(...); token.WaitTimeout(reconnectInterval)
        // TODO(port): rumqttc publish() blocks until queued, not until acked; no per-token wait.
        match client.client.try_publish(self.args.Topic.clone(), qos, false, data) {
            Ok(()) => Ok(()),
            Err(rumqttc::ClientError::TryRequest(_)) => Err(store::StoreError::NotConnected.into()),
            Err(e) => Err(e.into()),
        }
    }

    // SendFromStore - reads an event from store and sends it to MQTT.
    pub fn SendFromStore(&self, key: store::Key) -> Result<()> {
        self.init()?;

        // Do not send if the connection is not active.
        self.isActive()?;

        let eventData = match self.store.as_ref().unwrap().Get(&key) {
            Ok(v) => v,
            Err(err) => {
                // The last event key in a successful batch will be sent in the channel atmost once by the replayEvents()
                // Such events will not exist and wouldve been already been sent successfully.
                if crate::pkg::os::IsNotExist(&err) {
                    return Ok(());
                }
                return Err(err);
            }
        };

        self.send(eventData)?;

        // Delete the event from store.
        self.store.as_ref().unwrap().Del(&key)
    }

    // Save - saves the events to the store if queuestore is configured, which will
    // be replayed when the mqtt connection is active.
    pub fn Save(&self, eventData: event::Event) -> Result<()> {
        if let Some(st) = &self.store {
            st.Put(eventData)?;
            return Ok(());
        }
        self.init()?;

        // Do not send if the connection is not active.
        self.isActive()?;

        self.send(eventData)
    }

    // Close - does nothing and available for interface compatibility.
    pub fn Close(&self) -> Result<()> {
        if let Some(client) = self.client.lock().unwrap().as_ref() {
            client.Disconnect(100);
        }
        let _ = self.quitCh.cancel(); // close(target.quitCh)
        Ok(())
    }

    pub fn init(&self) -> Result<()> {
        self.initOnce.Do(|| self.initMQTT())
    }

    pub fn initMQTT(&self) -> Result<()> {
        let (client, connection) = rumqttc::Client::new(mqttOptions(&self.args)?, 10);
        let connected = Arc::new(AtomicBool::new(false));
        spawnConnectionDriver(connection, connected.clone());
        *self.client.lock().unwrap() = Some(Arc::new(MQTTClient { client, connected: connected.clone() }));

        waitConnected(&connected)?;

        let yes = self.isActive()?;
        if !yes {
            return Err(store::StoreError::NotConnected.into());
        }

        Ok(())
    }
}

// The rumqttc options for the broker of the target.
#[cfg(feature = "mqtt")]
fn mqttOptions(args: &MQTTArgs) -> Result<rumqttc::MqttOptions> {
    // Using hex here, to make sure we avoid 23
    // character limit on client_id according to
    // MQTT spec.
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_nanos();
    let clientID = format!("{nanos:x}");

    let broker = url::Url::parse(&args.Broker.String())?;
    let host = broker.host_str().unwrap_or("").to_string();
    let tls = matches!(broker.scheme(), "ssl" | "tls" | "tcps" | "wss");
    let port = broker.port().unwrap_or(if tls { 8883 } else { 1883 });
    let mut options = rumqttc::MqttOptions::new(clientID, host, port);
    options.set_clean_session(true);
    options.set_credentials(args.User.clone(), args.Password.clone());
    options.set_keep_alive(args.KeepAlive);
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
fn spawnConnectionDriver(mut connection: rumqttc::Connection, connected: Arc<AtomicBool>) {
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
fn waitConnected(connected: &AtomicBool) -> Result<()> {
    let start = std::time::Instant::now();
    while !connected.load(Ordering::SeqCst) {
        if start.elapsed() >= reconnectInterval {
            return Err(store::StoreError::NotConnected.into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

// NewMQTTTarget - creates new MQTT target.
#[cfg(feature = "mqtt")]
pub fn NewMQTTTarget(id: &str, args: MQTTArgs, loggerOnce: logger::LogOnce) -> Result<Arc<MQTTTarget>> {
    let mut args = args;
    if args.MaxReconnectInterval == Duration::ZERO {
        // Default interval
        // https://github.com/eclipse/paho.mqtt.golang/blob/master/options.go#L115
        args.MaxReconnectInterval = Duration::from_mins(10);
    }

    if args.KeepAlive == Duration::ZERO {
        args.KeepAlive = Duration::from_secs(10);
    }

    let mut queueStore: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.QueueDir != "" {
        let queueDir = Path::new(&args.QueueDir).join(format!("{}{}{}", storePrefix, "-mqtt-", id));
        let qs = store::NewQueueStore::<event::Event>(&queueDir.to_string_lossy(), args.QueueLimit, event::StoreExtension);
        if let Err(err) = qs.Open() {
            return Err(anyhow!("unable to initialize the queue store of MQTT `{id}`: {err}"));
        }
        queueStore = Some(Arc::new(qs));
    }

    let quitCh = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(MQTTTarget {
        initOnce: Default::default(),
        id: event::TargetID { ID: id.to_string(), Name: "mqtt".to_string() },
        args,
        client: std::sync::Mutex::new(None),
        store: queueStore,
        quitCh,
        loggerOnce,
    });

    if target.store.is_some() {
        store::StreamItems(target.store.clone().unwrap(), target.clone(), target.quitCh.clone(), target.loggerOnce.clone());
    }

    Ok(target)
}

#[cfg(feature = "mqtt")]
impl store::Target for MQTTTarget {
    fn Name(&self) -> String {
        MQTTTarget::Name(self)
    }
    fn SendFromStore(&self, key: store::Key) -> Result<()> {
        MQTTTarget::SendFromStore(self, key)
    }
}
