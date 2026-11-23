
// EndpointType - the style of an endpoint: a path of this machine or a URL.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndpointType {
    Path,
    Url,
}
