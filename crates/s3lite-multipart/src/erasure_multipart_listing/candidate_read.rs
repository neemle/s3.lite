use crate::*;

/// The info of a candidate upload, whether it counts as an open upload, and whether it is a legacy upload without identity.
pub type CandidateRead = (MultipartInfo, bool, bool);
