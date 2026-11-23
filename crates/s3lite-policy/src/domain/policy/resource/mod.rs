//! Resource and ResourceSet (resource.go, resourceset.go).

mod constants;
mod resource_arn_type;
mod resource;
mod resource_s3;
mod resource_set;
mod into_resource_list;

pub use constants::{
    RESOURCE_ARNKMS, RESOURCE_ARNKMS_PREFIX, RESOURCE_ARNS3, RESOURCE_ARNS3_TABLES,
    RESOURCE_ARNS3_TABLES_PREFIX, RESOURCE_ARN_ALL, RESOURCE_ARN_PREFIX,
};
pub(crate) use constants::{ARN_PREFIX_TO_TYPE, UNKNOWN_ARN};
pub use resource_arn_type::ResourceARNType;
pub use resource::Resource;
pub use resource_s3::{new_resource, new_resource_set, parse_resource};
pub(crate) use resource_s3::new_s3_tables_resource;
pub(super) use resource_s3::is_table_resource_string;
pub use resource_set::ResourceSet;
pub use into_resource_list::IntoResourceList;

use resource_s3::{substitute_variables};
