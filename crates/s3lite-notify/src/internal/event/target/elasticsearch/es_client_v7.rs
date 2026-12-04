use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::time::Duration;
use crate::internal::{event, store};
use std::collections::HashMap;
use std::sync::Arc;
use crate::internal::event::target::json_bytes;
use crate::internal::event::target::elasticsearch::Ctx;
#[cfg(feature = "elasticsearch")]
use crate::internal::event::target::elasticsearch::es_document::es_block;
use crate::internal::event::target::elasticsearch::ElasticsearchArgs;
use reqwest::{Method, StatusCode};

#[cfg(test)]
#[path = "es_delete_tests.rs"]
mod delete_tests;

// ES Client definitions and methods

#[cfg(feature = "elasticsearch")]
pub(super) trait HttpResponse {
    fn status(&self) -> StatusCode;
    fn json(self: Box<Self>) -> Result<HashMap<String, serde_json::Value>>;
}

#[cfg(feature = "elasticsearch")]
pub(super) type SendRequest = Arc<dyn Fn(reqwest::RequestBuilder) -> Result<Box<dyn HttpResponse>> + Send + Sync>;

#[cfg(feature = "elasticsearch")]
pub(super) fn send_request(request: reqwest::RequestBuilder) -> Result<Box<dyn HttpResponse>> {
    Ok(Box::new(es_block(request.send())?))
}

#[cfg(feature = "elasticsearch")]
impl HttpResponse for reqwest::Response {
    fn status(&self) -> StatusCode {
        reqwest::Response::status(self)
    }

    fn json(self: Box<Self>) -> Result<HashMap<String, serde_json::Value>> {
        es_block((*self).json()).map_err(Error::from)
    }
}

#[cfg(feature = "elasticsearch")]
pub struct EsClientV7 {
    // *elasticsearch7.Client
    pub http: reqwest::Client,
    pub base: String,
    pub username: String,
    pub password: String,
    pub(super) sender: SendRequest,
}

#[cfg(feature = "elasticsearch")]
impl EsClientV7 {
pub(super) fn req(&self, method: reqwest::Method, path: &str, ctx: Ctx) -> reqwest::RequestBuilder {
        let mut request = self.http.request(method, format!("{}{}", self.base, path)).timeout(ctx);
        if self.username != "" {
            request = request.basic_auth(&self.username, Some(&self.password));
        }
        request
    }

// One request without a body; the answer whatever its status.
    fn call(&self, method: reqwest::Method, path: &str, ctx: Ctx) -> Result<Box<dyn HttpResponse>> {
        (self.sender)(self.req(method, path, ctx))
    }

/// The version number the server reports in its info document.
    pub(crate) fn server_version(&self, ctx: Ctx) -> Result<String> {
        let Ok(response) = self.call(reqwest::Method::GET, "/", ctx) else {
            return Err(store::StoreError::NotConnected.into());
        };

        let body = match response.json() {
            Ok(parsed) => parsed,
            Err(error) => return Err(anyhow!("unable to get ES Server version - json parse error: {error}")),
        };

        let version = body.get("version").and_then(|version| version.get("number")).and_then(|number| number.as_str());
        version.map(str::to_string).ok_or_else(|| anyhow!("Unable to get ES Server Version - got INFO response: {body:?}"))
    }

// createIndex - creates the index if it does not exist.
    pub(crate) fn create_index(&self, args: &ElasticsearchArgs) -> Result<()> {
        self.call(reqwest::Method::GET, &format!("/_resolve/index/{}", args.index), Duration::from_secs(5))
            .and_then(|res| res.json().map_err(|error| anyhow!("Error parsing response body: {error}")))
            .and_then(|body| {
                let found = body.get("indices").and_then(|value| value.as_array()).is_some_and(|indices| {
                    indices.iter().any(|index| index.as_object().and_then(|name| name.get("name")).and_then(|n| n.as_str()) == Some(args.index.as_str()))
                });
                if found {
                    return Ok(());
                }
                self.call(reqwest::Method::PUT, &format!("/{}", args.index), Duration::from_secs(5)).and_then(|response| {
                    if response.status().is_success() { Ok(()) } else { Err(anyhow!("Create index err: {body:?}")) }
                })
            })
    }

pub(crate) fn ping(&self, ctx: Ctx) -> Result<bool> {
        self.call(reqwest::Method::HEAD, "/", ctx).map(|response| response.status().as_u16() < 400).map_err(|_| store::StoreError::NotConnected.into())
    }

    pub(crate) fn remove_entry(&self, ctx: Ctx, index: &str, key: &str) -> Result<()> {
        remove_document(&format!("/{index}/_doc/{key}"), |method, path| {
            self.call(method, path, ctx).map(|response| response.status())
        })
    }

pub(crate) fn update_entry(&self, ctx: Ctx, index: &str, key: &str, event_data: event::Event) -> Result<()> {
        self.store_document(reqwest::Method::PUT, &format!("/{index}/_doc/{key}"), ctx, event_data, "Update")
    }

pub(crate) fn add_entry(&self, ctx: Ctx, index: &str, event_data: event::Event) -> Result<()> {
        self.store_document(reqwest::Method::POST, &format!("/{index}/_doc"), ctx, event_data, "Add")
    }

// Sends the event as a document; `what` names the operation in the error of a refusal.
    fn store_document(&self, method: reqwest::Method, path: &str, ctx: Ctx, event_data: event::Event, what: &str) -> Result<()> {
        (self.sender)(self.document_request(method, path, ctx, event_data))
            .and_then(|res| if res.status().as_u16() >= 400 { Err(anyhow!("{what} err: {}", res.status())) } else { Ok(()) })
    }

    fn document_request(&self, method: Method, path: &str, ctx: Ctx, event_data: event::Event) -> reqwest::RequestBuilder {
        let mut buffer = json_bytes(&serde_json::json!({ "Records": vec![event_data] }));
        buffer.push(b'\n');
        self.req(method, path, ctx).header("Content-Type", "application/json").body(buffer)
    }
}

fn remove_document(path: &str, mut status: impl FnMut(Method, &str) -> Result<StatusCode>) -> Result<()> {
    remove_document_with(path, &mut status)
}

// One instance for every status probe, so the delete rules are measured and tested as one function.
fn remove_document_with(path: &str, status: &mut dyn FnMut(Method, &str) -> Result<StatusCode>) -> Result<()> {
    let check = status(Method::HEAD, path)?;
    if check == StatusCode::NOT_FOUND {
        return Ok(());
    }
    if check.as_u16() >= 400 {
        return Err(anyhow!("Unable to check Elasticsearch document before deletion ({check})"));
    }
    let response = status(Method::DELETE, path)?;
    if response != StatusCode::NOT_FOUND && response.as_u16() >= 400 {
        return Err(anyhow!("Delete err: {response}"));
    }
    Ok(())
}

#[cfg(all(test, feature = "elasticsearch"))]
#[path = "es_http_tests.rs"]
mod http_tests;
