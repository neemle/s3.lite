//! The cloud tier backends (Azure Blob, GCS) over the `object_store` crate: one adapter holds the shared put / get / delete /
//! "in use" logic and the error translation, `warm_backend_azure` and `warm_backend_gcs` only build the store from the tier
//! configuration.
//!
//! Differences from the vendor SDK clients this replaces (none visible to the S3 API or to the tier journal):
//! * `InUse` lists the objects below `<prefix>/` (path segments) instead of the raw string prefix;
//! * the remote version id is whatever the store reports for the upload (Azure: the blob version id, GCS: none);
//! * the provider error codes (`ContainerNotFound`, GCS `reason`) are only used to tell a missing bucket from a missing
//!   object; other failures keep the provider text as the cause.
use futures::{StreamExt, TryStreamExt};
use object_store::path::Path as StorePath;
use object_store::{
    Attribute, AttributeValue, Attributes, GetOptions, GetRange, ObjectStore, ObjectStoreExt, PutMultipartOptions, PutOptions, PutPayload,
};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncRead, AsyncReadExt};







#[cfg(test)]
pub mod tests;
