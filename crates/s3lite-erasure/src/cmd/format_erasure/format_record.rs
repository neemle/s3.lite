//! `format.json` through the drive layout of the current on-disk format, and the engine's view of it.

use crate::cmd::format_erasure::{FormatErasureV3, FormatErasureV3Erasure};
use crate::prelude::Result;
use s3lite_ports::ports::layout::LayoutFormat;
use s3lite_stored_model::{DriveFormat, DriveId};
use s3lite_types::domain::types::format_meta::FormatMetaV1;
use s3lite_v1_layout::V1Layout;

fn in_memory(record: DriveFormat) -> FormatErasureV3 {
    let set = |members: Vec<DriveId>| members.into_iter().map(|id| id.0).collect();
    FormatErasureV3 {
        format_meta_v1: FormatMetaV1 { version: record.version, format: record.backend, id: record.deployment },
        erasure: FormatErasureV3Erasure {
            version: record.layout_version,
            this: record.this.0,
            sets: record.sets.into_iter().map(set).collect(),
            distribution_algo: record.distribution,
        },
        ..Default::default()
    }
}

/// Reads a `format.json` without judging it: [`super::check_format_erasure_value`] does that.
pub fn decode_format_erasure(record: &[u8]) -> Result<FormatErasureV3> {
    Ok(V1Layout::default().decode_format(record).map(in_memory)?)
}

/// The bytes of `format.json`; the drive info is not part of it.
pub fn encode_format_erasure(format: &FormatErasureV3) -> Vec<u8> {
    let set = |members: &Vec<String>| members.iter().cloned().map(DriveId).collect();
    V1Layout::default().encode_format(&DriveFormat {
        version: format.format_meta_v1.version.clone(),
        backend: format.format_meta_v1.format.clone(),
        deployment: format.format_meta_v1.id.clone(),
        layout_version: format.erasure.version.clone(),
        this: DriveId(format.erasure.this.clone()),
        sets: format.erasure.sets.iter().map(set).collect(),
        distribution: format.erasure.distribution_algo.clone(),
    })
}
