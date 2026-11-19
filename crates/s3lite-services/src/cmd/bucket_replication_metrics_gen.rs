//! PORT OF go-src/cmd/bucket-replication-metrics_gen.go: the msgp codecs of these types live in s3lite-types
//! (reloc::replication::msgp_gen); the port has no codec for InQueueStats (the statistics are only held in memory).
#![warn(unused_must_use)]
