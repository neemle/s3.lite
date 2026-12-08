use serde::{Deserialize, Serialize};

//msgp:clearomitted

//go:generate msgp -file=$GOFILE -unexported

/// s3.lite release tag for current object `xl.meta` (anonymous struct in the reference).
// json.Unmarshal leaves a missing key at its zero value (older xl.json files lack some keys)
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
#[serde(rename = "xlMetaV1ObjectSrv")]
pub struct XlMetaV1ObjectSrv {
    #[serde(rename = "release")]
    pub release: String,
}
