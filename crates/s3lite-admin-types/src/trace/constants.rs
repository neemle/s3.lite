use s3lite_time::Timestamp;
use crate::prelude::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use crate::internal::pubsub::Maskable;
use crate::trace::trace_type::TraceType;

// TraceOS tracing (OS Calls)
pub const TRACE_OS: TraceType = TraceType(1 << 0);

// TraceStorage tracing (Network /storage calls)
pub const TRACE_STORAGE: TraceType = TraceType(1 << 1);

// TraceS3 provides tracing of S3 API calls
pub const TRACE_S3: TraceType = TraceType(1 << 2);

// TraceInternal tracing internal (.minio.sys/...) HTTP calls
pub const TRACE_INTERNAL: TraceType = TraceType(1 << 3);

// TraceScanner will trace scan operations.
pub const TRACE_SCANNER: TraceType = TraceType(1 << 4);

// TraceDecommission will trace decommission operations.
pub const TRACE_DECOMMISSION: TraceType = TraceType(1 << 5);

// TraceHealing will trace healing operations.
pub const TRACE_HEALING: TraceType = TraceType(1 << 6);

// TraceBatchReplication will trace batch replication operations.
pub const TRACE_BATCH_REPLICATION: TraceType = TraceType(1 << 7);

// TraceBatchKeyRotation will trace batch keyrotation operations.
pub const TRACE_BATCH_KEY_ROTATION: TraceType = TraceType(1 << 8);

// TraceBatchExpire will trace batch expiration operations.
pub const TRACE_BATCH_EXPIRE: TraceType = TraceType(1 << 9);

// TraceRebalance will trace rebalance operations
pub const TRACE_REBALANCE: TraceType = TraceType(1 << 10);

// TraceReplicationResync will trace replication resync operations.
pub const TRACE_REPLICATION_RESYNC: TraceType = TraceType(1 << 11);

// TraceBootstrap will trace bootstrap operations.
pub const TRACE_BOOTSTRAP: TraceType = TraceType(1 << 12);

// Bit 13 was TraceFTP (FTP access calls); the FTP server is gone, the bit stays reserved so the other bits keep their wire values.
// TraceILM will trace ILM operations.
pub const TRACE_ILM: TraceType = TraceType(1 << 14);

// TraceKMS will trace KMS operations.
pub const TRACE_KMS: TraceType = TraceType(1 << 15);

// traceMax is the first unused bit.
const TRACE_MAX: TraceType = TraceType(1 << 16);

// TraceBatch traces all batch operations.
pub const TRACE_BATCH: TraceType = TraceType(TRACE_BATCH_REPLICATION.0 | TRACE_BATCH_KEY_ROTATION.0 | TRACE_BATCH_EXPIRE.0);

// TraceAll contains all valid trace modes (including the reserved bit 13, as on the wire).
// This *may* change as new types are added.
pub const TRACE_ALL: TraceType = TraceType(TRACE_MAX.0 - 1);
