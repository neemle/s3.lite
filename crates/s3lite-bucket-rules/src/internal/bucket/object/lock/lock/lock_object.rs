use s3lite_time::Timestamp;
use crate::internal::bucket::object::lock::lock::utc_now_ntp;
use anyhow::anyhow;
use crate::prelude::{Error, Result};
use std::io::Read;
use crate::internal::{amztime, logger};
use crate::domain::kernel::global_context::GLOBAL_CONTEXT;
use std::collections::HashMap;
use chrono::Utc;
use crate::internal::bucket::object::lock::lock::constants::{AMZ_OBJECT_LOCK_BYPASS_RET_GOVERNANCE, AMZ_OBJECT_LOCK_LEGAL_HOLD, AMZ_OBJECT_LOCK_MODE, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, LEGAL_HOLD_OFF, LEGAL_HOLD_ON, LOG_SUBSYS, MAX_OBJECT_LOCK_CONFIG_SIZE, MAX_OBJECT_RETENTION_SIZE, RET_COMPLIANCE, RET_GOVERNANCE};
use crate::internal::bucket::object::lock::lock::RetMode;
use crate::internal::bucket::object::lock::lock::LegalHoldStatus;
use crate::internal::bucket::object::lock::lock::Config;
use crate::internal::bucket::object::lock::lock::RetentionDate;
use crate::internal::bucket::object::lock::lock::ObjectLockError;
use crate::internal::bucket::object::lock::lock::ObjectRetention;
use crate::internal::bucket::object::lock::lock::ObjectLegalHold;

pub(crate) fn lock_log_if(err: Error) {
    // TODO(port): ctx dropped
    logger::log_if(&GLOBAL_CONTEXT, LOG_SUBSYS, &err, &[]);
}

pub fn parse_ret_mode(mode_str: &str) -> RetMode {
    let mut mode = RetMode::default();
    match mode_str.to_uppercase().as_str() {
        "GOVERNANCE" => {
            mode = RET_GOVERNANCE.clone();
        }
        "COMPLIANCE" => {
            mode = RET_COMPLIANCE.clone();
        }
        _ => {}
    }
    mode
}

pub fn parse_legal_hold_status(hold_str: &str) -> LegalHoldStatus {
    let mut state = LegalHoldStatus::default();
    match hold_str.to_uppercase().as_str() {
        "ON" => {
            state = LEGAL_HOLD_ON.clone();
        }
        "OFF" => {
            state = LEGAL_HOLD_OFF.clone();
        }
        _ => {}
    }
    state
}

pub(super) fn err_of(object_lock_error: &ObjectLockError) -> Error {
    anyhow::Error::new(*object_lock_error)
}

/// ParseObjectLockConfig parses ObjectLockConfig from xml
pub fn parse_object_lock_config(reader: &mut dyn std::io::Read) -> Result<Config> {
    let mut buffer = String::new();
    reader.take(MAX_OBJECT_LOCK_CONFIG_SIZE).read_to_string(&mut buffer)?;
    let mut config = Config::default();
    config.unmarshal_xml(&buffer)?;

    Ok(config)
}

pub(crate) fn is_empty_mode(mode: &RetMode) -> bool {
    mode.0.is_empty()
}

/// ParseObjectRetention constructs ObjectRetention struct from xml input the reference returns
/// (&ret, err) even on error; here the Err side carries only the error.
pub fn parse_object_retention(reader: &mut dyn std::io::Read) -> Result<ObjectRetention> {
    parse_object_retention_with_clock(reader, &utc_now_ntp)
}

pub(super) fn parse_object_retention_with_clock(
    reader: &mut dyn Read,
    clock: &dyn Fn() -> Result<Timestamp>,
) -> Result<ObjectRetention> {
    let mut buffer = String::new();
    reader.take(MAX_OBJECT_RETENTION_SIZE).read_to_string(&mut buffer)?;
    let ret: ObjectRetention = quick_xml::de::from_str(&buffer)?;
    if !ret.mode.0.is_empty() && !ret.mode.valid() {
        return Err(err_of(&ObjectLockError::UnknownWORMModeDirective));
    }

    if ret.mode.valid() && ret.retain_until_date.is_zero() {
        return Err(err_of(&ObjectLockError::MalformedXML));
    }

    if !ret.mode.valid() && !ret.retain_until_date.is_zero() {
        return Err(err_of(&ObjectLockError::MalformedXML));
    }

    let now = match clock() {
        Ok(now) => now,
        Err(error) => {
            lock_log_if(error);
            return Err(err_of(&ObjectLockError::PastObjectLockRetainDate));
        }
    };

    if !ret.retain_until_date.is_zero() && ret.retain_until_date.before(now) {
        return Err(err_of(&ObjectLockError::PastObjectLockRetainDate));
    }

    Ok(ret)
}

/// IsObjectLockRetentionRequested returns true if object lock retention headers are set.
pub fn is_object_lock_retention_requested(headers: &http::HeaderMap) -> bool {
    if headers.contains_key(AMZ_OBJECT_LOCK_MODE) {
        return true;
    }
    if headers.contains_key(AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE) {
        return true;
    }
    false
}

/// IsObjectLockLegalHoldRequested returns true if object lock legal hold header is set.
pub fn is_object_lock_legal_hold_requested(headers: &http::HeaderMap) -> bool {
    headers.contains_key(AMZ_OBJECT_LOCK_LEGAL_HOLD)
}

pub(super) fn hget(headers: &http::HeaderMap, key: &str) -> String {
    headers.get(key).and_then(|value| value.to_str().ok()).unwrap_or("").to_string()
}

/// IsObjectLockGovernanceBypassSet returns true if object lock governance bypass header is set.
pub fn is_object_lock_governance_bypass_set(headers: &http::HeaderMap) -> bool {
    hget(headers, AMZ_OBJECT_LOCK_BYPASS_RET_GOVERNANCE).eq_ignore_ascii_case("true")
}

/// IsObjectLockRequested returns true if legal hold or object lock retention headers are requested.
pub fn is_object_lock_requested(headers: &http::HeaderMap) -> bool {
    is_object_lock_legal_hold_requested(headers) || is_object_lock_retention_requested(headers)
}

/// ParseObjectLockRetentionHeaders parses http headers to extract retention mode and retention date
/// the reference returns (rmode, r, err); Rust returns Result<(rmode, r)>.
pub fn parse_object_lock_retention_headers(headers: &http::HeaderMap, allow_past_retain_date: bool) -> Result<(RetMode, RetentionDate)> {
    parse_object_lock_retention_headers_with_clock(headers, allow_past_retain_date, &utc_now_ntp)
}

pub(super) fn parse_object_lock_retention_headers_with_clock(
    headers: &http::HeaderMap,
    allow_past_retain_date: bool,
    clock: &dyn Fn() -> Result<Timestamp>,
) -> Result<(RetMode, RetentionDate)> {
    let ret_mode = hget(headers, AMZ_OBJECT_LOCK_MODE);
    let date_str = hget(headers, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE);
    if ret_mode.len() == 0 || date_str.len() == 0 {
        return Err(err_of(&ObjectLockError::ObjectLockInvalidHeaders));
    }

    let rmode = parse_ret_mode(&ret_mode);
    if !rmode.valid() {
        return Err(err_of(&ObjectLockError::UnknownWORMModeDirective));
    }

    // While AWS documentation mentions that the date specified
    // must be present in ISO 8601 format, in reality they allow
    // users to provide RFC 3339 compliant dates.
    let Ok(ret_date) = amztime::iso8601_parse(&date_str) else {
        return Err(err_of(&ObjectLockError::InvalidRetentionDate));
    };
    let now = match clock() {
        Ok(now) => now,
        Err(error) => {
            lock_log_if(error);
            return Err(err_of(&ObjectLockError::PastObjectLockRetainDate));
        }
    };

    if ret_date < now && !allow_past_retain_date {
        return Err(err_of(&ObjectLockError::PastObjectLockRetainDate));
    }

    Ok((rmode, RetentionDate { time: Some(ret_date) }))
}

pub(crate) fn lookup_meta_fold(metadata: &HashMap<String, String>, key: &str) -> (String, bool) {
    if let Some(value) = metadata.get(&key.to_lowercase()) {
        return (value.clone(), true);
    }
    if let Some(value) = metadata.get(key) {
        return (value.clone(), true);
    }
    for (k, value) in metadata.iter() {
        if k.eq_ignore_ascii_case(key) {
            return (value.clone(), true);
        }
    }
    (String::new(), false)
}

/// GetObjectRetentionMeta constructs ObjectRetention from metadata
pub fn get_object_retention_meta(metadata: &HashMap<String, String>) -> ObjectRetention {
    
    let mut retain_till = RetentionDate::default();

    let (mode_str, ok) = lookup_meta_fold(metadata, AMZ_OBJECT_LOCK_MODE);
    let mode: RetMode = if ok {
        parse_ret_mode(&mode_str)
    } else {
        return ObjectRetention::default();
    };

    let (till_str, ok) = lookup_meta_fold(metadata, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE);
    if ok
        && let Ok(until) = amztime::iso8601_parse(&till_str) {
            retain_till = RetentionDate { time: Some(Timestamp(until.with_timezone(&Utc))) };
        }
    ObjectRetention { xmlns: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(), mode: mode, retain_until_date: retain_till }
}

/// GetObjectLegalHoldMeta constructs ObjectLegalHold from metadata
pub fn get_object_legal_hold_meta(metadata: &HashMap<String, String>) -> ObjectLegalHold {
    let (hold_str, ok) = lookup_meta_fold(metadata, AMZ_OBJECT_LOCK_LEGAL_HOLD);
    if ok {
        return ObjectLegalHold { xmlns: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(), status: parse_legal_hold_status(&hold_str) };
    }
    ObjectLegalHold::default()
}

/// ParseObjectLockLegalHoldHeaders parses request headers to construct ObjectLegalHold
pub fn parse_object_lock_legal_hold_headers(headers: &http::HeaderMap) -> Result<ObjectLegalHold> {
    let mut lhold = ObjectLegalHold::default();
    if let Some(hold_status) = headers.get(AMZ_OBJECT_LOCK_LEGAL_HOLD) {
        let lh = parse_legal_hold_status(hold_status.to_str().unwrap_or(""));
        if !lh.valid() {
            return Err(err_of(&ObjectLockError::UnknownWORMModeDirective));
        }
        lhold = ObjectLegalHold { xmlns: "http://s3.amazonaws.com/doc/2006-03-01/".to_string(), status: lh };
    }
    Ok(lhold)
}

pub(crate) fn is_empty_status(status: &LegalHoldStatus) -> bool {
    status.0.is_empty()
}

/// The next start element of the document; `None` at its end.
pub(super) fn next_start_element<'a>(reader: &mut quick_xml::Reader<&'a [u8]>) -> Result<Option<quick_xml::events::BytesStart<'a>>> {
    loop {
        match reader.read_event()? {
            quick_xml::events::Event::Eof => return Ok(None),
            quick_xml::events::Event::Start(se) => return Ok(Some(se)),
            _ => {}
        }
    }
}

pub(super) fn check_legal_hold_root(name: &str) -> Result<()> {
    match name {
        "LegalHold" | "ObjectLockLegalHold" => Ok(()),
        _ => Err(anyhow!("expected element type <LegalHold>/<ObjectLockLegalHold> but have <{}>", name)),
    }
}

/// ParseObjectLegalHold decodes the XML into ObjectLegalHold
pub fn parse_object_legal_hold(reader: &mut dyn std::io::Read) -> Result<ObjectLegalHold> {
    let mut buffer = String::new();
    reader.take(MAX_OBJECT_LOCK_CONFIG_SIZE).read_to_string(&mut buffer)?;

    let mut hold = ObjectLegalHold::default();
    hold.unmarshal_xml(&buffer)?;

    if !hold.status.valid() {
        return Err(err_of(&ObjectLockError::MalformedXML));
    }
    Ok(hold)
}
