use crate::internal::bucket::lifecycle::{Lifecycle, NONE_ACTION, ObjectOpts, expected_expiry_time};
use s3lite_time::Timestamp;

fn utc(text: &str) -> Timestamp {
    Timestamp(
        chrono::DateTime::parse_from_rfc3339(text)
            .unwrap()
            .with_timezone(&chrono::Utc),
    )
}

#[test]
fn a_lifecycle_age_beyond_the_calendar_does_not_panic_or_expire_an_object() {
    let xml = format!(
        "<LifecycleConfiguration><Rule><Status>Enabled</Status><Expiration><Days>{}</Days></Expiration></Rule></LifecycleConfiguration>",
        isize::MAX
    );
    let policy = Lifecycle::unmarshal_xml_bytes(xml.as_bytes()).unwrap();
    policy.ensure_valid(&Default::default()).unwrap();
    let object = ObjectOpts {
        name: "reports/monthly.csv".into(),
        mod_time: utc("2026-11-29T18:00:00Z"),
        is_latest: true,
        ..Default::default()
    };
    assert_eq!(policy.eval(&object, utc("2026-11-30T18:00:00Z"), 0).action, NONE_ACTION);
    assert_eq!(expected_expiry_time(object.mod_time, 0), object.mod_time);
    assert_eq!(expected_expiry_time(object.mod_time, 1), utc("2026-12-01T00:00:00Z"));
}
