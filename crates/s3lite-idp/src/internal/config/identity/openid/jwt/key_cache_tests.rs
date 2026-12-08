use super::{Config, LoginTokens, arn, base_claims, xnet};
use crate::internal::config::endpoint::tests::{reply, with_http};
use crate::internal::config::identity::openid::providercfg::ProviderCfg;
use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use serde_json::{Map, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
async fn each_provider_keeps_its_key_when_two_publish_the_same_key_id() {
    const KID: &str = "active-key";
    let _environment = super::tests::DurationEnvironment::without_override();
    let mut config = Config::default();
    let roles = [
        arn::new_iam_role_arn("reporting", "eu-west-1").unwrap(),
        arn::new_iam_role_arn("backup", "eu-west-1").unwrap(),
    ];
    let keys = [
        p256::ecdsa::SigningKey::from_slice(&[17; 32]).unwrap(),
        p256::ecdsa::SigningKey::from_slice(&[31; 32]).unwrap(),
    ];
    let endpoints = ["reporting.example", "backup.example"];
    let clients = ["reporting", "backup"];
    for (index, role) in roles.iter().enumerate() {
        let provider = ProviderCfg {
            client_id: clients[index].into(),
            jwks_url: xnet::parse_httpurl(&format!("https://{}/keys", endpoints[index])).unwrap(),
            ..Default::default()
        };
        config.arn_provider_cfgs_map.insert(role.clone(), Arc::new(provider));
    }
    let documents = keys.each_ref().map(|key| {
        let point = key.verifying_key().to_sec1_point(false);
        json!({"keys": [{
            "kid": KID,
            "kty": "EC",
            "crv": "P-256",
            "x": URL_SAFE_NO_PAD.encode(point.x().unwrap()),
            "y": URL_SAFE_NO_PAD.encode(point.y().unwrap()),
        }]}).to_string()
    });
    let lookups = Arc::new(AtomicUsize::new(0));
    let counted = lookups.clone();

    with_http(
        move |request| {
            assert_eq!(*request.method(), reqwest::Method::GET);
            assert_eq!(request.url().path(), "/keys");
            let provider = endpoints.iter().position(|host| Some(*host) == request.url().host_str()).unwrap();
            counted.fetch_add(1, Ordering::Relaxed);
            std::future::ready(Ok(reply(200, documents[provider].clone())))
        },
        async {
            for role in &roles {
                config.populate_public_key(role.clone()).await.unwrap();
            }
            let algorithm = base_claims::get_signing_method("ES256").unwrap();
            for (index, role) in roles.iter().enumerate() {
                let expires = s3lite_time::Timestamp::now().timestamp() + 600;
                let claims = json!({"sub": "employee", "aud": clients[index], "exp": expires});
                let mut token = base_claims::new_with_claims(algorithm.as_ref(), claims.as_object().unwrap());
                token.header.insert("kid".into(), json!(KID));
                let signer: Box<dyn std::any::Any + Send + Sync> =
                    Box::new(base_claims::EcdsaPrivateKey::P256(keys[index].clone()));
                let signed = token.signed_string(signer).unwrap();
                let mut received = Map::new();

                config.ensure_valid(role.clone(), LoginTokens { id_token: &signed, ..Default::default() }, &mut received).await.unwrap();

                assert_eq!(received["aud"], clients[index]);
                assert_eq!(received["sub"], "employee");
                assert_eq!(lookups.load(Ordering::Relaxed), 2, "a provider's cached key must survive the other provider's refresh");
            }
            assert!(config.pub_keys.get(KID).is_none(), "the cross-provider cache view must skip an ambiguous key ID");
        },
    ).await;
}
