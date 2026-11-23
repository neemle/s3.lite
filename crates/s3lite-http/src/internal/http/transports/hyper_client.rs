use s3lite_kernel::domain::kernel::roundtrip::ReqBody;
use crate::internal::http::transports::TransportConnector;

pub(super) type HyperClient = hyper_util::client::legacy::Client<TransportConnector, ReqBody>;
