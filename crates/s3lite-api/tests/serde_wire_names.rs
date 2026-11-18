//! The Rust field names of these types are free to change, the names on the wire are not: admin JSON keys,
//! the xl.json v1 key and the bootstrap peer system config (JSON and msgp). Each test pins the exact key of one field.
use s3lite_types::cmd::XlMetaV1Object;
use s3lite_api::cmd::ServerSystemConfig;
use s3lite_admin_types::{ClusterInfo, HealthInfo, OpenIDUserAccessKeys, ServerProperties, TierConfig, TierSrv};
use std::collections::HashMap;

fn json<T: serde::Serialize>(v: &T) -> serde_json::Value {
    serde_json::to_value(v).unwrap()
}

fn env() -> HashMap<String, String> {
    HashMap::from([("K".to_string(), "v".to_string())])
}

#[test]
fn server_properties_keeps_its_env_key() {
    let v = json(&ServerProperties { srv_env_vars: env(), ..Default::default() });
    assert_eq!(v["minio_env_vars"]["K"], "v");
    let back: ServerProperties = serde_json::from_value(v).unwrap();
    assert_eq!(back.srv_env_vars, env());
}

#[test]
fn cluster_info_keeps_its_version_key() {
    let v = json(&ClusterInfo { srv_version: "RELEASE.x".into(), ..Default::default() });
    assert_eq!(v["minio_version"], "RELEASE.x");
    let back: ClusterInfo = serde_json::from_value(v).unwrap();
    assert_eq!(back.srv_version, "RELEASE.x");
}

#[test]
fn health_info_keeps_its_server_section_key() {
    let v = json(&HealthInfo::default());
    assert!(v["minio"].is_object(), "{}", v);
    assert!(v.get("Srv").is_none() && v.get("srv").is_none());
}

#[test]
fn openid_access_keys_keep_their_key() {
    let v = json(&OpenIDUserAccessKeys { srv_access_key: "AK".into(), ..Default::default() });
    assert_eq!(v["minioAccessKey"], "AK");
    let back: OpenIDUserAccessKeys = serde_json::from_value(v).unwrap();
    assert_eq!(back.srv_access_key, "AK");
}

#[test]
fn tier_config_keeps_its_section_key() {
    let v = json(&TierConfig { srv: Some(TierSrv { bucket: "b".into(), ..Default::default() }), ..Default::default() });
    assert_eq!(v["MinIO"]["Bucket"], "b");
    let back: TierConfig = serde_json::from_value(v).unwrap();
    assert_eq!(back.srv.unwrap().bucket, "b");
}

#[test]
fn xl_json_v1_keeps_its_release_section_key() {
    let mut x = XlMetaV1Object::default();
    x.srv.release = "RELEASE.y".into();
    let v = json(&x);
    assert_eq!(v["minio"]["release"], "RELEASE.y");
    let back: XlMetaV1Object = serde_json::from_value(v).unwrap();
    assert_eq!(back.srv.release, "RELEASE.y");
}

#[test]
fn bootstrap_system_config_keeps_its_env_field_name() {
    let config = ServerSystemConfig { n_endpoints: 2, cmd_lines: vec!["c".into()], srv_env: env(), checksum: "x".into() };
    let v = json(&config);
    assert_eq!(v["MinioEnv"]["K"], "v");
    assert!(v.get("SrvEnv").is_none());
    let packed = config.marshal_msg(Vec::new()).unwrap();
    assert!(packed.windows(8).any(|w| w == b"MinioEnv"), "msgp field name");
    let mut back = ServerSystemConfig::default();
    assert!(back.unmarshal_msg(&packed).unwrap().is_empty());
    assert_eq!(back.srv_env, env());
}
