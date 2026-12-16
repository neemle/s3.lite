// The `xl` section of format version 3 (the same shape as version 2).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FormatErasureV3Erasure {
    pub version: String, // Version of 'xl' format.
    pub this: String, // This field carries assigned disk uuid.
    // Sets field carries the input disk order generated the first
    // time when fresh disks were supplied, it is a two dimensional
    // array second dimension represents list of disks used per set.
    pub sets: Vec<Vec<String>>,
    // Distribution algorithm represents the hashing algorithm
    // to pick the right set index for an object.
    pub distribution_algo: String,
}
