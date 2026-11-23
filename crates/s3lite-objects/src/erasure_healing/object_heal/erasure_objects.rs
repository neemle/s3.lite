use crate::prelude::*;
use crate::*;
use crate::ErasureObjects;
use crate::HEALING_METRIC_OBJECT;
use crate::admin_types;
use s3lite_ctx::Ctx;
use crate::erasure_healing::object_heal::heal_subject::HealSubject;
use crate::erasure_healing::object_heal::heal_trace::HealTrace;
use crate::erasure_healing::object_heal::object_heal::ObjectHeal;

impl ErasureObjects {
// Heals an object by re-writing corrupt/missing erasure blocks.
    pub async fn perform_heal_object(&self, ctx: &Ctx, object: ObjectRef<'_>, version_id: &str, options: admin_types::HealOpts) -> (admin_types::HealResultItem, Option<Error>) {
        // The deferred trace and audit run after the body.
        let trace = if self.deps.tele.trace.num_subscribers(admin_types::TRACE_HEALING) > 0 {
            Some(HealTrace::new(HEALING_METRIC_OBJECT, self.deps.clock.now(), object, Some(&options)))
        } else {
            None
        };

        let subject = HealSubject::new(self, object, version_id);
        let (result, err) = ObjectHeal::new(self, ctx, subject, &options).run().await;

        if let Some(trace) = trace {
            trace.publish(&self.deps, err.as_ref(), Some(&result));
        }
        self.audit_heal_object(ctx, &result, err.as_ref());
        (result, err)
    }
}
