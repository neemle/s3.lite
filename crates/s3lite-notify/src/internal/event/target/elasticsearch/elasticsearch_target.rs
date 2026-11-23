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
use crate::internal::event::target::elasticsearch::es_document::{check_server_version, document_id, new_client_v7};
use crate::internal::event::target::elasticsearch::elasticsearch_args::ElasticsearchArgs;
#[cfg(feature = "elasticsearch")]
use crate::internal::event::target::elasticsearch::es_client_v7::EsClientV7;

// ElasticsearchTarget - Elasticsearch target.
#[cfg(feature = "elasticsearch")]
pub struct ElasticsearchTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: ElasticsearchArgs,
    pub client: std::sync::Mutex<Option<Arc<EsClientV7>>>,
    pub store: Option<Arc<dyn store::Store<event::Event>>>,
    pub logger_once: logger::LogOnce,
    pub quit_ch: tokio_util::sync::CancellationToken,
}

#[cfg(feature = "elasticsearch")]
impl ElasticsearchTarget {
// ID - returns target ID.
    pub fn id(&self) -> event::TargetID {
        self.id.clone()
    }

// Name - returns the Name of the target.
    pub fn name(&self) -> String {
        self.id().string()
    }

// Store returns any underlying store if set.
    pub fn store(&self) -> Option<&dyn store::Store<event::Event>> {
        self.store.as_deref().map(|store| store as &dyn store::Store<event::Event>)
    }

// IsActive - Return true if target is up and active
    pub fn is_active(&self) -> Result<bool> {
        self.init().and_then(|()| self.check_active())
    }

pub fn check_active(&self) -> Result<bool> {
        let ctx = Duration::from_secs(5);

        self.check_and_init_client(ctx).and_then(|()| {
            let client = self.client.lock().unwrap().clone().unwrap();
            client.ping(ctx)
        })
    }

// Save - saves the events to the store if queuestore is configured, which will be replayed when the elasticsearch connection is active.
    pub fn save(&self, event_data: event::Event) -> Result<()> {
        if let Some(state) = &self.store {
            return state.put(event_data).map(|_key| ());
        }
        self.init().and_then(|()| self.check_and_init_client(Duration::from_secs(5))).and_then(|()| self.send(event_data).map_err(not_connected_if_down))
    }

// send - sends the event to the target.
    pub fn send(&self, event_data: event::Event) -> Result<()> {
        let ctx = Duration::from_secs(5);
        let client = self.client.lock().unwrap().clone().unwrap();

        EventFormat::parse(&self.args.format).and_then(|format| match format {
            EventFormat::Namespace => document_id(&event_data).and_then(|key_hash| {
                if event_data.event_name == event::OBJECT_REMOVED_DELETE {
                    return client.remove_entry(ctx, &self.args.index, &key_hash);
                }
                client.update_entry(ctx, &self.args.index, &key_hash, event_data)
            }),
            EventFormat::Access => client.add_entry(ctx, &self.args.index, event_data),
        })
    }

// SendFromStore - reads an event from store and sends it to Elasticsearch.
    pub fn send_from_store(&self, key: store::Key) -> Result<()> {
        self.init()
            .and_then(|()| self.check_and_init_client(Duration::from_secs(5)))
            .and_then(|()| deliver_stored(self.store.as_deref().unwrap(), &key, &|event_data| self.send(event_data).map_err(not_connected_if_down)))
    }

// Close - does nothing and available for interface compatibility.
    pub fn close(&self) -> Result<()> {
        let _ = self.quit_ch.cancel(); // close(target.quitCh)
        Ok(())
    }

pub(crate) fn check_and_init_client(&self, ctx: Ctx) -> Result<()> {
        if self.client.lock().unwrap().is_some() {
            return Ok(());
        }

        let client = new_client_v7(&self.args);

        // Check es version to confirm if it is supported.
        client.server_version(ctx).and_then(|version| check_server_version(&version)).map(|()| {
            let client = Arc::new(client);
            *self.client.lock().unwrap() = Some(client.clone());
            let _ = client.create_index(&self.args);
        })
    }

pub fn init(&self) -> Result<()> {
        self.init_once.execute(|| self.init_elasticsearch())
    }

pub(crate) fn init_elasticsearch(&self) -> Result<()> {
        self.check_and_init_client(Duration::from_secs(5)).inspect_err(|error| {
            if !s3lite_errkit::has(error, &store::StoreError::NotConnected) {
                (self.logger_once)(&s3lite_ctx::Ctx::background(), Some(error), &self.id().string(), &[]);
            }
        })
    }
}

#[cfg(feature = "elasticsearch")]
impl store::Target for ElasticsearchTarget {
    fn name(&self) -> String {
        ElasticsearchTarget::name(self)
    }
    fn send_from_store(&self, key: store::Key) -> Result<()> {
        ElasticsearchTarget::send_from_store(self, key)
    }
}
