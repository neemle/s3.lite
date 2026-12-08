use serde::{Deserialize, Serialize};

// anonymous struct in the reference: Producer struct {...} `json:"producer"`
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct KafkaArgsProducer {
    #[serde(rename = "compression")]
    pub compression: String,
    #[serde(rename = "compressionLevel")]
    pub compression_level: i32,
}
