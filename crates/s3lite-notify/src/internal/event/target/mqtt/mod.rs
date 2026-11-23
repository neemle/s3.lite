//! PORT OF go-src/internal/event/target/mqtt.go (308 lines)

#![warn(unused_must_use)]

mod constants;
mod mqtt_args;
mod mqtt_client;
mod mqtt_target;
mod mqtt_functions;

pub(crate) use constants::{
    ENV_MQTT_BROKER, ENV_MQTT_ENABLE, ENV_MQTT_KEEP_ALIVE_INTERVAL, ENV_MQTT_PASSWORD,
    ENV_MQTT_QO_S, ENV_MQTT_QUEUE_DIR, ENV_MQTT_QUEUE_LIMIT, ENV_MQTT_RECONNECT_INTERVAL,
    ENV_MQTT_TOPIC, ENV_MQTT_USERNAME, MQTT_BROKER, MQTT_KEEP_ALIVE_INTERVAL, MQTT_PASSWORD,
    MQTT_QO_S, MQTT_QUEUE_DIR, MQTT_QUEUE_LIMIT, MQTT_RECONNECT_INTERVAL, MQTT_TOPIC,
    MQTT_USERNAME, RECONNECT_INTERVAL,
};
pub use constants::STORE_PREFIX;
pub use mqtt_args::MQTTArgs;
#[cfg(feature = "mqtt")]
pub use mqtt_client::MQTTClient;
#[cfg(feature = "mqtt")]
pub use mqtt_target::MQTTTarget;
#[cfg(feature = "mqtt")]
pub use mqtt_functions::new_mqtt_target;

#[cfg(feature = "mqtt")]
use mqtt_functions::{mqtt_options, spawn_connection_driver, wait_connected};
