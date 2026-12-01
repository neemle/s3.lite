//! The probe request the webhook style plugins (AuthN, AuthZ, OPA) send to validate their endpoint.
#![warn(unused_must_use)]
use crate::prelude::Result;
use std::sync::Arc;
use crate::pkg::net as xnet;

/// What a plugin does with the response of its validation request (the product drops it, closing the body).
pub(crate) type ResponseHook = Arc<dyn Fn(reqwest::Response) + Send + Sync>;

pub(crate) async fn send_request(request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
    #[cfg(test)]
    if let Some(dispatch) = tests::dispatcher() {
        return dispatch(request.build()?).await;
    }

    request.send().await.map_err(Into::into)
}

#[cfg(test)]
#[path = "endpoint_tests.rs"]
pub(crate) mod tests;

/// A plugin endpoint to probe: where it is, the token it expects and how to reach it.
pub(crate) struct EndpointProbe<'a> {
    pub url: &'a xnet::URL,
    pub auth_token: &'a str,
    pub client: Option<&'a reqwest::Client>,
    pub response_hook: Option<&'a ResponseHook>,
}

impl EndpointProbe<'_> {
    /// POSTs an empty JSON body: any response, whatever its status, shows that the endpoint is there; the response
    /// goes to the hook. A connection failure is the error.
    pub(crate) async fn send(&self) -> Result<()> {
        let client = self.client.cloned().unwrap_or_default();
        let mut request = client.post(self.url.string()).body(Vec::<u8>::new()).header("Content-Type", "application/json");
        if !self.auth_token.is_empty() {
            request = request.header("Authorization", self.auth_token);
        }

        let response = send_request(request).await?;
        if let Some(hook) = self.response_hook {
            hook(response);
        }
        Ok(())
    }
}
