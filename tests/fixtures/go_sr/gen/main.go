// Go reference for the DOS-83 site replication JSON shapes (tests/sr_json_diff.rs).
//
// Marshals the madmin-go v3.0.110 structs the site-replication admin handlers send (SRStatusInfo, SRInfo and their parts)
// in the states the server produces them: the zero value (every map nil -> `null`), and with every map made (`{}`).
// The Rust models must serialize to the same bytes: key set, key order, null versus {} and [] versus null.
// Regenerate with scripts/gen_go_sr.sh (Docker + silo-gomod volume).
package main

import (
	"encoding/json"
	"os"

	"github.com/minio/madmin-go/v3"
)

func js(v any) string {
	b, err := json.Marshal(v)
	if err != nil {
		panic(err)
	}
	return string(b)
}

func main() {
	status := madmin.SRStatusInfo{}
	madeStatus := madmin.SRStatusInfo{
		Sites:          map[string]madmin.PeerInfo{},
		StatsSummary:   map[string]madmin.SRSiteSummary{},
		BucketStats:    map[string]map[string]madmin.SRBucketStatsSummary{},
		PolicyStats:    map[string]map[string]madmin.SRPolicyStatsSummary{},
		UserStats:      map[string]map[string]madmin.SRUserStatsSummary{},
		GroupStats:     map[string]map[string]madmin.SRGroupStatsSummary{},
		ILMExpiryStats: map[string]map[string]madmin.SRILMExpiryStatsSummary{},
	}
	nilILM := madeStatus
	nilILM.ILMExpiryStats = nil
	madeInfo := madmin.SRInfo{
		Buckets:        map[string]madmin.SRBucketInfo{},
		Policies:       map[string]madmin.SRIAMPolicy{},
		UserPolicies:   map[string]madmin.SRPolicyMapping{},
		UserInfoMap:    map[string]madmin.UserInfo{},
		GroupDescMap:   map[string]madmin.GroupDesc{},
		GroupPolicies:  map[string]madmin.SRPolicyMapping{},
		ILMExpiryRules: map[string]madmin.ILMExpiryRule{},
	}
	full := madmin.SRStatusInfo{
		Enabled: true, MaxBuckets: 2, Sites: map[string]madmin.PeerInfo{"d1": {Endpoint: "http://a:9000", Name: "a", DeploymentID: "d1", SyncState: madmin.SyncEnabled, ReplicateILMExpiry: true}},
		StatsSummary: map[string]madmin.SRSiteSummary{"d1": {ReplicatedBuckets: 1, TotalBucketsCount: 2}},
		BucketStats:  map[string]map[string]madmin.SRBucketStatsSummary{"b": {"d1": {DeploymentID: "d1", HasBucket: true, TagMismatch: true}}},
		Metrics:      madmin.SRMetricsSummary{Metrics: map[string]madmin.SRMetric{"d1": {DeploymentID: "d1", Endpoint: "http://a:9000", Online: true, ReplicatedSize: 5}}, Uptime: 9},
	}
	out := map[string]string{
		"status_zero":     js(status),
		"status_made":     js(madeStatus),
		"status_nil_ilm":  js(nilILM),
		"status_full":     js(full),
		"info_zero":       js(madmin.SRInfo{}),
		"info_made":       js(madeInfo),
		"metrics_zero":    js(madmin.SRMetricsSummary{}),
		"metric_zero":     js(madmin.SRMetric{}),
		"site_summary":    js(madmin.SRSiteSummary{}),
		"bucket_stats":    js(madmin.SRBucketStatsSummary{}),
		"policy_stats":    js(madmin.SRPolicyStatsSummary{}),
		"user_stats":      js(madmin.SRUserStatsSummary{}),
		"group_stats":     js(madmin.SRGroupStatsSummary{}),
		"ilm_stats":       js(madmin.SRILMExpiryStatsSummary{}),
		"state_info_zero": js(madmin.SRStateInfo{}),
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", " ")
	if err := enc.Encode(out); err != nil {
		panic(err)
	}
}
