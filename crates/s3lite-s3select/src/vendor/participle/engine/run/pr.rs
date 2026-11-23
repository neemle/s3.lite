use crate::vendor::participle::engine::run::out::Out;
use crate::vendor::participle::engine::run::p_err::PErr;

pub(super) type PR = (Out, Option<PErr>);
