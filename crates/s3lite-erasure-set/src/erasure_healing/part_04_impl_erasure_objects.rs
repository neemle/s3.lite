use s3lite_service_core::cmd::ErasureObjects;
use s3lite_service_core::cmd::Error;
use s3lite_types::cmd::FileInfo;
use crate::HealSubject;
use s3lite_kernel::domain::kernel::objnames::SLASH_SEPARATOR;
use s3lite_types::cmd::StorageError;
use s3lite_erasure::cmd::VersionSource;
use s3lite_kernel::domain::kernel::objnames::has_suffix;
use s3lite_service_core::cmd::is_all_not_found;
use s3lite_erasure::cmd::read_all_file_info;
use s3lite_types::cmd::to_object_err;
use s3lite_admin_types;
use s3lite_ctx::Ctx;
use crate::internal::logger;

impl ErasureObjects {
    // HealObject - heal the given object, automatically deletes the object if stale/corrupted if `remove` is true.
    pub async fn heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        let mut options = options;
        let heal_ctx = Self::heal_context(&self.deps.rt.deployment_id(), ctx, object, options.no_lock);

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
