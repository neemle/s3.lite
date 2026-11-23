use crate::*;

//go:generate stringer -type=healingMetric -trimprefix=healingMetric $GOFILE

pub const HEALING_METRIC_OBJECT: HealingMetric = 1;

pub const HEALING_METRIC_CHECK_ABANDONED_PARTS: HealingMetric = 2;
