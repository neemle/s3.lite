use serde::{Deserialize, Serialize};

// anonymous struct in the reference: TLS struct {...} `json:"tls"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct KafkaArgsTLS {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(skip)] // json:"-"
    pub root_c_as: Option<Vec<u8>>, // *x509.CertPool (PEM)
    #[serde(rename = "skipVerify")]
    pub skip_verify: bool,
    #[serde(rename = "clientAuth")]
    pub client_auth: i32, // tls.ClientAuthType
    #[serde(rename = "clientTLSCert")]
    pub client_tls_cert: String,
    #[serde(rename = "clientTLSKey")]
    pub client_tls_key: String,
}
