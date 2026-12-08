use s3lite_kernel::domain::kernel::vendor::active;
use std::sync::LazyLock;
use crate::domain::policy::resource::ResourceARNType;

/// ResourceARNPrefix - resource S3 ARN prefix as per S3 specification.
pub const RESOURCE_ARN_PREFIX: &str = "arn:aws:s3:::";

/// ResourceARNS3TablesPrefix - resource prefix for Amazon S3 Tables resources.
pub const RESOURCE_ARNS3_TABLES_PREFIX: &str = "arn:aws:s3tables:::";

/// ResourceARNKMSPrefix is for KMS key resources. s3.lite specific API.
pub static RESOURCE_ARNKMS_PREFIX: LazyLock<String> = LazyLock::new(|| format!("{}kms:::", active().arn_prefix()));

/// unknownARN - zero value for detecting errors.
pub(crate) const UNKNOWN_ARN: ResourceARNType = ResourceARNType(0);

/// ResourceARNS3 is the ARN prefix type for S3 resources.
pub const RESOURCE_ARNS3: ResourceARNType = ResourceARNType(1);

/// ResourceARNS3Tables is the ARN prefix type for Amazon S3 Tables resources.
pub const RESOURCE_ARNS3_TABLES: ResourceARNType = ResourceARNType(2);

/// ResourceARNKMS is the ARN prefix type for s3.lite KMS resources.
pub const RESOURCE_ARNKMS: ResourceARNType = ResourceARNType(3);

/// ResourceARNAll is the ARN '*'
pub const RESOURCE_ARN_ALL: ResourceARNType = ResourceARNType(4);

/// ARNPrefixToType - maps prefix to types (the map's content, in the order the reference's init
/// builds it).
pub(crate) static ARN_PREFIX_TO_TYPE: LazyLock<[(&'static str, ResourceARNType); 4]> = LazyLock::new(|| [
    (RESOURCE_ARN_PREFIX, RESOURCE_ARNS3),
    (RESOURCE_ARNS3_TABLES_PREFIX, RESOURCE_ARNS3_TABLES),
    (RESOURCE_ARNKMS_PREFIX.as_str(), RESOURCE_ARNKMS),
    ("*", RESOURCE_ARN_ALL),
]);
