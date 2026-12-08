use crate::*;
use crate::bucket_replication::as_std_url::AsStdUrl;

/// reference-style `globalBucketTargetSys.isOffline(url)` on the (possibly unset) slot: an unset slot reports
/// online. (`Svc` lives in `s3lite-state`, so the methods are a trait here instead of inherent ones.)
pub trait BucketTargetSysSlot {
    fn is_offline<U: AsStdUrl>(&self, endpoint: &U) -> bool;
    fn mark_offline<U: AsStdUrl>(&self, endpoint: &U);
}

impl BucketTargetSysSlot for Svc<dyn BucketTargetsHandle> {
    fn is_offline<U: AsStdUrl>(&self, endpoint: &U) -> bool {
        match self.as_ref() {
            Some(sys) => sys.is_offline(&endpoint.as_std_url()),
            None => false,
        }
    }

    fn mark_offline<U: AsStdUrl>(&self, endpoint: &U) {
        if let Some(sys) = self.as_ref() {
            sys.mark_offline(&endpoint.as_std_url());
        }
    }
}

#[cfg(test)]
mod tests;
