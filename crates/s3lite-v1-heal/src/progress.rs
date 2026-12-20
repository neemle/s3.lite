//! The members of the progress record, by the names the record gives them.

use anyhow::Result;
use s3lite_msgp as msgp;
use s3lite_stored_model::{HealProgress, HealRecordError, StoredInstant};

const MEMBER_COUNT: u32 = 29;
const INSTANT_HEADER: [u8; 3] = [0xc7, 12, 5];

fn text(output: Vec<u8>, name: &str, value: &str) -> Vec<u8> {
    msgp::append_string(msgp::append_string(output, name), value)
}

fn count(output: Vec<u8>, name: &str, value: u64) -> Vec<u8> {
    msgp::append_uint64(msgp::append_string(output, name), value)
}

fn position(output: Vec<u8>, name: &str, value: i64) -> Vec<u8> {
    msgp::append_int(msgp::append_string(output, name), value)
}

fn instant(output: Vec<u8>, name: &str, value: StoredInstant) -> Vec<u8> {
    let mut output = msgp::append_string(output, name);
    output.extend_from_slice(&INSTANT_HEADER);
    output.extend_from_slice(&value.seconds.to_be_bytes());
    output.extend_from_slice(&value.nanos.to_be_bytes());
    output
}

fn names(output: Vec<u8>, name: &str, values: &[String]) -> Vec<u8> {
    let output = msgp::append_array_header(msgp::append_string(output, name), values.len() as u32);
    values
        .iter()
        .fold(output, |output, value| msgp::append_string(output, value))
}

fn flag(output: Vec<u8>, name: &str, value: bool) -> Vec<u8> {
    msgp::append_bool(msgp::append_string(output, name), value)
}

fn who_and_where(output: Vec<u8>, progress: &HealProgress) -> Vec<u8> {
    let output = text(output, "ID", &progress.drive_id);
    let output = position(output, "PoolIndex", progress.pool_index);
    let output = position(output, "SetIndex", progress.set_index);
    let output = position(output, "DiskIndex", progress.drive_index);
    let output = text(output, "Path", &progress.path);
    let output = text(output, "Endpoint", &progress.endpoint);
    let output = instant(output, "Started", progress.started);
    let output = instant(output, "LastUpdate", progress.last_update);
    let output = count(output, "ObjectsTotalCount", progress.objects_total_count);
    count(output, "ObjectsTotalSize", progress.objects_total_size)
}

fn done_so_far(output: Vec<u8>, progress: &HealProgress) -> Vec<u8> {
    let output = count(output, "ItemsHealed", progress.items_healed);
    let output = count(output, "ItemsFailed", progress.items_failed);
    let output = count(output, "BytesDone", progress.bytes_done);
    let output = count(output, "BytesFailed", progress.bytes_failed);
    let output = text(output, "Bucket", &progress.bucket);
    text(output, "Object", &progress.object)
}

fn from_bucket_start(output: Vec<u8>, progress: &HealProgress) -> Vec<u8> {
    let output = count(output, "ResumeItemsHealed", progress.resume_items_healed);
    let output = count(output, "ResumeItemsFailed", progress.resume_items_failed);
    let output = count(output, "ResumeItemsSkipped", progress.resume_items_skipped);
    let output = count(output, "ResumeBytesDone", progress.resume_bytes_done);
    let output = count(output, "ResumeBytesFailed", progress.resume_bytes_failed);
    count(output, "ResumeBytesSkipped", progress.resume_bytes_skipped)
}

fn what_is_left(output: Vec<u8>, progress: &HealProgress) -> Vec<u8> {
    let output = names(output, "QueuedBuckets", &progress.queued_buckets);
    let output = names(output, "HealedBuckets", &progress.healed_buckets);
    let output = text(output, "HealID", &progress.heal_id);
    let output = count(output, "ItemsSkipped", progress.items_skipped);
    let output = count(output, "BytesSkipped", progress.bytes_skipped);
    let output = count(output, "RetryAttempts", progress.retry_attempts);
    flag(output, "Finished", progress.finished)
}

pub(crate) fn encode(progress: &HealProgress) -> Vec<u8> {
    let output = msgp::append_map_header(Vec::new(), MEMBER_COUNT);
    let output = who_and_where(output, progress);
    let output = done_so_far(output, progress);
    let output = from_bucket_start(output, progress);
    what_is_left(output, progress)
}

fn text_member<'a>(progress: &'a mut HealProgress, name: &str) -> Option<&'a mut String> {
    Some(match name {
        "ID" => &mut progress.drive_id,
        "Path" => &mut progress.path,
        "Endpoint" => &mut progress.endpoint,
        "Bucket" => &mut progress.bucket,
        "Object" => &mut progress.object,
        "HealID" => &mut progress.heal_id,
        _ => return None,
    })
}

fn position_member<'a>(progress: &'a mut HealProgress, name: &str) -> Option<&'a mut i64> {
    Some(match name {
        "PoolIndex" => &mut progress.pool_index,
        "SetIndex" => &mut progress.set_index,
        "DiskIndex" => &mut progress.drive_index,
        _ => return None,
    })
}

fn count_member<'a>(progress: &'a mut HealProgress, name: &str) -> Option<&'a mut u64> {
    Some(match name {
        "ObjectsTotalCount" => &mut progress.objects_total_count,
        "ObjectsTotalSize" => &mut progress.objects_total_size,
        "ItemsHealed" => &mut progress.items_healed,
        "ItemsFailed" => &mut progress.items_failed,
        "ItemsSkipped" => &mut progress.items_skipped,
        "BytesDone" => &mut progress.bytes_done,
        "BytesFailed" => &mut progress.bytes_failed,
        "BytesSkipped" => &mut progress.bytes_skipped,
        "RetryAttempts" => &mut progress.retry_attempts,
        _ => return None,
    })
}

fn resume_member<'a>(progress: &'a mut HealProgress, name: &str) -> Option<&'a mut u64> {
    Some(match name {
        "ResumeItemsHealed" => &mut progress.resume_items_healed,
        "ResumeItemsFailed" => &mut progress.resume_items_failed,
        "ResumeItemsSkipped" => &mut progress.resume_items_skipped,
        "ResumeBytesDone" => &mut progress.resume_bytes_done,
        "ResumeBytesFailed" => &mut progress.resume_bytes_failed,
        "ResumeBytesSkipped" => &mut progress.resume_bytes_skipped,
        _ => return None,
    })
}

fn instant_member<'a>(progress: &'a mut HealProgress, name: &str) -> Option<&'a mut StoredInstant> {
    Some(match name {
        "Started" => &mut progress.started,
        "LastUpdate" => &mut progress.last_update,
        _ => return None,
    })
}

fn names_member<'a>(progress: &'a mut HealProgress, name: &str) -> Option<&'a mut Vec<String>> {
    Some(match name {
        "QueuedBuckets" => &mut progress.queued_buckets,
        "HealedBuckets" => &mut progress.healed_buckets,
        _ => return None,
    })
}

fn read_instant<'record>(bytes: &'record [u8], slot: &mut StoredInstant) -> Result<&'record [u8]> {
    let (time, rest) = msgp::read_wire_time_bytes(bytes)?;
    *slot = StoredInstant {
        seconds: time.0.timestamp(),
        nanos: time.0.timestamp_subsec_nanos(),
    };
    Ok(rest)
}

fn read_names<'record>(bytes: &'record [u8], slot: &mut Vec<String>) -> Result<&'record [u8]> {
    msgp::read_array_into(bytes, slot, |bytes, item| {
        msgp::read_value_into(bytes, item, msgp::read_string_bytes)
    })
}

/// The value of a member of one of the plain kinds; `None` when the name is not one of those.
fn read_plain<'record>(progress: &mut HealProgress, name: &str, bytes: &'record [u8]) -> Option<Result<&'record [u8]>> {
    if let Some(slot) = text_member(progress, name) {
        return Some(msgp::read_value_into(bytes, slot, msgp::read_string_bytes));
    }
    if let Some(slot) = position_member(progress, name) {
        return Some(msgp::read_value_into(bytes, slot, msgp::read_int_bytes));
    }
    if let Some(slot) = count_member(progress, name) {
        return Some(msgp::read_value_into(bytes, slot, msgp::read_uint64_bytes));
    }
    let slot = resume_member(progress, name)?;
    Some(msgp::read_value_into(bytes, slot, msgp::read_uint64_bytes))
}

/// The value of a member of one of the other kinds; `None` when the name is not one of those.
fn read_other<'record>(progress: &mut HealProgress, name: &str, bytes: &'record [u8]) -> Option<Result<&'record [u8]>> {
    if let Some(slot) = names_member(progress, name) {
        return Some(read_names(bytes, slot));
    }
    if let Some(slot) = instant_member(progress, name) {
        return Some(read_instant(bytes, slot));
    }
    (name == "Finished").then(|| msgp::read_value_into(bytes, &mut progress.finished, msgp::read_bool_bytes))
}

/// Reads the value of one member and returns what follows it. A member that is not known is passed over.
fn read_member<'record>(progress: &mut HealProgress, name: &str, bytes: &'record [u8]) -> Result<&'record [u8]> {
    match read_plain(progress, name, bytes).or_else(|| read_other(progress, name, bytes)) {
        Some(read) => msgp::wrap(read, &[name]),
        None => msgp::skip(bytes),
    }
}

/// Fills `into` as far as the record reads; members that do not occur keep what `into` holds.
pub(crate) fn decode(record: &[u8], into: &mut HealProgress) -> Result<(), HealRecordError> {
    read_members(record, into).map_err(|refused| HealRecordError::Unreadable(refused.to_string()))
}

fn read_members(record: &[u8], into: &mut HealProgress) -> Result<()> {
    let (members, mut rest) = msgp::read_map_header_bytes(record)?;
    for _ in 0..members {
        let (key, after_key) = msgp::read_map_key_zc(rest)?;
        rest = read_member(into, msgp::unsafe_string(key), after_key)?;
    }
    Ok(())
}
