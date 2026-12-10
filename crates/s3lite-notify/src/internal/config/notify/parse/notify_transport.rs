use crate::internal::http::TlsConfig;

#[derive(Clone, Default)]
pub struct NotifyTransport {
    pub client: Option<reqwest::Client>,
    pub tls: TlsConfig,
}

impl From<Option<reqwest::Client>> for NotifyTransport {
    fn from(client: Option<reqwest::Client>) -> Self {
        Self { client, ..Default::default() }
    }
}
