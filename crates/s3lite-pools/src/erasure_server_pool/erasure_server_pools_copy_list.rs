use crate::prelude::*;
use crate::*;
use s3lite_ports::ports::locking::RWLocker;
use s3lite_ctx::Ctx;
use s3lite_kernel::domain::kernel::pathjoin::path_join;
use crate::erasure_server_pool::erasure_server_pools::ErasureServerPools;
use crate::erasure_server_pool::delete_marker::{exclusive_put_reader, max_keys_plus_one, rewrite_put_options, split_listing, truncate_to};

impl ErasureServerPools {
pub async fn copy_object(&self, ctx: &Ctx, spec: CopySpec<'_>) -> Result<ObjectInfo> {
        let mut ctx = ctx.clone();
        let CopySpec { src_bucket, src_object, dst_bucket, dst_object, src_info, src_opts, dst_opts } = spec;
        let mut dst_opts = dst_opts;
        check_copy_obj_args(&ctx, self.sys(), src_bucket, src_object)?;
        check_copy_obj_args(&ctx, self.sys(), dst_bucket, dst_object)?;

        let src_object = encode_dir_object(src_object);
        let dst_object = encode_dir_object(dst_object);

        let cp_src_dst_same = is_string_equal(&path_join(&[src_bucket, &src_object]), &path_join(&[dst_bucket, &dst_object]));

        // A caller that also locks the source takes both with lockObjects, before
        // it reads the source, and passes NoLock.
        let mut lock: Option<(Arc<dyn RWLocker>, LockContext)> = None;
        if !dst_opts.no_lock {
            let ns = self.new_object_ns_lock(dst_bucket, &dst_object);
            let lkctx = ns.get_lock(&ctx, &self.deps.operation_timeout).await?;
            ctx = lkctx.context();
            lock = Some((ns, lkctx)); // defer ns.Unlock(lkctx)
            dst_opts.no_lock = true;
        }

        let encoded = CopySpec { src_bucket, src_object: &src_object, dst_bucket, dst_object: &dst_object, src_info, src_opts, dst_opts };
        let res = self.copy_object_locked(&ctx, encoded, cp_src_dst_same).await;
        if let Some((ns, lkctx)) = lock {
            ns.unlock_exclusive(lkctx);
        }
        res
    }

// body of CopyObject after the (deferred) destination lock was taken
    pub async fn copy_object_locked(&self, ctx: &Ctx, spec: CopySpec<'_>, cp_src_dst_same: bool) -> Result<ObjectInfo> {
        let mut spec = spec;
        if spec.dst_opts.copy_plan.is_none() {
            let plan = self.prepare_copy_object(ctx, &spec).await?;
            spec.dst_opts.copy_plan = Some(Arc::new(plan));
        }
        let pool_idx = spec.dst_opts.copy_plan.as_ref().unwrap().pool_idx;

        if !self.single_pool() && cp_src_dst_same && spec.src_info.metadata_only && spec.dst_opts.replica_lock_reconcile && spec.src_opts.version_id == spec.dst_opts.version_id {
            return self.copy_object_reconciled(ctx, spec, pool_idx).await;
        }

        if !self.single_pool() {
            spec.dst_opts.replica_content_guard = Some(self.replica_content_guard());
        }
        let mut retire = false;
        if !self.single_pool() && (spec.dst_opts.replica_lock_reconcile || !spec.dst_opts.replication_request) {
            spec.dst_opts.replica_object_info = Some(method_value!(self.arc(), replica_object_info, (ctx, bucket, object, opts), (&ctx, &bucket, &object, opts)));
            if spec.dst_opts.replica_lock_reconcile && !spec.dst_opts.data_movement {
                retire = true; // deferred retireReplicaCopies on success
            }
        }

        let (dst_bucket, dst_object) = (spec.dst_bucket, spec.dst_object);
        let res = self.copy_object_tail(ctx, spec, cp_src_dst_same, pool_idx).await;
        if retire
            && let Ok(obj_info) = &res {
                self.retire_replica_copies(ctx, ObjectRef::new(dst_bucket, dst_object), pool_idx as usize, obj_info).await?;
            }
        res
    }

// A metadata-only copy of an object onto itself, which reconciles the Object Lock and tag revisions of all its copies.
    pub(super) async fn copy_object_reconciled(&self, ctx: &Ctx, spec: CopySpec<'_>, pool_idx: i32) -> Result<ObjectInfo> {
        let CopySpec { src_bucket, src_object, dst_bucket, dst_object, mut src_info, src_opts, mut dst_opts } = spec;
        let copies = self.metadata_pool_infos(ctx, dst_bucket, dst_object, dst_opts.clone()).await?;
        let stored = merged_pool_object_info(&copies);
        reconcile_stored_object_lock(&mut src_info.user_defined, stored_object_lock_state(&stored.user_defined));
        reconcile_stored_object_tags(&mut src_info.user_defined, &stored.user_tags, stored.user_defined.get(&tagging_timestamp_key()).cloned().unwrap_or_default());
        dst_opts.replica_object_info = Some(method_value!(self.arc(), replica_object_info, (ctx, bucket, object, opts), (&ctx, &bucket, &object, opts)));
        let copied = self.server_pools[pool_idx as usize].copy_object(CopySpec { src_bucket, src_object, dst_bucket, dst_object, src_info, src_opts, dst_opts }).await?;
        self.retire_replica_copies(ctx, ObjectRef::new(dst_bucket, dst_object), pool_idx as usize, &copied).await?;
        Ok(copied)
    }

pub async fn copy_object_tail(&self, _ctx: &Ctx, spec: CopySpec<'_>, cp_src_dst_same: bool, pool_idx: i32) -> Result<ObjectInfo> {
        let CopySpec { src_bucket, src_object, dst_bucket, dst_object, mut src_info, src_opts, dst_opts } = spec;
        let pool = &self.server_pools[pool_idx as usize];
        if cp_src_dst_same && !copy_rewrites_object_data(src_info.metadata_only && !src_info.legacy, &src_opts, &dst_opts) {
            // Version ID is set for the destination and source == destination version ID.
            let same_version = !dst_opts.version_id.is_empty() && src_opts.version_id == dst_opts.version_id;
            // Destination is not versioned and source version ID is empty
            // perform an in-place update.
            let in_place = !dst_opts.versioned && src_opts.version_id.is_empty();
            if same_version || in_place {
                return pool.copy_object(CopySpec { src_bucket, src_object, dst_bucket, dst_object, src_info, src_opts, dst_opts }).await;
            }
            // Destination is versioned, source is not destination version,
            // as a special case look for if the source object is not legacy
            // from older format, for older format we will rewrite them as
            // newer using PutObject() - this is an optimization to save space
            if dst_opts.versioned && src_opts.version_id != dst_opts.version_id && !src_info.legacy {
                // CopyObject optimization where we don't create an entire copy
                // of the content, instead we add a reference.
                src_info.version_only = true;
                return pool.copy_object(CopySpec { src_bucket, src_object, dst_bucket, dst_object, src_info, src_opts, dst_opts }).await;
            }
        }

        if src_info.put_obj_reader.is_none() {
            return Err(anyhow::Error::new(RequestError::InvalidArgument));
        }

        let put_opts = rewrite_put_options(&src_info, &dst_opts);
        let mut reader = exclusive_put_reader(&mut src_info);
        let data = Arc::get_mut(&mut reader).unwrap();
        pool.put_object(ObjectRef::new(dst_bucket, dst_object), data, put_opts).await
    }

pub(super) async fn version_list_options(&self, ctx: &Ctx, args: &ListVersionsArgs<'_>) -> ListPathOptions {
        let mut options = ListPathOptions {
            bucket: args.bucket.to_string(),
            prefix: args.prefix.to_string(),
            separator: args.delimiter.to_string(),
            limit: max_keys_plus_one(args.max_keys, !args.marker.is_empty()),
            marker: args.marker.to_string(),
            incl_deleted: true,
            ask_disks: self.deps.api_config.get_list_quorum(),
            versioned: true,
            host: Some(self.deps.metacache.host()),
            ..Default::default()
        };

        // Shortcut for APN/1.0 Veeam/1.0 Backup/10.0
        // It requests unique blocks with a specific prefix.
        // We skip scanning the parent directory for
        // more objects matching the prefix.
        if is_veeam_client(ctx) && args.prefix.ends_with(".blk") {
            options.base_dir = args.prefix.to_string();
            options.transient = true;
        }

        // set bucket metadata in opts
        options.set_bucket_meta(ctx).await;
        options
    }

pub async fn list_objects(&self, ctx: &Ctx, args: ListObjectsArgs<'_>) -> Result<ListObjectsInfo> {
        self.list_objects_generic(ctx, args, true).await
    }

pub async fn list_objects_v2(&self, ctx: &Ctx, args: ListObjectsV2Args<'_>) -> Result<ListObjectsV2Info> {
        let mut marker = args.continuation_token;
        if marker.is_empty() {
            marker = args.start_after;
        }

        let page = ListObjectsArgs { bucket: args.bucket, prefix: args.prefix, marker, delimiter: args.delimiter, max_keys: args.max_keys };
        let loi = self.list_objects_generic(ctx, page, false).await?;

        let list_objects_v2_info = ListObjectsV2Info {
            is_truncated: loi.is_truncated,
            continuation_token: args.continuation_token.to_string(),
            next_continuation_token: loi.next_marker.clone(),
            objects: loi.objects.clone(),
            prefixes: loi.prefixes,
            ..Default::default()
        };
        Ok(list_objects_v2_info)
    }

pub async fn list_object_versions(&self, ctx: &Ctx, args: ListVersionsArgs<'_>) -> Result<ListObjectVersionsInfo> {
        let bucket = args.bucket;
        if args.marker.is_empty() && !args.version_marker.is_empty() {
            return Err(NotImplemented::default().into());
        }

        let mut options = self.version_list_options(ctx, &args).await;

        let (mut merged, err) = self.engine().list_path(ctx, &mut options).await;
        let listed_all = err.is_none();
        if let Some(err) = err
            && !s3lite_errkit::is_stream_end(&err)
        {
            if !is_err_bucket_not_found(&err) {
                storage_log_once_if(ctx, Some(&err), &format!("erasure-list-objects-path-{bucket}"), &[]);
            }
            return Err(to_object_err(err, &[bucket]));
        }
        // defer merged.truncate(0) // Release when returning
        let res = if context_canceled(ctx) {
            Err(anyhow::Error::from(s3lite_ctx::CtxError::Canceled))
        } else {
            Ok(self.versions_page(&args, &options, &mut merged, listed_all).await)
        };
        merged.truncate(0);
        res
    }

// The page of a versions listing that the sorted entries make; listed_all tells that the listing did not end early.
    pub(super) async fn versions_page(&self, args: &ListVersionsArgs<'_>, options: &ListPathOptions, merged: &mut MetaCacheEntriesSorted, listed_all: bool) -> ListObjectVersionsInfo {
        let mut page = ListObjectVersionsInfo::default();
        if args.version_marker.is_empty() {
            let mut marker_options = ListPathOptions { marker: args.marker.to_string(), ..Default::default() };
            // If we are not looking for a specific version skip it.

            marker_options.parse_marker();
            merged.forward_past(&marker_options.marker);
        }
        let scope = ListScope { host: &*self.deps.metacache.host, bucket: args.bucket, prefix: args.prefix, delimiter: args.delimiter };
        let mut entries = merged.file_info_versions(&scope, args.version_marker).await;
        page.is_truncated = listed_all && !entries.is_empty();
        if truncate_to(&mut entries, args.max_keys) {
            page.is_truncated = true;
        }
        (page.objects, page.prefixes) = split_listing(args.delimiter, &entries);
        if page.is_truncated {
            let last = &entries[entries.len() - 1];
            page.next_marker = options.encode_marker(&last.name);
            page.next_version_id_marker = last.version_id.clone();
        }
        page
    }
}
