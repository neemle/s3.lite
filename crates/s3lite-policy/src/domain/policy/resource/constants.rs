use crate::domain::policy::condition;
use crate::domain::policy::gojson::marshal_string;
use crate::domain::policy::types::{errorf, path_clean};
use crate::prelude::Result;
use std::collections::{BTreeSet, HashMap};
use crate::domain::kernel::wildcard;
use std::fmt;
use std::ops::{Deref, DerefMut};
use crate::domain::policy::resource::resource_arn_type::ResourceARNType;

/// ResourceARNPrefix - resource S3 ARN prefix as per S3 specification.
pub const RESOURCE_ARN_PREFIX: &str = "arn:aws:s3:::";

/// ResourceARNS3TablesPrefix - resource prefix for Amazon S3 Tables resources.
pub const RESOURCE_ARNS3_TABLES_PREFIX: &str = "arn:aws:s3tables:::";

/// ResourceARNKMSPrefix is for KMS key resources. s3.lite specific API.
pub const RESOURCE_ARNKMS_PREFIX: &str = "arn:minio:kms:::";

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

/// ARNPrefixToType - maps prefix to types (the map's content, in the order Go's init builds it).
pub(crate) static ARN_PREFIX_TO_TYPE: [(&str, ResourceARNType); 4] = [
    (RESOURCE_ARN_PREFIX, RESOURCE_ARNS3),
    (RESOURCE_ARNS3_TABLES_PREFIX, RESOURCE_ARNS3_TABLES),
    (RESOURCE_ARNKMS_PREFIX, RESOURCE_ARNKMS),
    ("*", RESOURCE_ARN_ALL),
];
