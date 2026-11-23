// Name tables of the Go policy package (v3.16.1), kept as plain source; tests/it/go_diff.rs compares them with the
// tables the Go program dumps (tests/fixtures/go_policy).
use crate::domain::policy::condition::kn;
use crate::domain::policy::condition::keyname::KeyName;
use std::sync::LazyLock;
use base64::Engine as _;
use std::fmt::Write as _;
pub(crate) const S3_TABLES_KMS_KEY_ARN: KeyName = kn("s3tables:KMSKeyArn");
pub(crate) const S3_TABLES_SSE_ALGORITHM: KeyName = kn("s3tables:SSEAlgorithm");
pub(crate) const S3_TABLES_NAMESPACE: KeyName = kn("s3tables:namespace");
pub const S3_TABLES_TABLE_NAME: KeyName = kn("s3tables:tableName");
pub(crate) const S3_TABLES_VIEW_NAME: KeyName = kn("s3tables:viewName");
pub(crate) const S3_TABLES_REGISTER_LOCATION: KeyName = kn("s3tables:registerLocation");
pub const S3_X_AMZ_COPY_SOURCE: KeyName = kn("s3:x-amz-copy-source");
pub const S3_X_AMZ_SERVER_SIDE_ENCRYPTION: KeyName = kn("s3:x-amz-server-side-encryption");
pub const S3_X_AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM: KeyName = kn("s3:x-amz-server-side-encryption-customer-algorithm");
pub const S3_X_AMZ_METADATA_DIRECTIVE: KeyName = kn("s3:x-amz-metadata-directive");
pub const S3_X_AMZ_CONTENT_SHA256: KeyName = kn("s3:x-amz-content-sha256");
pub(crate) const S3_X_AMZ_STORAGE_CLASS: KeyName = kn("s3:x-amz-storage-class");
pub const S3_X_AMZ_SERVER_SIDE_ENCRYPTION_AWS_KMS_KEY_ID: KeyName = kn("s3:x-amz-server-side-encryption-aws-kms-key-id");
pub(crate) const S3_LOCATION_CONSTRAINT: KeyName = kn("s3:LocationConstraint");
pub const S3_PREFIX: KeyName = kn("s3:prefix");
pub(crate) const S3_DELIMITER: KeyName = kn("s3:delimiter");
pub const S3_VERSION_ID: KeyName = kn("s3:versionid");
pub const S3_MAX_KEYS: KeyName = kn("s3:max-keys");
pub(crate) const S3_OBJECT_LOCK_REMAINING_RETENTION_DAYS: KeyName = kn("s3:object-lock-remaining-retention-days");
pub const S3_OBJECT_LOCK_MODE: KeyName = kn("s3:object-lock-mode");
pub const S3_OBJECT_LOCK_RETAIN_UNTIL_DATE: KeyName = kn("s3:object-lock-retain-until-date");
pub const S3_OBJECT_LOCK_LEGAL_HOLD: KeyName = kn("s3:object-lock-legal-hold");
pub(crate) const AWS_REFERER: KeyName = kn("aws:Referer");
pub const AWS_SOURCE_IP: KeyName = kn("aws:SourceIp");
pub(crate) const AWS_USER_AGENT: KeyName = kn("aws:UserAgent");
pub const AWS_SECURE_TRANSPORT: KeyName = kn("aws:SecureTransport");
pub const AWS_CURRENT_TIME: KeyName = kn("aws:CurrentTime");
pub const AWS_EPOCH_TIME: KeyName = kn("aws:EpochTime");
pub const AWS_PRINCIPAL_TYPE: KeyName = kn("aws:principaltype");
pub const AWS_USER_ID: KeyName = kn("aws:userid");
pub const AWS_USERNAME: KeyName = kn("aws:username");
pub const AWS_GROUPS: KeyName = kn("aws:groups");
pub(crate) const S3_SIGNATURE_VERSION: KeyName = kn("s3:signatureversion");
pub(crate) const S3_SIGNATURE_AGE: KeyName = kn("s3:signatureAge");
pub(crate) const S3_AUTH_TYPE: KeyName = kn("s3:authType");
pub(crate) const S3_EXPRESS_SESSION_MODE: KeyName = kn("s3express:SessionMode");
pub const EXISTING_OBJECT_TAG: KeyName = kn("s3:ExistingObjectTag");
pub const REQUEST_OBJECT_TAG_KEYS: KeyName = kn("s3:RequestObjectTagKeys");
pub const REQUEST_OBJECT_TAG: KeyName = kn("s3:RequestObjectTag");
pub const JWT_SUB: KeyName = kn("jwt:sub");
pub(crate) const JWT_ISS: KeyName = kn("jwt:iss");
pub(crate) const JWT_AUD: KeyName = kn("jwt:aud");
pub(crate) const JWT_JTI: KeyName = kn("jwt:jti");
pub(crate) const JWT_UPN: KeyName = kn("jwt:upn");
pub(crate) const JWT_NAME: KeyName = kn("jwt:name");
pub(crate) const JWT_GROUPS: KeyName = kn("jwt:groups");
pub(crate) const JWT_GIVEN_NAME: KeyName = kn("jwt:given_name");
pub(crate) const JWT_FAMILY_NAME: KeyName = kn("jwt:family_name");
pub(crate) const JWT_MIDDLE_NAME: KeyName = kn("jwt:middle_name");
pub(crate) const JWT_NICK_NAME: KeyName = kn("jwt:nickname");
pub(crate) const JWT_PREF_USERNAME: KeyName = kn("jwt:preferred_username");
pub(crate) const JWT_PROFILE: KeyName = kn("jwt:profile");
pub(crate) const JWT_PICTURE: KeyName = kn("jwt:picture");
pub(crate) const JWT_WEBSITE: KeyName = kn("jwt:website");
pub(crate) const JWT_EMAIL: KeyName = kn("jwt:email");
pub(crate) const JWT_GENDER: KeyName = kn("jwt:gender");
pub(crate) const JWT_BIRTHDATE: KeyName = kn("jwt:birthdate");
pub(crate) const JWT_PHONE_NUMBER: KeyName = kn("jwt:phone_number");
pub(crate) const JWT_ADDRESS: KeyName = kn("jwt:address");
pub(crate) const JWT_SCOPE: KeyName = kn("jwt:scope");
pub const JWT_CLIENT_ID: KeyName = kn("jwt:client_id");
pub const LDAP_USER: KeyName = kn("ldap:user");
pub(crate) const LDAP_USERNAME: KeyName = kn("ldap:username");
pub(crate) const LDAP_GROUPS: KeyName = kn("ldap:groups");
pub const STS_DURATION_SECONDS: KeyName = kn("sts:DurationSeconds");
pub(crate) const SVC_DURATION_SECONDS: KeyName = kn("svc:DurationSeconds");

pub static JWT_KEYS: LazyLock<Vec<KeyName>> = LazyLock::new(|| {
    vec![
        JWT_SUB,
        JWT_ISS,
        JWT_AUD,
        JWT_JTI,
        JWT_NAME,
        JWT_UPN,
        JWT_GROUPS,
        JWT_GIVEN_NAME,
        JWT_FAMILY_NAME,
        JWT_MIDDLE_NAME,
        JWT_NICK_NAME,
        JWT_PREF_USERNAME,
        JWT_PROFILE,
        JWT_PICTURE,
        JWT_WEBSITE,
        JWT_EMAIL,
        JWT_GENDER,
        JWT_BIRTHDATE,
        JWT_PHONE_NUMBER,
        JWT_ADDRESS,
        JWT_SCOPE,
        JWT_CLIENT_ID,
    ]
});

pub static ALL_SUPPORTED_KEYS: LazyLock<Vec<KeyName>> = LazyLock::new(|| {
    vec![
        S3_SIGNATURE_VERSION,
        S3_AUTH_TYPE,
        S3_SIGNATURE_AGE,
        S3_X_AMZ_COPY_SOURCE,
        S3_X_AMZ_SERVER_SIDE_ENCRYPTION,
        S3_X_AMZ_SERVER_SIDE_ENCRYPTION_CUSTOMER_ALGORITHM,
        S3_X_AMZ_METADATA_DIRECTIVE,
        S3_X_AMZ_STORAGE_CLASS,
        S3_X_AMZ_SERVER_SIDE_ENCRYPTION_AWS_KMS_KEY_ID,
        S3_X_AMZ_CONTENT_SHA256,
        S3_LOCATION_CONSTRAINT,
        S3_PREFIX,
        S3_DELIMITER,
        S3_MAX_KEYS,
        S3_VERSION_ID,
        S3_OBJECT_LOCK_REMAINING_RETENTION_DAYS,
        S3_OBJECT_LOCK_MODE,
        S3_OBJECT_LOCK_LEGAL_HOLD,
        S3_OBJECT_LOCK_RETAIN_UNTIL_DATE,
        S3_TABLES_KMS_KEY_ARN,
        S3_TABLES_SSE_ALGORITHM,
        S3_TABLES_NAMESPACE,
        S3_TABLES_TABLE_NAME,
        S3_TABLES_VIEW_NAME,
        S3_TABLES_REGISTER_LOCATION,
        AWS_REFERER,
        AWS_SOURCE_IP,
        AWS_USER_AGENT,
        AWS_SECURE_TRANSPORT,
        AWS_CURRENT_TIME,
        AWS_EPOCH_TIME,
        AWS_PRINCIPAL_TYPE,
        AWS_USER_ID,
        AWS_USERNAME,
        AWS_GROUPS,
        LDAP_USER,
        LDAP_USERNAME,
        LDAP_GROUPS,
        REQUEST_OBJECT_TAG,
        EXISTING_OBJECT_TAG,
        REQUEST_OBJECT_TAG_KEYS,
        JWT_SUB,
        JWT_ISS,
        JWT_AUD,
        JWT_JTI,
        JWT_NAME,
        JWT_UPN,
        JWT_GROUPS,
        JWT_GIVEN_NAME,
        JWT_FAMILY_NAME,
        JWT_MIDDLE_NAME,
        JWT_NICK_NAME,
        JWT_PREF_USERNAME,
        JWT_PROFILE,
        JWT_PICTURE,
        JWT_WEBSITE,
        JWT_EMAIL,
        JWT_GENDER,
        JWT_BIRTHDATE,
        JWT_PHONE_NUMBER,
        JWT_ADDRESS,
        JWT_SCOPE,
        JWT_CLIENT_ID,
        STS_DURATION_SECONDS,
        SVC_DURATION_SECONDS,
    ]
});

pub static COMMON_KEYS: LazyLock<Vec<KeyName>> = LazyLock::new(|| {
    vec![
        S3_SIGNATURE_VERSION,
        S3_AUTH_TYPE,
        S3_SIGNATURE_AGE,
        S3_X_AMZ_CONTENT_SHA256,
        S3_LOCATION_CONSTRAINT,
        S3_EXPRESS_SESSION_MODE,
        AWS_REFERER,
        AWS_SOURCE_IP,
        AWS_USER_AGENT,
        AWS_SECURE_TRANSPORT,
        AWS_CURRENT_TIME,
        AWS_EPOCH_TIME,
        AWS_PRINCIPAL_TYPE,
        AWS_USER_ID,
        AWS_USERNAME,
        AWS_GROUPS,
        LDAP_USER,
        LDAP_USERNAME,
        LDAP_GROUPS,
        JWT_SUB,
        JWT_ISS,
        JWT_AUD,
        JWT_JTI,
        JWT_NAME,
        JWT_UPN,
        JWT_GROUPS,
        JWT_GIVEN_NAME,
        JWT_FAMILY_NAME,
        JWT_MIDDLE_NAME,
        JWT_NICK_NAME,
        JWT_PREF_USERNAME,
        JWT_PROFILE,
        JWT_PICTURE,
        JWT_WEBSITE,
        JWT_EMAIL,
        JWT_GENDER,
        JWT_BIRTHDATE,
        JWT_PHONE_NUMBER,
        JWT_ADDRESS,
        JWT_SCOPE,
        JWT_CLIENT_ID,
    ]
});

pub static ALL_SUPPORTED_ADMIN_KEYS: LazyLock<Vec<KeyName>> = LazyLock::new(|| {
    vec![
        AWS_REFERER,
        AWS_SOURCE_IP,
        AWS_USER_AGENT,
        AWS_SECURE_TRANSPORT,
        AWS_CURRENT_TIME,
        AWS_EPOCH_TIME,
        AWS_PRINCIPAL_TYPE,
        AWS_USER_ID,
        AWS_USERNAME,
        AWS_GROUPS,
        LDAP_USER,
        LDAP_USERNAME,
        LDAP_GROUPS,
        SVC_DURATION_SECONDS,
        JWT_SUB,
        JWT_ISS,
        JWT_AUD,
        JWT_JTI,
        JWT_NAME,
        JWT_UPN,
        JWT_GROUPS,
        JWT_GIVEN_NAME,
        JWT_FAMILY_NAME,
        JWT_MIDDLE_NAME,
        JWT_NICK_NAME,
        JWT_PREF_USERNAME,
        JWT_PROFILE,
        JWT_PICTURE,
        JWT_WEBSITE,
        JWT_EMAIL,
        JWT_GENDER,
        JWT_BIRTHDATE,
        JWT_PHONE_NUMBER,
        JWT_ADDRESS,
        JWT_SCOPE,
        JWT_CLIENT_ID,
    ]
});

pub static ALL_SUPPORTED_STS_KEYS: LazyLock<Vec<KeyName>> = LazyLock::new(|| {
    vec![
        AWS_PRINCIPAL_TYPE,
        AWS_SECURE_TRANSPORT,
        STS_DURATION_SECONDS,
        LDAP_USER,
        AWS_USER_ID,
        AWS_GROUPS,
        LDAP_GROUPS,
        LDAP_USERNAME,
        AWS_USERNAME,
    ]
});

