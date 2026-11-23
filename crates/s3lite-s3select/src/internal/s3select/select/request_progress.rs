use serde::Deserialize;

/// RequestProgress - represents elements inside <RequestProgress/> in request XML.
#[derive(Default, Clone, Deserialize)]
pub(crate) struct RequestProgress {
    #[serde(rename = "Enabled", default)]
    pub enabled: bool,
}
