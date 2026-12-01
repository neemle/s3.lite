use crate::internal::event::target::format::EventFormat;
use crate::internal::event::target::outcome::{deliver_stored, not_connected_if_down};
use crate::prelude::Result;
use std::sync::Arc;
use std::time::Duration;
use crate::internal::{event, logger, once, store};
use crate::internal::event::target::elasticsearch::Ctx;
use crate::internal::event::target::elasticsearch::es_document::{check_server_version, document_id, new_client_v7};
use crate::internal::event::target::elasticsearch::ElasticsearchArgs;
#[cfg(feature = "elasticsearch")]
use crate::internal::event::target::elasticsearch::EsClientV7;
#[cfg(feature = "elasticsearch")]
use super::es_client_v7::SendRequest;

#[cfg(all(test, feature = "elasticsearch"))]
#[path = "elasticsearch_target_tests.rs"]
mod tests;

// ElasticsearchTarget - Elasticsearch target.
#[cfg(feature = "elasticsearch")]
pub struct ElasticsearchTarget {
    pub init_once: once::Init,

    pub id: event::TargetID,
    pub args: ElasticsearchArgs,
    pub client: std::sync::Mutex<Option<Arc<EsClientV7>>>,
    pub(super) sender: SendRequest,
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
        self.check_and_init_client(ctx)?;
        self.client_or_offline()?.ping(ctx)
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
        let client = self.client_or_offline()?;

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

    pub fn close(&self) -> Result<()> {
        self.quit_ch.cancel();
        self.client.lock().unwrap().take();
        Ok(())
    }

    fn require_open(&self) -> Result<()> {
        if self.quit_ch.is_cancelled() {
            return Err(store::StoreError::NotConnected.into());
        }
        Ok(())
    }

    fn client_or_offline(&self) -> Result<Arc<EsClientV7>> {
        let slot = self.client.lock().unwrap();
        self.require_open()?;
        slot.clone().ok_or_else(|| store::StoreError::NotConnected.into())
    }

pub(crate) fn check_and_init_client(&self, ctx: Ctx) -> Result<()> {
        let slot = self.client.lock().unwrap();
        self.require_open()?;
        if slot.is_some() {
            return Ok(());
        }
        drop(slot);

        let mut client = new_client_v7(&self.args);
        client.sender = self.sender.clone();

        // Check es version to confirm if it is supported.
        client.server_version(ctx).and_then(|version| check_server_version(&version)).and_then(|()| {
            let client = Arc::new(client);
            let mut slot = self.client.lock().unwrap();
            self.require_open()?;
            *slot = Some(client.clone());
            drop(slot);
            let _ = client.create_index(&self.args);
            Ok(())
        })
    }

    pub fn init(&self) -> Result<()> {
        self.require_open()?;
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
