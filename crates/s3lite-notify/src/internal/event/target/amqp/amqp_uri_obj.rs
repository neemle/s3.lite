
/// The reference JSON form of an amqp091.URI (Scheme, Host, Port, Username, Password, Vhost, ...).
#[derive(serde::Deserialize, Default)]
#[serde(default)]
pub(super) struct AmqpUriObj {
    #[serde(rename = "Scheme")]
    pub(super) scheme: String,
    #[serde(rename = "Host")]
    pub(super) host: String,
    #[serde(rename = "Port")]
    pub(super) port: i64,
    #[serde(rename = "Username")]
    pub(super) username: String,
    #[serde(rename = "Password")]
    pub(super) password: String,
    #[serde(rename = "Vhost")]
    pub(super) vhost: String,
}
