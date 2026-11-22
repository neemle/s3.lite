//! Items lowered out of `cmd/healingmetric_string` so that the crates form a DAG (services split, phase A).



use crate::cmd::HealingMetric;
pub(crate) const _HEALING_METRIC_NAME: &str = "BucketObjectCheckAbandonedParts";

pub(crate) const _HEALING_METRIC_INDEX: [u8; 4] = [0, 6, 12, 31];

// func (i healingMetric) String() string
// NOTE(port): healingMetric is defined in erasure-healing.go; assumed to be Copy and castable `as i64`.
pub(crate) fn healing_metric_string(i: HealingMetric) -> String {
    let i = i as i64;
    let index = (i - 0) as i64;
    if i < 0 || index >= (_HEALING_METRIC_INDEX.len() as i64) - 1 {
        return "healingMetric(".to_string() + &i.to_string() + ")";
    }
    _HEALING_METRIC_NAME[(_HEALING_METRIC_INDEX[index as usize] as usize)..(_HEALING_METRIC_INDEX[(index + 1) as usize] as usize)].to_string()
}
