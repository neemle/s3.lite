//! The cloud tier adapter (`CloudTier`, shared by the Azure and GCS backends) against the in-memory object store and a store
//! that fails on demand: single request and multipart uploads, ranged reads, delete, the "in use" probe and the error translation.
use futures::StreamExt;
use object_store::path::Path as StorePath;
use object_store::{
    Attribute, GetOptions, ObjectStore, ObjectStoreExt, PutOptions, PutPayload,
};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncRead, AsyncReadExt};
use crate::cmd::{CHUNK, CloudTier, tier_client_options, tier_retry_config};
use object_store::ClientConfigKey;
use std::time::Duration;
use async_trait::async_trait;
use futures::stream::BoxStream;
use object_store::memory::InMemory;
use object_store::{CopyOptions, ListResult, MultipartUpload, ObjectMeta, PutMultipartOptions as MultipartOptions, PutResult};
use s3lite_types::cmd::{BucketNotFound, ObjectNotFound, PrefixAccessDenied};

mod warm_backend_transfers;
mod warm_backend_errors;
use warm_backend_transfers::{Failing, Fails, data, failing, faulty, reader};
