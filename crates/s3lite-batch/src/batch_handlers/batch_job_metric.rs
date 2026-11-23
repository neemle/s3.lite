
//msgp:ignore batchJobMetric
//go:generate stringer -type=batchJobMetric -trimprefix=batchJobMetric $GOFILE
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BatchJobMetric(pub u8);
