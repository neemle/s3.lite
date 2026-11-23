use crate::internal::http as xhttp;
use s3lite_time::Timestamp;
use crate::internal::bucket::lifecycle::error::{
    XmlDecoder, XmlEncoder, XmlMarshaler, XmlName, XmlStartElement, XmlUnmarshaler, errorf,
    xml_marshal, xml_new_decoder, xml_start,
};
use crate::internal::bucket::lifecycle::rule::{DISABLED, Rule};
use anyhow::anyhow;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::Read;
use crate::internal::bucket::object::lock;
use crate::internal::bucket::replication;
use chrono::{TimeZone, Utc};
use crate::internal::bucket::lifecycle::lifecycle::action::Action;

/// TransitionComplete marks completed transition
pub const TRANSITION_COMPLETE: &str = "complete";

/// TransitionPending - transition is yet to be attempted
pub const TRANSITION_PENDING: &str = "pending";

//go:generate stringer -type Action $GOFILE

/// NoneAction means no action required after evaluating lifecycle rules
pub const NONE_ACTION: Action = Action(0);

/// DeleteAction means the object needs to be removed after evaluating lifecycle rules
pub const DELETE_ACTION: Action = Action(1);

/// DeleteVersionAction deletes a particular version
pub const DELETE_VERSION_ACTION: Action = Action(2);

/// TransitionAction transitions a particular object after evaluating lifecycle transition rules
pub const TRANSITION_ACTION: Action = Action(3);

/// TransitionVersionAction transitions a particular object version after evaluating lifecycle transition rules
pub const TRANSITION_VERSION_ACTION: Action = Action(4);

/// DeleteRestoredAction means the temporarily restored object needs to be removed after evaluating lifecycle rules
pub const DELETE_RESTORED_ACTION: Action = Action(5);

/// DeleteRestoredVersionAction deletes a particular version that was temporarily restored
pub const DELETE_RESTORED_VERSION_ACTION: Action = Action(6);

/// DeleteAllVersionsAction deletes all versions when an object expires
pub const DELETE_ALL_VERSIONS_ACTION: Action = Action(7);

/// DelMarkerDeleteAllVersionsAction deletes all versions when an object with delete marker as latest version expires
pub const DEL_MARKER_DELETE_ALL_VERSIONS_ACTION: Action = Action(8);

/// ActionCount must be the last action and shouldn't be used as a regular action.
pub const ACTION_COUNT: Action = Action(9);
