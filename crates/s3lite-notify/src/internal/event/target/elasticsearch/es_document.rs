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
use crate::internal::event::target::elasticsearch::constants::{MAGIC_HIGHWAY_HASH256_KEY, OLDEST_SUPPORTED_MAJOR_VERSION};
use crate::internal::event::target::elasticsearch::elasticsearch_args::ElasticsearchArgs;
#[cfg(feature = "elasticsearch")]
use crate::internal::event::target::elasticsearch::elasticsearch_target::ElasticsearchTarget;
#[cfg(feature = "elasticsearch")]
use crate::internal::event::target::elasticsearch::es_client_v7::EsClientV7;

// Go blocking calls -> async reqwest; bridge with block_on.
#[cfg(feature = "elasticsearch")]
pub(super) fn es_block<F: std::future::Future>(f: F) -> F::Output {
    s3lite_rt::block_on(f)
}

/// Whether the version string the server reports (`7.17.3`) names a supported release.
pub(super) fn check_server_version(version: &str) -> Result<()> {
    let major: i64 = version.split('.').next().and_then(|major| major.parse().ok()).ok_or_else(|| anyhow!("bad ES version string: {version}"))?;
    if major < OLDEST_SUPPORTED_MAJOR_VERSION {
        return Err(anyhow!("Elasticsearch version '{version}' is not supported! Please use at least version {OLDEST_SUPPORTED_MAJOR_VERSION}.x."));
    }
    Ok(())
}

// NewElasticsearchTarget - creates new Elasticsearch target.
#[cfg(feature = "elasticsearch")]
pub fn new_elasticsearch_target(id: &str, args: ElasticsearchArgs, logger_once: logger::LogOnce) -> Result<Arc<ElasticsearchTarget>> {
    let mut queue_store: Option<Arc<dyn store::Store<event::Event>>> = None;
    if args.queue_dir != "" {
        let queue_dir = Path::new(&args.queue_dir).join(format!("{}{}{}", STORE_PREFIX, "-elasticsearch-", id));
        let qs = store::new_queue_store::<event::Event>(&queue_dir.to_string_lossy(), args.queue_limit, event::STORE_EXTENSION);
        if let Err(error) = qs.open() {
            return Err(anyhow!("unable to initialize the queue store of Elasticsearch `{id}`: {error}"));
        }
        queue_store = Some(Arc::new(qs));
    }

    let quit_ch = tokio_util::sync::CancellationToken::new();
    let target = Arc::new(ElasticsearchTarget {
        init_once: Default::default(),
        id: event::TargetID { id: id.to_string(), name: "elasticsearch".to_string() },
        args,
        client: std::sync::Mutex::new(None),
        store: queue_store,
        logger_once,
        quit_ch,
    });

    if target.store.is_some() {
        store::stream_items(target.store.clone().unwrap(), target.clone(), target.quit_ch.clone(), target.logger_once.clone());
    }

    Ok(target)
}

// The id of the ES document of an object event (namespace format): the hashed object key.
pub(super) fn document_id(event_data: &event::Event) -> Result<String> {
    crate::pkg::url::query_unescape(&event_data.s3.object.key).map(|object_name| document_hash(&(event_data.s3.bucket.name.clone() + "/" + &object_name)))
}

// The base64 of the highway hash of the object key.
fn document_hash(key: &str) -> String {
    // Calculate a hash of the key for the id of the ES document.
    // Id's are limited to 512 bytes in V7+, so we need to do this.
    // New will never return error since key is 256 bit
    let mut k = [0u64; 4];
    for i in 0..4 {
        k[i] = u64::from_le_bytes(MAGIC_HIGHWAY_HASH256_KEY[i * 8..i * 8 + 8].try_into().unwrap());
    }
    let hh = highway::HighwayHasher::new(highway::Key(k));
    let hash = hh.hash256(key.as_bytes()); // hh.Write(key); hh.Sum(nil)
    let mut hash_bytes: Vec<u8> = Vec::with_capacity(32);
    for w in hash.iter() {
        hash_bytes.extend_from_slice(&w.to_le_bytes());
    }
    base64::engine::general_purpose::URL_SAFE.encode(&hash_bytes)
}

pub(crate) fn new_client_v7(args: &ElasticsearchArgs) -> EsClientV7 {
    // Client options
    // Addresses: []string{args.URL.String()}, Transport: args.Transport, MaxRetries: 10
    // TODO(port): MaxRetries: 10 not mapped
    let http = match &args.transport {
        Some(client) => (**client).clone(),
        None => reqwest::Client::new(),
    };
    let mut elastic_config = EsClientV7 {
        http,
        base: args.url.string().trim_end_matches('/').to_string(),
        username: String::new(),
        password: String::new(),
    };
    // Set basic auth
    if args.username != "" && args.password != "" {
        elastic_config.username = args.username.clone();
        elastic_config.password = args.password.clone();
    }
    // Create a client
    elastic_config
}
