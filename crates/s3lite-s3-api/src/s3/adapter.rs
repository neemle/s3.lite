use s3s::dto::*;
use crate::{
    acl_obj, attrs, bucket, bucket_dummy, bucket_list, bucket_tagging, bucket_versioning,
    cfg_cors, cfg_encryption, cfg_lifecycle, cfg_lock, cfg_notification, cfg_policy,
    cfg_replication, copy, copy_part, delete, delete_multi, get, head, legal_hold, list, list_v1,
    list_versions, multipart, multipart_list, part, post, put, restore, retention, select,
    tagging, tagging_get,
};
use s3s::{S3, S3Request, S3Response, S3Result};

pub(crate) struct Adapter;
