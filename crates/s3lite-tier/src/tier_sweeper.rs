//! PORT OF go-src/cmd/tier-sweeper.go (155 lines)
#![warn(unused_must_use)]
use s3lite_ilm::IlmSlots;
use s3lite_service_core::cmd::{BucketVersioningQueries, cfg, get_opts, ilm};
use s3lite_service_core::cmd::hub_ports::PoolDecommissionControl;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use base64::Engine as _;
use crate::ReqInfoPtr as _;
use crate::Store as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_ports::prelude::ReqInfoPtr as _;
use s3lite_ports::prelude::Store as _;
use s3lite_service_core::internal::logger::ReqInfoPtr as _;
use s3lite_service_core::prelude::Store as _;
use s3lite_types::prelude::ReqInfoPtr as _;
use s3lite_types::prelude::Store as _;
use s3lite_xl_storage::prelude::ReqInfoPtr as _;
use s3lite_xl_storage::prelude::Store as _;
use s3lite_service_core::cmd::Jentry;
use s3lite_ports::cmd::ObjectOptions;
use s3lite_types::cmd::TransitionedObject;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "context"
// "internal/bucket/lifecycle"
use s3lite_bucket_rules::internal::bucket::lifecycle;

// objSweeper determines if a transitioned object needs to be removed from the remote tier.
// A typical usage would be like,
// os := newObjSweeper(bucket, object)
// // Perform a ObjectLayer.GetObjectInfo to fetch object version information
// goiOpts := os.GetOpts()
// gerr := objAPI.GetObjectInfo(ctx, bucket, object, goiOpts)
//
//	if gerr == nil {
//	   os.SetTransitionState(goi)
//	}
//
// // After the overwriting object operation is complete.
//
//	if jentry, ok := os.ShouldRemoveRemoteObject(); ok {
//	    err := globalTierJournal.AddEntry(jentry)
//	    logger.LogIf(ctx, err)
//	}
#[derive(Debug, Clone, Default)]
pub struct ObjSweeper {
    pub object: String,
    pub bucket: String,
    pub version_id: String, // version ID set by application, applies only to DeleteObject and DeleteObjects APIs
    pub versioned: bool,
    pub suspended: bool,
    pub transition_status: String,
    pub transition_tier: String,
    pub transition_version_id: String,
    pub remote_object: String,
}

// newObjSweeper returns an objSweeper for a given bucket and object.
// It initializes the versioning information using bucket name.
pub fn new_obj_sweeper(bucket: &str, object: &str) -> ObjSweeper {
    ObjSweeper {
        object: object.to_string(),
        bucket: bucket.to_string(),
        ..Default::default()
    }
}

impl ObjSweeper {
    // WithVersion sets the version ID from v
    pub fn with_version(&mut self, vid: &str) -> &mut ObjSweeper {
        self.version_id = vid.to_string();
        self
    }

    // WithVersioning sets bucket versioning for sweeper.
    pub fn with_versioning(&mut self, versioned: bool, suspended: bool) -> &mut ObjSweeper {
        self.versioned = versioned;
        self.suspended = suspended;
        self
    }

    // GetOpts returns ObjectOptions to fetch the object version that may be
    // overwritten or deleted depending on bucket versioning status.
    pub fn get_opts(&self) -> ObjectOptions {
        let mut options = ObjectOptions {
            version_id: self.version_id.clone(),
            versioned: self.versioned,
            version_suspended: self.suspended,
            ..Default::default()
        };
        if self.suspended && self.version_id.is_empty() {
            options.version_id = NULL_VERSION_ID.to_string();
        }
        options
    }

    // SetTransitionState sets ILM transition related information from given info.
    pub fn set_transition_state(&mut self, info: TransitionedObject) {
        self.transition_tier = info.tier;
        self.transition_status = info.status;
        self.remote_object = info.name;
        self.transition_version_id = info.version_id;
    }

    // shouldRemoveRemoteObject determines if a transitioned object should be
    // removed from remote tier. If remote object is to be deleted, returns the
    // corresponding tier deletion journal entry and true. Otherwise returns empty
    // jentry value and false.
    pub(crate) fn should_remove_remote_object(&self) -> (Jentry, bool) {
        if self.transition_status != lifecycle::TRANSITION_COMPLETE {
            return (Jentry::default(), false);
        }

        // 1. If bucket versioning is disabled, remove the remote object.
        // 2. If bucket versioning is suspended and
        //    a. version id is specified, remove its remote object.
        //    b. version id is not specified, remove null version's remote object if it exists.
        // 3. If bucket versioning is enabled and
        //    a. version id is specified, remove its remote object.
        //    b. version id is not specified, nothing to be done (a delete marker is added).
        let mut del_tier = false;
        if !self.versioned || self.suspended {
            // 1, 2.a, 2.b
            del_tier = true;
        } else if self.versioned && !self.version_id.is_empty() {
            // 3.a
            del_tier = true;
        }
        if del_tier {
            return (
                Jentry {
                    bucket: self.bucket.clone(),
                    object: self.object.clone(),
                    remote_object: self.remote_object.clone(),
                    remote_version_id: self.transition_version_id.clone(),
                    tier_name: self.transition_tier.clone(),
                },
                true,
            );
        }
        (Jentry::default(), false)
    }

    // Sweep removes the transitioned object if it's no longer referred to.
    pub fn sweep(&self, ilm: &IlmState) {
        let (je, ok) = self.should_remove_remote_object();
        if ok
            && let Some(es) = ilm.expiry_state_now() {
                es.enqueue_tier_journal_entry(je);
            }
    }
}



#[cfg(test)]
mod tests;
