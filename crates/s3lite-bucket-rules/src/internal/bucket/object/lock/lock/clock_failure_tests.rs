use crate::internal::bucket::lifecycle::{Lifecycle, ObjectOpts, new_evaluator};
use crate::internal::bucket::object::lock::{
    AMZ_OBJECT_LOCK_MODE, AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE, Config, ConfigRule, DefaultRetention, ENABLED,
    ObjectLockError, RET_COMPLIANCE, Retention, parse_object_lock_retention_headers, parse_object_retention,
};
use crate::prelude::Result;
use http::{HeaderMap, HeaderName, HeaderValue};
use s3lite_time::Timestamp;
use std::cell::Cell;
use std::collections::HashMap;
use std::io;

type Clock = fn() -> Result<Timestamp>;

thread_local! {
    pub(super) static CLOCK: Cell<Option<Clock>> = const { Cell::new(None) };
}

struct ClockReset(Option<Clock>);

impl Drop for ClockReset {
    fn drop(&mut self) {
        CLOCK.set(self.0);
    }
}

fn with_unavailable_clock(check: impl FnOnce()) {
    let _reset = ClockReset(CLOCK.replace(Some(|| Err(io::Error::from(io::ErrorKind::TimedOut).into()))));
    check();
}

#[test]
fn a_clock_timeout_preserves_existing_retention_after_its_recorded_expiry() {
    let retention = Retention {
        mode: RET_COMPLIANCE.clone(),
        validity: chrono::Duration::days(1),
        lock_enabled: true,
    };
    let created = Timestamp::from_unix(946_684_800, 0).unwrap();
    let object = ObjectOpts {
        user_defined: HashMap::from([
            (AMZ_OBJECT_LOCK_MODE.to_owned(), "COMPLIANCE".to_owned()),
            (
                AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.to_owned(),
                "2000-01-02T00:00:00Z".to_owned(),
            ),
        ]),
        ..Default::default()
    };

    with_unavailable_clock(|| {
        assert!(retention.retain(created));
        let evaluator = new_evaluator(Lifecycle::default()).with_lock_retention(Some(retention));
        assert!(evaluator.is_object_locked(&object));
    });
}

#[test]
fn a_clock_timeout_keeps_the_bucket_lock_mode_without_deriving_a_duration() {
    let config = Config {
        object_lock_enabled: ENABLED.to_owned(),
        rule: Some(ConfigRule {
            default_retention: DefaultRetention {
                mode: RET_COMPLIANCE.clone(),
                days: Some(14),
                years: None,
            },
        }),
        ..Default::default()
    };

    with_unavailable_clock(|| {
        let retention = config.to_retention();
        assert!(retention.lock_enabled);
        assert_eq!(retention.mode, *RET_COMPLIANCE);
        assert_eq!(retention.validity, chrono::Duration::zero());
    });
}

#[test]
fn a_clock_timeout_refuses_a_valid_retention_update() {
    let document = b"<Retention><Mode>COMPLIANCE</Mode>\
        <RetainUntilDate>2099-06-01T00:00:00Z</RetainUntilDate></Retention>";
    let headers = HeaderMap::from_iter([
        (
            HeaderName::from_bytes(AMZ_OBJECT_LOCK_MODE.as_bytes()).unwrap(),
            HeaderValue::from_static("COMPLIANCE"),
        ),
        (
            HeaderName::from_bytes(AMZ_OBJECT_LOCK_RETAIN_UNTIL_DATE.as_bytes()).unwrap(),
            HeaderValue::from_static("2099-06-01T00:00:00Z"),
        ),
    ]);
    let expected = Some(&ObjectLockError::PastObjectLockRetainDate);

    with_unavailable_clock(|| {
        let error = parse_object_retention(&mut document.as_slice()).unwrap_err();
        assert_eq!(error.downcast_ref::<ObjectLockError>(), expected);
        let error = parse_object_lock_retention_headers(&headers, false).unwrap_err();
        assert_eq!(error.downcast_ref::<ObjectLockError>(), expected);
    });
}
