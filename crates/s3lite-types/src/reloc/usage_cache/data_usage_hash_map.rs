use std::collections::HashSet;

//msgp:ignore dataUsageHashMap
// map[string]struct{} -> HashSet<String>; serde serializes it as a sequence of strings,
// which matches the hand written msgp array encoding (DecodeMsg/EncodeMsg/MarshalMsg/UnmarshalMsg/Msgsize).
pub type DataUsageHashMap = HashSet<String>;
