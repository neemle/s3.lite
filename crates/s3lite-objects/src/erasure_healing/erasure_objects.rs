use crate::prelude::*;
use crate::*;
use crate::AuditObjectOp;
use crate::ErasureObjects;
use crate::HealSubject;
use crate::prelude::Arc;
use crate::prelude::HashMap;
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::internal::logger;
use crate::erasure_healing::object_dangling::is_all_not_found;
use crate::erasure_healing::heal_entry_fn::HealEntryFn;
use crate::erasure_healing::heal_listing::HealListing;
use crate::erasure_healing::entry_healer::EntryHealer;

impl ErasureObjects {
// List a prefix or a single object versions and heal
    pub async fn list_and_heal(&self, ctx: &Ctx, listing: HealListing<'_>, heal_entry: HealEntryFn) -> Result<()> {
        let ctx = ctx.child();
        let cancel = ctx.clone();

        let (disks, _) = self.get_online_disks_with_healing(false).await;
        if disks.is_empty() {
            cancel.cancel();
            return Err(anyhow!("listAndHeal: No non-healing drives found"));
        }

        let path = base_dir_from_prefix(listing.prefix);
        let filter_prefix = if path == listing.prefix { String::new() } else { listing.prefix.strip_prefix(&path).unwrap_or(listing.prefix).trim_matches('/').to_string() };

        let healer = Arc::new(EntryHealer { heal_entry, cancel: cancel.clone(), bucket: listing.bucket.to_string(), prefix: listing.prefix.to_string(), recursive: listing.recursive, scan_mode: listing.scan_mode });
        let (agreed_healer, partial_healer) = (healer.clone(), healer);
        let options = ListPathRawOptions {
            disks,
            bucket: listing.bucket.to_string(),
            path,
            filter_prefix,
            recursive: listing.recursive,
            forward_to: String::new(),
            min_disks: 1,
            report_not_found: false,
            agreed: Some(Box::new(move |entry: MetaCacheEntry| agreed_healer.heal(entry))),
            partial: Some(Box::new(move |entries: &mut MetaCacheEntries, _: &[Option<Error>]| partial_healer.heal_partial(entries))),
            finished: None,
            ..Default::default()
        };

        let listed = list_path_raw(&ctx, options).await;
        cancel.cancel();
        // TODO(port): Go formats the options with %#v
        listed.map_err(|err| anyhow!("listPathRaw returned {}: opts({})", err, "listPathRawOptions"))
    }
}

impl ErasureObjects {
pub fn audit_heal_object(&self, ctx: &Ctx, result: &admin_types::HealResultItem, err: Option<&Error>) {
        if logger::audit_targets().is_empty() {
            return;
        }

        let mut options = AuditLogOptions {
            event: "HealObject".to_string(),
            bucket: result.bucket.clone(),
            object: decode_dir_object(&result.object),
            version_id: result.version_id.clone(),
            ..Default::default()
        };
        if let Some(err) = err {
            options.error = err.to_string();
        }

        let (before, after) = result.get_corrupted_counts();
        if before > 0 && before == after {
            options.error = format!("unable to heal {before} corrupted blocks on drives");
        }

        let (before, after) = result.get_missing_counts();
        if before > 0 && before == after {
            options.error = format!("unable to heal {before} missing blocks on drives");
        }

        options.tags = HashMap::new();
        options.tags.insert("healObject".to_string(), AuditObjectOp {
            name: options.object.clone(),
            pool: (self.pool_index + 1) as i32,
            set: (self.set_index + 1) as i32,
        }.string());

        audit_log_internal(self.deps.host, ctx, options);
    }
}

impl ErasureObjects {
// HealObject - heal the given object, automatically deletes the object if stale/corrupted if `remove` is true.
    pub async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        let mut options = options;
        let heal_ctx = Self::heal_context(&self.deps.node.deployment_id(), ctx, object, options.no_lock);

        // Healing directories handle it separately.
        if has_suffix(object.object, SLASH_SEPARATOR) {
            let (result, err) = self.heal_object_dir(&heal_ctx, object, &options).await;
            return (result, err.map(|err| to_object_err(err, &[object.bucket, object.object])));
        }

        // When versionID is empty, we read directly from the `null` versionID for healing.
        let version_id = if version_id.is_empty() { NULL_VERSION_ID } else { version_id };

        // Perform quick read without lock.
        // This allows to quickly check if all is ok or all are missing.
        let subject = HealSubject::new(self, object, version_id);
        let (_, errs) = read_all_file_info(&heal_ctx, &subject.disks, &VersionSource { origbucket: "", bucket: object.bucket, object: object.object, version_id, read_data: false, healing: false }).await;
        if is_all_not_found(&errs) {
            // Nothing to do, file is already gone.
            let result = self.default_heal_result(&subject, &FileInfo::default(), &errs);
            return (result, Some(to_object_err(subject.not_found_error(), &[object.bucket, object.object, version_id])));
        }

        // Heal the object.
        let (mut result, mut err) = self.perform_heal_object(&heal_ctx, object, version_id, options.clone()).await;
        if err.as_ref().is_some_and(|err| s3lite_errkit::has(err, &StorageError::FileCorrupt)) && options.scan_mode != admin_types::HEAL_DEEP_SCAN {
            // Instead of returning an error when a bitrot error is detected
            // during a normal heal scan, heal again with bitrot flag enabled.
            options.scan_mode = admin_types::HEAL_DEEP_SCAN;
            (result, err) = self.perform_heal_object(&heal_ctx, object, version_id, options.clone()).await;
        }
        (result, err.map(|err| to_object_err(err, &[object.bucket, object.object, version_id])))
    }

/// The context of a heal call that also carries information about the object and bucket.
    /// The top level handler might not have this information.
    fn heal_context(deployment_id: &str, ctx: &Ctx, object: ObjectRef<'_>, no_lock: bool) -> Ctx {
        let request_info = match logger::get_req_info(ctx) {
            Some(known) => logger::new_req_info(&logger::RequestOrigin { remote_host: &known.remote_host, user_agent: &known.user_agent, deployment_id: &known.deployment_id, request_id: &known.request_id, api: &known.api }, object.bucket, object.object),
            None => logger::new_req_info(&logger::RequestOrigin { deployment_id, api: "Heal", ..Default::default() }, object.bucket, object.object),
        };
        if no_lock {
            // The caller owns the namespace lock. Stop if that lock's context is
            // canceled instead of continuing metadata writes after losing it.
            return logger::set_req_info(ctx, request_info);
        }
        logger::set_req_info(&GLOBAL_CONTEXT, request_info)
    }
}
