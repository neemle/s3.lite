use s3lite_kernel::domain::kernel::objnames::SLASH_PATH_SEPARATOR;
use s3lite_types::cmd::{
    FileInfo, FileInfoOpts, FileInfoRequest, FileInfoVersions, ObjectInfo, XlMetaV2,
    XlMetaV2ShallowVersion, XlMetaV2VersionHeader, get_file_info, get_file_info_versions,
    is_indexed_meta_v2, is_xl2_v1_format, merge_xlv2_versions, meta_data_pool_get,
    meta_data_pool_put,
};
use s3lite_types::cmd::storage_errors::StorageError;
use s3lite_types::reloc::erasure::TIME_SENTINEL1970;
use crate::prelude::Result;
use std::sync::Arc;
use crate::cmd::support::bug_log_if;
use crate::host::MetacacheHost;
use s3lite_ctx::Ctx;
use crate::internal::bucket::versioning;
use s3lite_types::domain::types::typed_errors::RequestError;
use crate::domain::kernel::pathx;
use crate::pkg::console;
use futures::future::BoxFuture;
use tokio::sync::mpsc::{Receiver, Sender};
use crate::cmd::metacache_entries::meta_cache_entry::MetaCacheEntry;
use crate::cmd::metacache_entries::list_scope::ListScope;

// ObjectListing collects the objects and common prefixes of a delimiter listing of sorted entries.
pub(super) struct ObjectListing<'a> {
    pub(super) scope: &'a ListScope<'a>,
    pub(super) vcfg: Option<versioning::Versioning>,
    pub(super) prev_prefix: String,
    pub(super) objects: Vec<ObjectInfo>,
}

impl<'a> ObjectListing<'a> {
pub(super) async fn new(scope: &'a ListScope<'a>, capacity: usize) -> Self {
        let vcfg = scope.host.bucket_versioning(scope.bucket).await;
        ObjectListing { scope, vcfg, prev_prefix: String::new(), objects: Vec::with_capacity(capacity) }
    }

// rollUp rolls the entry up into its common prefix when the delimiter occurs after the listing prefix.
    // Returns whether the entry is an object that is still to be listed.
    pub(super) fn roll_up(&mut self, entry: &MetaCacheEntry) -> bool {
        let is_object = entry.is_object();
        if !is_object && !entry.is_dir() {
            return false;
        }
        let ListScope { bucket, prefix, delimiter, .. } = *self.scope;
        let trimmed = entry.name.strip_prefix(prefix).unwrap_or(&entry.name);
        let found = if delimiter.is_empty() { None } else { trimmed.find(delimiter) };
        let Some(index) = found else { return is_object };
        let index = prefix.len() + index + delimiter.len();
        let curr_prefix = entry.name[..index].to_string();
        if curr_prefix != self.prev_prefix {
            self.prev_prefix = curr_prefix.clone();
            let directory = ObjectInfo { is_dir: true, bucket: bucket.to_string(), name: curr_prefix, ..Default::default() };
            self.objects.push(directory);
        }
        false
    }

// pushObject lists one version of the object `name`.
    pub(super) fn push_object(&mut self, file_info: &FileInfo, name: &str) {
        let ListScope { host, bucket, .. } = *self.scope;
        let versioned = self.vcfg.as_ref().is_some_and(|config| config.versioned(name));
        self.objects.push(file_info.to_object_info(host.decrypter(), bucket, name, versioned));
    }
}
