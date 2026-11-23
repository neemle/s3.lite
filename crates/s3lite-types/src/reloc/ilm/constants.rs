use crate::reloc::ilm::LcEventSrc;

// TransitionStatus status of transition
pub const TRANSITION_STATUS: &str = "transition-status";

// TransitionedObjectName name of transitioned object
pub const TRANSITIONED_OBJECT_NAME: &str = "transitioned-object";

// TransitionedVersionID is version of remote object
pub const TRANSITIONED_VERSION_ID: &str = "transitioned-versionID";

// TransitionTier name of transition storage class
pub const TRANSITION_TIER: &str = "transition-tier";

// SelectRestoreRequest specifies select request. This is the only valid value
pub const SELECT_RESTORE_REQUEST: &str = "SELECT";

pub static SELECT_PARAMS_XML_NAME: &str = "SelectParameters";

// Maximum 2MiB size per restore object request.
pub const MAX_RESTORE_OBJECT_REQUEST_SIZE: i64 = 2 << 20;

//nolint:staticcheck,revive // Underscores are used here to indicate where common prefix ends and the enumeration name begins
pub const LC_EVENT_SRC_NONE: LcEventSrc = LcEventSrc(0);

pub const LC_EVENT_SRC_HEAL: LcEventSrc = LcEventSrc(1);

pub const LC_EVENT_SRC_SCANNER: LcEventSrc = LcEventSrc(2);

pub const LC_EVENT_SRC_DECOM: LcEventSrc = LcEventSrc(3);

pub const LC_EVENT_SRC_REBAL: LcEventSrc = LcEventSrc(4);

pub const LC_EVENT_SRC_S3_HEAD_OBJECT: LcEventSrc = LcEventSrc(5);

pub const LC_EVENT_SRC_S3_GET_OBJECT: LcEventSrc = LcEventSrc(6);

pub const LC_EVENT_SRC_S3_LIST_OBJECTS: LcEventSrc = LcEventSrc(7);

pub const LC_EVENT_SRC_S3_PUT_OBJECT: LcEventSrc = LcEventSrc(8);

pub const LC_EVENT_SRC_S3_COPY_OBJECT: LcEventSrc = LcEventSrc(9);

pub const LC_EVENT_SRC_S3_COMPLETE_MULTIPART_UPLOAD: LcEventSrc = LcEventSrc(10);
