use crate::prelude::Result;
use crate::{AuthCtx, BatchJobPrincipal};
use serde::{Deserialize, Serialize};
use s3lite_time::Timestamp;
use s3lite_ctx::Ctx;
use crate::batch_authz::batch_job_submitter_ptr::BatchJobSubmitterPtr;
use crate::batch_authz::batch_authz_request::BatchAuthzRequest;

// Copyright (c) 2026 PGSTY
// SPDX-License-Identifier: AGPL-3.0-or-later




















// A batch job acts on objects long after the request that submitted it has
// gone. It therefore records who submitted it and acts only as that
// principal:
//
//   - StartBatchJob binds the authenticated credential to the job
//     (batchJobSubmitter). Nothing in the submitted definition names it.
//   - Every start of the job, and every object it touches, resolves the
//     binding against IAM again. A credential that is gone, disabled,
//     expired or revoked fails the job, and so does one whose secret,
//     session token or parent changed since submission; a reused access key
//     does not match the binding. Edits that leave the credential itself as
//     it was (a name, a description, a later expiry of an expiring
//     credential, the LDAP groups) keep the job: its policies, groups,
//     status and expiry are read again each time.
//   - Each action is evaluated with the submitter's policies and session
//     policy but without a request. A Deny that may apply and would need
//     request context the job does not have (source address, transport,
//     headers and so on) refuses the action instead of being skipped; an
//     Allow that would need it grants nothing to the job.
//
// A job without a binding was queued by an earlier release. It is never
// authorized, whoever submitted it, and has to be submitted again.

//go:generate msgp -file $GOFILE -unexported

// batchJobSubmitter is the server-assigned identity of the credential that
// submitted a batch job.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename = "batchJobSubmitter")]
pub struct BatchJobSubmitter {
    #[serde(rename = "v")]
    pub version: i64,
    #[serde(rename = "t")]
    pub type_: String,
    #[serde(rename = "ak")]
    pub access_key: String,
    // ParentUser is the parent of a derived credential.
    #[serde(rename = "pu")]
    pub parent_user: String,
    // UpdatedAt is the revision of the identity record at submission. It is
    // recorded for diagnosis only: an edit that keeps the credential, such as
    // a description, a later expiry or an LDAP group refresh, changes it and
    // must not end the job. RevokedBefore is the revocation boundary of the
    // record, which edits keep and a deletion advances, so a credential
    // created again under the access key does not match. Both are unset for
    // root.
    #[serde(rename = "ua")]
    pub updated_at: Timestamp,
    #[serde(rename = "rb")]
    pub revoked_before: Timestamp,
    // Binding is a keyed fingerprint of the credential itself, see
    // batchSubmitterBinding.
    #[serde(rename = "bd")]
    pub binding: Vec<u8>,
}

// The same methods for the other pointer shapes the reference call sites hold: *batchJobSubmitter
// held as a value, behind an Arc, or as an optional Arc (nil-able field).
impl BatchJobSubmitterPtr for BatchJobSubmitter {
    fn principal(&self, auth: AuthCtx<'static>, ctx: &Ctx) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<BatchJobPrincipal>> + Send + '_>> {
        let ctx = ctx.clone();
        let held = Some(self.clone());
        Box::pin(async move { held.principal(auth, &ctx).await })
    }
    fn authorize<'a>(&'a self, auth: AuthCtx<'static>, ctx: &'a Ctx, reqs: &'a [BatchAuthzRequest]) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
        let held = Some(self.clone());
        Box::pin(async move { held.authorize(auth, ctx, reqs).await })
    }
}
