//! PORT OF go-src/cmd/tier-sweeper.go (155 lines)
#![allow(unused, dead_code, non_snake_case, non_camel_case_types, non_upper_case_globals)] #![warn(unused_must_use)]
use super::*;
use crate::prelude::*;
use s3lite_ctx::Ctx;

// Copyright (c) 2015-2021 MinIO, Inc.
//
// This file is part of the s3.lite object storage server
// (GNU AGPLv3, see original source header)

// "context"
// "internal/bucket/lifecycle"
use crate::internal::bucket::lifecycle;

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
pub struct objSweeper {
    pub Object: String,
    pub Bucket: String,
    pub VersionID: String, // version ID set by application, applies only to DeleteObject and DeleteObjects APIs
    pub Versioned: bool,
    pub Suspended: bool,
    pub TransitionStatus: String,
    pub TransitionTier: String,
    pub TransitionVersionID: String,
    pub RemoteObject: String,
}

// newObjSweeper returns an objSweeper for a given bucket and object.
// It initializes the versioning information using bucket name.
pub fn newObjSweeper(bucket: &str, object: &str) -> objSweeper {
    objSweeper {
        Object: object.to_string(),
        Bucket: bucket.to_string(),
        ..Default::default()
    }
}

impl objSweeper {
    // WithVersion sets the version ID from v
    pub fn WithVersion(&mut self, vid: &str) -> &mut objSweeper {
        self.VersionID = vid.to_string();
        self
    }

    // WithVersioning sets bucket versioning for sweeper.
    pub fn WithVersioning(&mut self, versioned: bool, suspended: bool) -> &mut objSweeper {
        self.Versioned = versioned;
        self.Suspended = suspended;
        self
    }

    // GetOpts returns ObjectOptions to fetch the object version that may be
    // overwritten or deleted depending on bucket versioning status.
    pub fn GetOpts(&self) -> ObjectOptions {
        let mut opts = ObjectOptions {
            VersionID: self.VersionID.clone(),
            Versioned: self.Versioned,
            VersionSuspended: self.Suspended,
            ..Default::default()
        };
        if self.Suspended && self.VersionID == "" {
            opts.VersionID = nullVersionID.to_string();
        }
        opts
    }

    // SetTransitionState sets ILM transition related information from given info.
    pub fn SetTransitionState(&mut self, info: TransitionedObject) {
        self.TransitionTier = info.Tier;
        self.TransitionStatus = info.Status;
        self.RemoteObject = info.Name;
        self.TransitionVersionID = info.VersionID;
    }

    // shouldRemoveRemoteObject determines if a transitioned object should be
    // removed from remote tier. If remote object is to be deleted, returns the
    // corresponding tier deletion journal entry and true. Otherwise returns empty
    // jentry value and false.
    pub fn shouldRemoveRemoteObject(&self) -> (jentry, bool) {
        if self.TransitionStatus != lifecycle::TransitionComplete {
            return (jentry::default(), false);
        }

        // 1. If bucket versioning is disabled, remove the remote object.
        // 2. If bucket versioning is suspended and
        //    a. version id is specified, remove its remote object.
        //    b. version id is not specified, remove null version's remote object if it exists.
        // 3. If bucket versioning is enabled and
        //    a. version id is specified, remove its remote object.
        //    b. version id is not specified, nothing to be done (a delete marker is added).
        let mut delTier = false;
        if !self.Versioned || self.Suspended {
            // 1, 2.a, 2.b
            delTier = true;
        } else if self.Versioned && self.VersionID != "" {
            // 3.a
            delTier = true;
        }
        if delTier {
            return (
                jentry {
                    Bucket: self.Bucket.clone(),
                    Object: self.Object.clone(),
                    RemoteObject: self.RemoteObject.clone(),
                    RemoteVersionID: self.TransitionVersionID.clone(),
                    TierName: self.TransitionTier.clone(),
                },
                true,
            );
        }
        (jentry::default(), false)
    }

    // Sweep removes the transitioned object if it's no longer referred to.
    pub fn Sweep(&self, ilm: &IlmState) {
        let (je, ok) = self.shouldRemoveRemoteObject();
        if ok {
            if let Some(es) = ilm.expiry_state.read().as_ref() {
                es.enqueueTierJournalEntry(je);
            }
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct jentry {
    pub Bucket: String,
    pub Object: String,
    pub RemoteObject: String,
    pub RemoteVersionID: String,
    pub TierName: String,
}

pub async fn deleteObjectFromRemoteTier(tiers: &TiersState, ctx: &Ctx, objName: &str, rvID: &str, tierName: &str) -> Result<()> {
    let w = tiers.tier_config_mgr.getDriver(ctx, tierName).await?;
    w.Remove(objName, remoteVersionID(rvID.to_string())).await
}
