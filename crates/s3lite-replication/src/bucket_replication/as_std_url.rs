use s3lite_urlkit as url;
use crate::s3_client as s3c;

// BucketTargetSys::isOffline/markOffline take `&url::Url` (the url crate) and isOffline takes `self: &Arc<Self>`; the
// nilable global derefs to the bare value, so give the global forwarding methods (Go: globalBucketTargetSys.isOffline(ep))
// accepting any of the URL types used in the port.
pub trait AsStdUrl {
    fn as_std_url(&self) -> ::url::Url;
}

impl AsStdUrl for ::url::Url {
    fn as_std_url(&self) -> ::url::Url { self.clone() }
}

impl AsStdUrl for s3c::URL {
    fn as_std_url(&self) -> ::url::Url { self.to_net_url().as_std_url() }
}

impl AsStdUrl for url::URL {
    fn as_std_url(&self) -> ::url::Url {
        ::url::Url::parse(&self.string()).unwrap_or_else(|_| ::url::Url::parse("http://invalid.invalid").unwrap())
    }
}

#[cfg(test)]
mod tests;
