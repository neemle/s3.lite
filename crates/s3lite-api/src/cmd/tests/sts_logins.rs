//! The logins of the STS API that need an identity provider, on a server that has none: each answers what is missing.
use super::server::TestServer;

#[tokio::test(flavor = "multi_thread")]
async fn a_login_without_a_provider_is_refused_with_its_reason() {
    let server = TestServer::start("sts-logins").await;
    let mut seen = Vec::new();
    for (what, form) in [
        ("web identity", "Action=AssumeRoleWithWebIdentity&Version=2011-06-15&WebIdentityToken=a.b.c"),
        ("web identity without token", "Action=AssumeRoleWithWebIdentity&Version=2011-06-15"),
        ("client grants", "Action=AssumeRoleWithClientGrants&Version=2011-06-15&Token=a.b.c"),
        ("client grants without token", "Action=AssumeRoleWithClientGrants&Version=2011-06-15"),
        ("ldap", "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15&LDAPUsername=u&LDAPPassword=p"),
        ("ldap without user", "Action=AssumeRoleWithLDAPIdentity&Version=2011-06-15"),
        ("certificate", "Action=AssumeRoleWithCertificate&Version=2011-06-15"),
        ("custom token", "Action=AssumeRoleWithCustomToken&Version=2011-06-15&Token=t&RoleArn=arn:s3lite:iam:::role/x"),
        ("custom token without arn", "Action=AssumeRoleWithCustomToken&Version=2011-06-15&Token=t"),
    ] {
        let reply = server.send_unsigned_sts(form).await;
        seen.push((what, reply.status, reply.text().split("<Code>").nth(1).and_then(|rest| rest.split("</Code>").next()).unwrap_or("").to_string()));
    }
    let expected = [
        ("web identity", 400, "InvalidParameterValue"),
        ("web identity without token", 400, "InvalidParameterValue"),
        ("client grants", 400, "InvalidParameterValue"),
        ("client grants without token", 400, "InvalidParameterValue"),
        ("ldap", 500, "InternalError"),
        ("ldap without user", 400, "MissingParameter"),
        ("certificate", 400, "InvalidParameterValue"),
        ("custom token", 400, "InvalidParameterValue"),
        ("custom token without arn", 400, "InvalidParameterValue"),
    ];
    let expected: Vec<(&str, u16, String)> = expected.into_iter().map(|(what, status, code)| (what, status, code.to_string())).collect();
    assert_eq!(seen, expected);
}
