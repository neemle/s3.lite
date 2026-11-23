use crate::pkg::net as xnet;
use s3lite_logger::internal::store::Store;
use crate::internal::event::target::format::EventFormat;
use crate::internal::event::target::mqtt::STORE_PREFIX;
use crate::internal::event::target::outcome::{deliver_stored, not_connected_if_down};
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use std::path::Path;
use base64::Engine;
use highway::HighwayHash;
use std::collections::HashMap;
use crate::internal::event::target::json_bytes;
use crate::internal::event::target::elasticsearch::ctx::Ctx;
#[cfg(feature = "elasticsearch")]
use crate::internal::event::target::elasticsearch::es_document::es_block;
use crate::internal::event::target::elasticsearch::elasticsearch_args::ElasticsearchArgs;

// ES Client definitions and methods

#[cfg(feature = "elasticsearch")]
pub struct EsClientV7 {
    // *elasticsearch7.Client
    pub http: reqwest::Client,
    pub base: String,
    pub username: String,
    pub password: String,
}

impl EsClientV7 {
pub(super) fn req(&self, method: reqwest::Method, path: &str, ctx: Ctx) -> reqwest::RequestBuilder {
        let mut request = self.http.request(method, format!("{}{}", self.base, path)).timeout(ctx);
        if self.username != "" {
            request = request.basic_auth(&self.username, Some(&self.password));
        }
        request
    }

// One request without a body; the answer whatever its status.
    fn call(&self, method: reqwest::Method, path: &str, ctx: Ctx) -> Result<reqwest::Response> {
        es_block(async { self.req(method, path, ctx).send().await }).map_err(Error::from)
    }

/// The version number the server reports in its info document.
    pub(crate) fn server_version(&self, ctx: Ctx) -> Result<String> {
        let Ok(response) = es_block(async { self.req(reqwest::Method::GET, "/", ctx).send().await }) else {
            return Err(store::StoreError::NotConnected.into());
        };

        let body: HashMap<String, serde_json::Value> = match es_block(response.json()) {
            Ok(parsed) => parsed,
            Err(error) => return Err(anyhow!("unable to get ES Server version - json parse error: {error}")),
        };

        let version = body.get("version").and_then(|version| version.get("number")).and_then(|number| number.as_str());
        version.map(str::to_string).ok_or_else(|| anyhow!("Unable to get ES Server Version - got INFO response: {body:?}"))
    }

// createIndex - creates the index if it does not exist.
    pub(crate) fn create_index(&self, args: &ElasticsearchArgs) -> Result<()> {
        self.call(reqwest::Method::GET, &format!("/_resolve/index/{}", args.index), Duration::from_secs(5))
            .and_then(|res| es_block(res.json::<HashMap<String, serde_json::Value>>()).map_err(|error| anyhow!("Error parsing response body: {error}")))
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

fn entry_exists(&self, ctx: Ctx, index: &str, key: &str) -> Result<bool> {
        self.call(reqwest::Method::HEAD, &format!("/{index}/_doc/{key}"), ctx).map(|res| res.status().as_u16() < 400)
    }

pub(crate) fn remove_entry(&self, ctx: Ctx, index: &str, key: &str) -> Result<()> {
        self.entry_exists(ctx, index, key).and_then(|exists| {
            if !exists {
                return Ok(());
            }
            self.call(reqwest::Method::DELETE, &format!("/{index}/_doc/{key}"), ctx).and_then(|res| {
                if res.status().as_u16() >= 400 { Err(anyhow!("Delete err: {}", res.status())) } else { Ok(()) }
            })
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
        let mut buffer = json_bytes(&serde_json::json!({ "Records": vec![event_data] }));
        buffer.push(b'\n'); // json.Encoder.Encode appends a newline
        es_block(async { self.req(method, path, ctx).header("Content-Type", "application/json").body(buffer).send().await })
            .map_err(Error::from)
            .and_then(|res| if res.status().as_u16() >= 400 { Err(anyhow!("{what} err: {}", res.status())) } else { Ok(()) })
    }
}
