use s3lite_service_core::cmd::HostPorts;
use s3lite_ports::ports::object::ObjectRef;
use crate::cmd::{
    TiersState, error_resp_to_object_error, new_get_object_reader,
};
use anyhow::{Result, anyhow};
use s3lite_ports::cmd::{ObjectOptions, RemoteVersionID, WarmBackendGetOpts};
use s3lite_types::reloc::readers::GetObjectReader;
use s3lite_types::cmd::{HTTPRangeSpec, ObjectInfo};
use s3lite_ctx::Ctx;
use crate::lowered::cmd_bucket_lifecycle_enqueue_transition_immediate::object_transition::audit_tier_actions;

// The read of a transitioned object from its tier.
pub struct TransitionedObjectRead<'a> {
    pub config: HostPorts<'static>,
    pub tiers: &'static TiersState,
    pub ctx: &'a Ctx,
    pub object: ObjectRef<'a>,
    pub range: Option<&'a HTTPRangeSpec>,
    pub headers: &'a ::http::HeaderMap,
    pub info: &'a ObjectInfo,
    pub options: ObjectOptions,
}

impl TransitionedObjectRead<'_> {
// getTransitionedObjectReader returns a reader from the transitioned tier.
    pub async fn open(self) -> Result<GetObjectReader> {
        let transitioned = &self.info.transitioned_object;
        let tier_client = self.tiers.tier_config_mgr.get_driver(self.ctx, &transitioned.tier).await
            .map_err(|error| anyhow!("transition storage class not configured: {error}"))?;

        let (mut reader_fn, offset, length) = new_get_object_reader(self.config, self.range.cloned(), self.info.clone(), &self.options, self.headers).await
            .map_err(|error| error_resp_to_object_error(error, &[self.object.bucket, self.object.object]))?;
        let mut get_options = WarmBackendGetOpts::default();

        // get correct offsets for object
        if offset >= 0 && length >= 0 {
            get_options.start_offset = offset;
            get_options.length = length;
        }

        let time_tier_action = audit_tier_actions(self.tiers, self.ctx, &transitioned.tier, length);
        let reader = tier_client.get_value(&transitioned.name, RemoteVersionID(transitioned.version_id.clone()), get_options).await?;
        // The tier reader is an AsyncRead that is closed by dropping it once reader_fn is done with it.
        let closer: Box<dyn FnOnce() + Send> = Box::new(move || {
            time_tier_action(None);
        });
        reader_fn(Box::new(reader), self.headers, vec![closer]).await
    }
}
