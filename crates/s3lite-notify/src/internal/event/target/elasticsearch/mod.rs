//! PORT OF go-src/internal/event/target/elasticsearch.go (584 lines)

#![warn(unused_must_use)]

mod ctx;
mod es_document;
mod constants;
mod elasticsearch_args;
mod elasticsearch_target;
mod es_client_v7;

pub(crate) use ctx::Ctx;
#[cfg(feature = "elasticsearch")]
pub use es_document::new_elasticsearch_target;
pub(crate) use es_document::new_client_v7;
pub(crate) use constants::{
    ELASTIC_FORMAT, ELASTIC_INDEX, ELASTIC_PASSWORD, ELASTIC_QUEUE_DIR, ELASTIC_QUEUE_LIMIT,
    ELASTIC_URL, ELASTIC_USERNAME, ENV_ELASTIC_ENABLE, ENV_ELASTIC_FORMAT, ENV_ELASTIC_INDEX,
    ENV_ELASTIC_PASSWORD, ENV_ELASTIC_QUEUE_DIR, ENV_ELASTIC_QUEUE_LIMIT, ENV_ELASTIC_URL,
    ENV_ELASTIC_USERNAME,
};
pub use constants::MAGIC_HIGHWAY_HASH256_KEY;
pub use elasticsearch_args::ElasticsearchArgs;
#[cfg(feature = "elasticsearch")]
pub use elasticsearch_target::ElasticsearchTarget;
#[cfg(feature = "elasticsearch")]
pub use es_client_v7::EsClientV7;

#[cfg(feature = "elasticsearch")]
use es_document::{es_block};
use es_document::{check_server_version, document_id};
use constants::{OLDEST_SUPPORTED_MAJOR_VERSION};
