use crate::reply::Sink;
use s3s::dto::CompleteMultipartUploadOutput;
use s3s::S3Result;

pub(super) type Finished = S3Result<(CompleteMultipartUploadOutput, Sink)>;
