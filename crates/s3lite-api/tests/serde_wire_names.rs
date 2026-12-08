//! The Rust field names of these types are free to change, the names on the wire are not: admin JSON keys,
//! the xl.json v1 key and the bootstrap peer system config (JSON and msgp). Each test pins the exact key of one field.
use s3lite_types::cmd::XlMetaV1Object;
use s3lite_api::cmd::ServerSystemConfig;
use s3lite_admin_types::{ClusterInfo, HealthInfo, OpenIDUserAccessKeys, ServerProperties, TierConfig, TierSrv};
use std::collections::HashMap;

fn json<T: serde::Serialize>(value: &T) -> serde_json::Value {
    serde_json::to_value(value).unwrap()
}

fn env() -> HashMap<String, String> {
    HashMap::from([("K".to_string(), "v".to_string())])
}

#[test]
fn server_properties_keeps_its_env_key() {
    let test_json = json(&ServerProperties { srv_env_vars: env(), ..Default::default() });
    assert_eq!(test_json["s3lite_env_vars"]["K"], "v");
    let back: ServerProperties = serde_json::from_value(test_json).unwrap();
    assert_eq!(back.srv_env_vars, env());
}

#[test]
fn cluster_info_keeps_its_version_key() {
    let test_json = json(&ClusterInfo { srv_version: "RELEASE.x".into(), ..Default::default() });
    assert_eq!(test_json["s3lite_version"], "RELEASE.x");
    let back: ClusterInfo = serde_json::from_value(test_json).unwrap();
    assert_eq!(back.srv_version, "RELEASE.x");
}

#[test]
fn health_info_keeps_its_server_section_key() {
    let test_json = json(&HealthInfo::default());
    assert!(test_json["s3lite"].is_object(), "{}", test_json);
    assert!(test_json.get("Srv").is_none() && test_json.get("srv").is_none());
}

#[test]
fn openid_access_keys_keep_their_key() {
    let test_json = json(&OpenIDUserAccessKeys { srv_access_key: "AK".into(), ..Default::default() });
    assert_eq!(test_json["s3liteAccessKey"], "AK");
    let back: OpenIDUserAccessKeys = serde_json::from_value(test_json).unwrap();
    assert_eq!(back.srv_access_key, "AK");
}

#[test]
fn tier_config_keeps_its_section_key() {
    let test_json = json(&TierConfig { srv: Some(TierSrv { bucket: "b".into(), ..Default::default() }), ..Default::default() });
    assert_eq!(test_json["S3lite"]["Bucket"], "b");
    let back: TierConfig = serde_json::from_value(test_json).unwrap();
    assert_eq!(back.srv.unwrap().bucket, "b");
}

#[test]
fn xl_json_v1_keeps_its_release_section_key() {
    let mut x = XlMetaV1Object::default();
    x.srv.release = "RELEASE.y".into();
    let test_json = json(&x);
    assert_eq!(test_json["s3lite"]["release"], "RELEASE.y");
    let back: XlMetaV1Object = serde_json::from_value(test_json).unwrap();
    assert_eq!(back.srv.release, "RELEASE.y");
}

#[test]
fn bootstrap_system_config_keeps_its_env_field_name() {
    let config = ServerSystemConfig { n_endpoints: 2, cmd_lines: vec!["c".into()], srv_env: env(), checksum: "x".into() };
    let test_json = json(&config);
    assert_eq!(test_json["S3liteEnv"]["K"], "v");
    assert!(test_json.get("SrvEnv").is_none());
    let packed = config.marshal_msg(Vec::new()).unwrap();
    assert!(packed.windows(9).any(|w| w == b"S3liteEnv"), "msgp field name");
    let mut back = ServerSystemConfig::default();
    assert!(back.unmarshal_msg(&packed).unwrap().is_empty());
    assert_eq!(back.srv_env, env());
}
