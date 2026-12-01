use super::*;
use crate::doubles_tests::{ScriptPolicy, ScriptedObjects, headers, request, request_with_policy};
use crate::s3::Adapter;
use http::Method;
use s3lite_types::cmd::ObjectInfo;
use s3s::dto::AccessControlPolicy;
use s3s::{S3, S3ErrorCode};

fn existing_object() -> ScriptedObjects {
    ScriptedObjects {
        object: Some(ObjectInfo::default()),
        ..Default::default()
    }
}

fn get_input() -> GetObjectAclInput {
    GetObjectAclInput {
        bucket: "bucket".into(),
        key: "key".into(),
        ..Default::default()
    }
}

#[tokio::test]
async fn object_acl_reports_a_canonical_owner_with_full_control() {
    let (request, objects) = request(
        "GetObjectAcl",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key?acl",
        headers(&[]),
        get_input(),
        existing_object(),
    );

    let output = Adapter.get_object_acl(request).await.unwrap().output;
    let grants = output.grants.unwrap();

    assert!(output.owner.is_some());
    assert_eq!(grants.len(), 1);
    assert_eq!(
        grants[0].permission.as_ref().unwrap().as_str(),
        Permission::FULL_CONTROL
    );
    assert_eq!(grants[0].grantee.as_ref().unwrap().type_.as_str(), Type::CANONICAL_USER);
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
}

#[tokio::test]
async fn object_acl_checks_bucket_policy_before_looking_up_the_object() {
    let policy = ScriptPolicy {
        allow: false,
        ..Default::default()
    };
    let calls = policy.calls.clone();
    let (request, objects) = request_with_policy(
        "GetObjectAcl",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key?acl",
        headers(&[]),
        get_input(),
        existing_object(),
        policy,
    );

    let error = Adapter.get_object_acl(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::AccessDenied);
    assert_eq!(
        *calls.lock(),
        [format!("is_allowed {} bucket", policy::GET_BUCKET_POLICY_ACTION)]
    );
    assert!(objects.asked().is_empty());
}

#[tokio::test]
async fn a_bucket_policy_allowance_does_not_make_a_missing_object_exist() {
    let (request, objects) = request(
        "GetObjectAcl",
        ("bucket", "key"),
        Method::GET,
        "/bucket/key?acl",
        headers(&[]),
        get_input(),
        ScriptedObjects::default(),
    );

    let error = Adapter.get_object_acl(request).await.unwrap_err();

    assert_eq!(error.code(), &S3ErrorCode::NoSuchKey);
    assert_eq!(objects.asked(), ["get_object_info bucket key"]);
}

#[tokio::test]
async fn writing_an_object_acl_checks_permission_before_disclosing_a_missing_key() {
    for (allow, wanted) in [(false, S3ErrorCode::AccessDenied), (true, S3ErrorCode::NoSuchKey)] {
        let (request, objects) = request_with_policy(
            "PutObjectAcl",
            ("bucket", "key"),
            Method::PUT,
            "/bucket/key?acl",
            headers(&[("x-amz-acl", "private")]),
            PutObjectAclInput { bucket: "bucket".into(), key: "key".into(), ..Default::default() },
            ScriptedObjects::default(),
            ScriptPolicy { allow, ..Default::default() },
        );

        let error = Adapter.put_object_acl(request).await.unwrap_err();

        assert_eq!(error.code(), &wanted);
        if allow {
            assert_eq!(objects.asked(), ["get_object_info bucket key"]);
        } else {
            assert!(objects.asked().is_empty());
        }
    }
}

async fn put(
    acl: Option<&str>,
    access_control_policy: Option<AccessControlPolicy>,
) -> S3Result<S3Response<PutObjectAclOutput>> {
    let input = PutObjectAclInput {
        bucket: "bucket".into(),
        key: "key".into(),
        acl: acl.map(|value| s3s::dto::ObjectCannedACL::from(value.to_owned())),
        access_control_policy,
        ..Default::default()
    };
    let mut request_headers = headers(&[]);
    if let Some(acl) = acl {
        request_headers = headers(&[("x-amz-acl", acl)]);
    }
    let (request, _) = request(
        "PutObjectAcl",
        ("bucket", "key"),
        Method::PUT,
        "/bucket/key?acl",
        request_headers,
        input,
        existing_object(),
    );
    Adapter.put_object_acl(request).await
}

#[tokio::test]
async fn canned_object_acl_accepts_private_and_refuses_public_read() {
    put(Some("private"), None).await.unwrap();
    assert_eq!(
        put(Some("public-read"), None).await.unwrap_err().code(),
        &S3ErrorCode::NotImplemented
    );
}

#[tokio::test]
async fn xml_object_acl_requires_a_full_control_grant() {
    let policy = |permission| AccessControlPolicy {
        grants: Some(vec![Grant {
            permission: Some(Permission::from_static(permission)),
            ..Default::default()
        }]),
        owner: None,
    };

    put(None, Some(policy(Permission::FULL_CONTROL))).await.unwrap();
    assert_eq!(
        put(None, Some(policy(Permission::READ))).await.unwrap_err().code(),
        &S3ErrorCode::NotImplemented
    );
    assert_eq!(put(None, None).await.unwrap_err().code(), &S3ErrorCode::MalformedXML);
}
