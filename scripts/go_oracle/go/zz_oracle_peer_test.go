package cmd

// Scratch test (NOT part of go-src): hex msgp / JSON encodings of the peer REST payloads whose Go encoding the Rust port
// has to reproduce byte for byte (DOS-83): the BucketBandwidthReport of GetBandwidth, the *grid.Array[*MetricV2] of
// GetResourceMetrics / GetPeerMetrics / GetPeerBucketMetrics and the JSON of the grid.JSON[realtimeMetrics] of GetMetrics.
// Run with:
//   go test -overlay overlay.json -run TestOracleDumpPeer ./cmd/
// Maps always hold a single entry (Go map iteration order is random, msgp does not sort).

import (
	"encoding/hex"
	"encoding/json"
	"os"
	"testing"
	"time"

	"github.com/minio/madmin-go/v3"
	"github.com/minio/minio/internal/bucket/bandwidth"
	"github.com/minio/minio/internal/grid"
)

func TestOracleDumpPeer(t *testing.T) {
	out := map[string]string{}
	put := func(name string, b []byte, err error) {
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		out[name] = hex.EncodeToString(b)
	}

	// 1. getBandwidthRPC: *bandwidth.BucketBandwidthReport
	rpt := bandwidth.BucketBandwidthReport{BucketStats: map[bandwidth.BucketOptions]bandwidth.Details{
		{Name: "bkt", ReplicationARN: "arn:minio:replication::id:bkt"}: {LimitInBytesPerSecond: 1048576, CurrentBandwidthInBytesPerSecond: 12345.5},
	}}
	b, err := rpt.MarshalMsg(nil)
	put("BucketBandwidthReport", b, err)
	empty := bandwidth.BucketBandwidthReport{}
	b, err = empty.MarshalMsg(nil)
	put("BucketBandwidthReport_empty", b, err)
	j, err := json.Marshal(rpt.BucketStats[bandwidth.BucketOptions{Name: "bkt", ReplicationARN: "arn:minio:replication::id:bkt"}])
	put("Details_json", j, err)

	// 2. getResourceMetricsRPC / getPeerMetricsRPC / getPeerBucketMetricsRPC: *grid.Array[*MetricV2]
	m := &MetricV2{
		Description:          MetricDescription{Namespace: "minio", Subsystem: "system_process", Name: "cpu_total_seconds", Help: "Total user and system CPU time spent in seconds.", Type: counterMetric},
		StaticLabels:         map[string]string{"server": "node1:9000"},
		Value:                12.5,
		VariableLabels:       map[string]string{"drive": "/data1"},
		HistogramBucketLabel: "range",
		Histogram:            map[string]uint64{"0-1024": 7},
	}
	b, err = m.MarshalMsg(nil)
	put("MetricV2", b, err)
	arr := aoMetricsGroup.New()
	arr.Append(m, &MetricV2{Description: MetricDescription{Namespace: "minio", Name: "x", Type: gaugeMetric}})
	b, err = arr.MarshalMsg(nil)
	put("ArrayMetricV2", b, err)
	b, err = aoMetricsGroup.New().MarshalMsg(nil)
	put("ArrayMetricV2_nil", b, err)

	// 3. getMetricsRPC: grid.JSON[realtimeMetrics] is the JSON text of the struct
	now := time.Date(2026, 11, 14, 8, 0, 0, 123456789, time.UTC)
	rm := realtimeMetrics{
		RealtimeMetrics: madmin.RealtimeMetrics{Hosts: []string{"node1:9000"}, Final: true,
			ByDisk: map[string]madmin.DiskMetric{"/data1": {CollectedAt: now, NDisks: 1}}},
		Aggregated: realtimeMetricGroups{Metrics: madmin.Metrics{
			Disk: &madmin.DiskMetric{CollectedAt: now, NDisks: 1, Offline: 1, LifeTimeOps: map[string]uint64{"ReadAll": 3}},
			Net: &madmin.NetMetrics{CollectedAt: now, InterfaceName: "eth0"},
			OS:  &madmin.OSMetrics{CollectedAt: now},
		}},
		ByHost: map[string]realtimeMetricGroups{"node1:9000": {Metrics: madmin.Metrics{Mem: &madmin.MemMetrics{CollectedAt: now}}}},
	}
	j, err = json.Marshal(rm)
	put("realtimeMetrics_json", j, err)
	var _ = grid.NewMSS

	dst := os.Getenv("ORACLE_PEER_OUT")
	if dst == "" {
		dst = "peer_vectors.json"
	}
	f, err := json.MarshalIndent(out, "", " ")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(dst, f, 0o644); err != nil {
		t.Fatal(err)
	}
}
