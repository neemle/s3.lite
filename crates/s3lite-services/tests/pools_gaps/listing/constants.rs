use crate::fixture::{BUCKET, Cluster, V1, V2, V3, precondition};
use s3lite_ctx::Ctx;
use s3lite_ports::cmd::{
    ListObjectsArgs, ListObjectsV2Args, ListUploadsArgs, ListVersionsArgs, ObjectOptions, PartRef,
    UploadRef,
};
use s3lite_services::internal::logger::{ReqInfo, set_req_info};
use s3lite_types::cmd::{
    BucketNotFound, ListObjectsInfo, NotImplemented, PreConditionFailed,
    is_data_movement_over_write_err,
};

pub(super) const HADOOP: &str = "Hadoop 3.3.4, scala/2.12.15";

pub(super) const DAY: u64 = 24 * 3600;
