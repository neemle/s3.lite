use crate::internal::s3select::comperr::CompErr;
use std::io::Read;

#[derive(PartialEq, Eq, Clone, Copy)]
pub(super) enum St {
    New,
    Read,
    Error,
}
