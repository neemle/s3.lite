use crate::{MetricName, metric_name_marshal_msg, metric_name_unmarshal_msg};

#[test]
fn a_metric_name_is_one_messagepack_string_and_leaves_the_next_field_unread() {
    let source: MetricName = "usage".into();
    let mut bytes = metric_name_marshal_msg(&source, vec![0x01]).unwrap();
    assert_eq!(bytes, b"\x01\xa5usage");
    bytes.push(0x02);

    let mut decoded: MetricName = "old".into();
    let remaining = metric_name_unmarshal_msg(&mut decoded, &bytes[1..]).unwrap();
    assert_eq!(decoded, source);
    assert_eq!(remaining, [0x02]);
}

#[test]
fn a_truncated_metric_name_is_refused() {
    let mut decoded = MetricName::default();
    let error = metric_name_unmarshal_msg(&mut decoded, b"\xa5use").unwrap_err();
    assert!(error.to_string().contains("MetricName"));
}
