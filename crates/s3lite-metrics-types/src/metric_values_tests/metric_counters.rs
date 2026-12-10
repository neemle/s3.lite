use super::*;

#[test]
fn counters_keep_their_sample_kind_and_omit_nonpositive_observations() {
    use crate::{MetricDescriptor, MetricType};

    let name = "requests";
    let descriptor = MetricDescriptor {
        name: name.into(),
        type_: MetricType::Counter,
        help: "Successful requests".to_string(),
        variable_labels: vec!["method".to_string()],
        ..Default::default()
    };
    let mut values = new_metric_values(HashMap::from([(name.into(), descriptor)]));
    values.set(name, 3.0, &["method", "GET"]);
    values.set(name, 0.0, &["method", "HEAD"]);
    values.set(name, -1.0, &["method", "PUT"]);
    let samples = values.to_prom_metrics("s3lite_http", &HashMap::from([("cluster".into(), "edge".into())]));

    assert_eq!(samples.len(), 1);
    let sample = &samples[0];
    assert_eq!(sample.name, "s3lite_http_requests");
    assert_eq!(sample.kind, s3lite_promkit::Kind::Counter);
    assert_eq!(sample.value, 3.0);
    assert_eq!(
        sample.labels,
        [
            ("method".to_string(), "GET".to_string()),
            ("cluster".to_string(), "edge".to_string())
        ]
    );
}
