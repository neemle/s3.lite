use serde::{Deserialize, Serialize};

// anonymous struct `TLS` of Config
#[derive(Default, Clone, Serialize, Deserialize)]
pub struct ConfigTLS {
    #[serde(rename = "enable")]
    pub enable: bool,
    #[serde(skip)]
    pub root_c_as: Option<s3lite_tlskit::RootCertStore>,
    #[serde(rename = "skipVerify")]
    pub skip_verify: bool,
    #[serde(rename = "clientAuth")]
    pub client_auth: i32, // tls.ClientAuthType: carried by the config, a client does not use it
    #[serde(rename = "clientTLSCert")]
    pub client_tls_cert: String,
    #[serde(rename = "clientTLSKey")]
    pub client_tls_key: String,
}
