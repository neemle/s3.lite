//! Inherent impl blocks of `ObjectOptions` / `TransitionOptions` that sat in engine stems of the root crate. Rust only
//! allows inherent impls in the crate of the type, so they follow the type into this crate (pure predicates over the
//! options, no engine state).
#![warn(unused_must_use)]
use anyhow::anyhow;
use crate::cmd::object_api_interface::{ObjectOptions, TransitionOptions};
use crate::ports::object::ObjectLayer;
use s3lite_types::prelude::Result;
use s3lite_types::reloc::xl_consts::NULL_VERSION_ID;
use base64::Engine as _;
use s3lite_crypto::internal::crypto::Type as _;
use s3lite_hash::internal::hash::ReaderPtr as _;
use s3lite_logger::internal::logger::ReqInfoPtr as _;
use s3lite_logger::internal::store::Store as _;
use crate::internal::bucket::replication;
use s3lite_msgp as msgp;

impl ObjectOptions {
    // isVersionPurge distinguishes physical removal from marker creation and
    // replication-state updates. Call it again after metadata callbacks, which
    // can change an ordinary deletion into a pending purge update.
    pub fn is_version_purge(&self) -> bool {
        let object_options = self;
        if object_options.version_id == "" || object_options.version_id == NULL_VERSION_ID || object_options.delete_marker
            || object_options.delete_prefix || object_options.data_movement || object_options.incl_free_versions || object_options.expiration.expire
            || !object_options.transition.is_zero()
        {
            return false;
        }
        let _id = match uuid::Uuid::parse_str(&object_options.version_id) {
            Ok(id) if !id.is_nil() => id,
            _ => return false,
        };
        let purge = object_options.version_purge_status();
        if purge == *replication::VERSION_PURGE_COMPLETE {
            return true;
        }
        if !purge.empty() || object_options.delete_replication.version_purge_status_internal != "" {
            return false;
        }
        let status = object_options.delete_marker_replication_status();
        (status.empty() && object_options.delete_replication.replication_status_internal == "")
            || (status == *replication::REPLICA && object_options.replication_request.clone())
    }
}

impl TransitionOptions {
    // isZero is Go's `Transition == TransitionOptions{}`.
    pub fn is_zero(&self) -> bool {
        self.status.is_empty()
            && self.tier.is_empty()
            && self.e_tag.is_empty()
            && self.restore_request.is_none()
            && msgp::time_is_go_zero(&self.restore_expiry)
            && !self.expire_restored
            && self.attempt.is_none()
            && self.owner.is_none()
            && self.restore_date.is_empty()
    }
}

impl ObjectOptions {
    // deleteAllInvalid returns why opts cannot ask for a purge of all versions.
    // The purge is approved either as an ILM expiry or by a batch match, which
    // also authorizes the versions it deletes, and it only deletes: it never
    // creates a marker, addresses a single version, moves data or deletes a
    // prefix.
    pub fn delete_all_invalid(&self) -> Result<()> {
        let options = self;
        if !options.delete_all_versions {
            return Err(anyhow!("only a purge of all versions authorizes the versions it deletes"));
        } else if options.delete_prefix || options.delete_prefix_object {
            return Err(anyhow!("a purge of all versions is not a prefix delete"));
        } else if options.version_id != "" {
            return Err(anyhow!("a purge of all versions addresses no single version"));
        } else if options.data_movement {
            return Err(anyhow!("a purge of all versions moves no data"));
        } else if options.delete_marker || options.versioned || options.version_suspended {
            return Err(anyhow!("a purge of all versions creates no delete marker"));
        } else if options.replication_request || options.incl_free_versions || !options.transition.is_zero() ||
            options.check_precond_fn.is_some() || options.eval_metadata_fn.is_some() || options.eval_retention_bypass_fn.is_some() ||
            options.expiration.checked_all_pools {
            return Err(anyhow!("a purge of all versions takes no options of other deletes"));
        } else if options.expiration.expire == options.delete_all_latest.is_some() {
            return Err(anyhow!("a purge of all versions needs exactly one approval"));
        } else if options.delete_all_latest.is_some() != options.delete_all_authorize.is_some() {
            return Err(anyhow!("a batch purge of all versions, and only it, authorizes the versions it deletes"));
        }
        Ok(())
    }
}
