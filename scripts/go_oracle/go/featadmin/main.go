// feat-admin: madmin client for the features suite (DOS-83): tiering, replication targets, site replication, batch jobs,
// IDP config and LDAP policy mapping. Every sub command prints one JSON document so Go and Rust runs can be diffed.
//
//	feat-admin <endpoint> <access> <secret> <cmd> [args...]
package main

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"sort"
	"strconv"
	"strings"
	"time"

	"github.com/minio/madmin-go/v3"
	"github.com/minio/minio-go/v7/pkg/credentials"
)

func out(v any, err error) {
	m := map[string]any{"result": v}
	if err != nil {
		m["error"] = err.Error()
	}
	b, _ := json.MarshalIndent(m, "", " ")
	fmt.Println(string(b))
	if err != nil {
		os.Exit(1)
	}
}

func main() {
	ep, ak, sk, cmd := os.Args[1], os.Args[2], os.Args[3], os.Args[4]
	a := os.Args[5:]
	secure := strings.HasPrefix(ep, "https://")
	host := strings.TrimPrefix(strings.TrimPrefix(ep, "https://"), "http://")
	adm, err := madmin.NewWithOptions(host, &madmin.Options{Creds: credentials.NewStaticV4(ak, sk, os.Getenv("FEAT_TOKEN")), Secure: secure})
	if err != nil {
		out(nil, err)
	}
	if secure {
		adm.SetCustomTransport(insecureTransport())
	}
	ctx := context.Background()
	switch cmd {
	case "tier-add-s3": // name endpoint bucket prefix ak sk region
		cfg, err := madmin.NewTierS3(a[0], a[4], a[5], a[2], madmin.S3Endpoint(a[1]), madmin.S3Prefix(a[3]), madmin.S3Region(a[6]))
		if err == nil {
			err = adm.AddTier(ctx, cfg)
		}
		out("added", err)
	case "tier-ls":
		t, err := adm.ListTiers(ctx)
		out(t, err)
	case "tier-verify":
		out("verified", adm.VerifyTier(ctx, a[0]))
	case "tier-stats":
		out(adm.TierStats(ctx))
	case "tier-edit": // name ak sk
		out("edited", adm.EditTier(ctx, a[0], madmin.TierCreds{AccessKey: a[1], SecretKey: a[2]}))
	case "tier-rm":
		out("removed", adm.RemoveTier(ctx, a[0]))
	case "target-set": // bucket endpoint(host:port) ak sk targetbucket secure(true|false)
		sec, _ := strconv.ParseBool(a[5])
		arn, err := adm.SetRemoteTarget(ctx, a[0], &madmin.BucketTarget{SourceBucket: a[0], Endpoint: a[1], Credentials: &madmin.Credentials{AccessKey: a[2], SecretKey: a[3]},
			TargetBucket: a[4], Secure: sec, Type: madmin.ReplicationService, Region: "us-east-1"})
		out(arn, err)
	case "target-ls": // bucket
		t, err := adm.ListRemoteTargets(ctx, a[0], "")
		for i := range t {
			t[i].Credentials = nil
			t[i].LastOnline, t[i].TotalDowntime = t[i].LastOnline.UTC(), 0
		}
		out(t, err)
	case "repl-mrf": // bucket
		var r []madmin.ReplicationMRF
		for m := range adm.BucketReplicationMRF(ctx, a[0], "") {
			r = append(r, m)
		}
		out(r, nil)
	case "repl-diff": // bucket
		var r []madmin.DiffInfo
		for m := range adm.BucketReplicationDiff(ctx, a[0], madmin.ReplDiffOpts{Verbose: true}) {
			r = append(r, m)
		}
		out(r, nil)
	case "sr-add": // name1 url1 name2 url2 ... (same ak/sk for all)
		var sites []madmin.PeerSite
		for i := 0; i+1 < len(a); i += 2 {
			sites = append(sites, madmin.PeerSite{Name: a[i], Endpoint: a[i+1], AccessKey: ak, SecretKey: sk})
		}
		out(adm.SiteReplicationAdd(ctx, sites, madmin.SRAddOptions{ReplicateILMExpiry: true}))
	case "sr-status":
		out(adm.SRStatusInfo(ctx, madmin.SRStatusOptions{Buckets: true, Policies: true, Users: true, Groups: true, Metrics: false, ILMExpiryRules: true, PeerState: true}))
	case "user-add": // name secret [policy]
		err := adm.AddUser(ctx, a[0], a[1])
		if err == nil && len(a) > 2 {
			err = adm.SetPolicy(ctx, a[2], a[0], false)
		}
		out("ok", err)
	case "group-add": // group member policy
		err := adm.UpdateGroupMembers(ctx, madmin.GroupAddRemove{Group: a[0], Members: []string{a[1]}})
		if err == nil && len(a) > 2 {
			err = adm.SetPolicy(ctx, a[2], a[0], true)
		}
		out("ok", err)
	case "user-ls":
		u, err := adm.ListUsers(ctx)
		m := map[string]any{}
		for k, v := range u {
			m[k] = map[string]any{"status": v.Status, "policy": v.PolicyName, "groups": v.MemberOf}
		}
		out(m, err)
	case "policy-ls":
		p, err := adm.ListCannedPolicies(ctx)
		n := []string{}
		for k := range p {
			n = append(n, k)
		}
		sort.Strings(n)
		out(n, err)
	case "group-ls":
		out(adm.ListGroups(ctx))
	case "sr-info":
		out(adm.SiteReplicationInfo(ctx))
	case "batch-start": // yaml file
		b, err := os.ReadFile(a[0])
		if err != nil {
			out(nil, err)
		}
		out(adm.StartBatchJob(ctx, string(b)))
	case "batch-status":
		out(adm.BatchJobStatus(ctx, a[0]))
	case "batch-wait": // id [timeoutSeconds]: polls status-job until complete or failed
		n := 120
		if len(a) > 1 {
			n, _ = strconv.Atoi(a[1])
		}
		var st madmin.BatchJobStatus
		var err error
		for i := 0; i < n; i++ {
			st, err = adm.BatchJobStatus(ctx, a[0])
			if err == nil && (st.LastMetric.Complete || st.LastMetric.Failed) {
				break
			}
			time.Sleep(time.Second)
		}
		out(st, err)
	case "batch-describe":
		out(adm.DescribeBatchJob(ctx, a[0]))
	case "batch-ls":
		out(adm.ListBatchJobs(ctx, &madmin.ListBatchJobsFilter{}))
	case "cfg-set":
		out(adm.SetConfigKV(ctx, a[0]))
	case "cfg-get":
		b, err := adm.GetConfigKV(ctx, a[0])
		out(string(b), err)
	case "idp-add": // type name kvdata
		out(adm.AddOrUpdateIDPConfig(ctx, a[0], a[1], a[2], false))
	case "idp-ls":
		out(adm.ListIDPConfig(ctx, a[0]))
	case "ldap-attach": // policy user|group name
		r := madmin.PolicyAssociationReq{Policies: []string{a[0]}}
		if a[1] == "user" {
			r.User = a[2]
		} else {
			r.Group = a[2]
		}
		out(adm.AttachPolicyLDAP(ctx, r))
	case "ldap-entities":
		out(adm.GetLDAPPolicyEntities(ctx, madmin.PolicyEntitiesQuery{}))
	case "policy-add": // name file
		b, _ := os.ReadFile(a[1])
		out("ok", adm.AddCannedPolicy(ctx, a[0], b))
	case "sa-add": // [accessKey secretKey] ; the caller's own parent (LDAP/STS users included)
		req := madmin.AddServiceAccountReq{Name: "feat-sa", Description: "feat"}
		if len(a) >= 2 {
			req.AccessKey, req.SecretKey = a[0], a[1]
		}
		out(adm.AddServiceAccount(ctx, req))
	case "sa-ldap-add": // dn
		out(adm.AddServiceAccountLDAP(ctx, madmin.AddServiceAccountReq{TargetUser: a[0], Name: "feat-sa-ldap"}))
	case "sa-ls": // user
		out(adm.ListServiceAccounts(ctx, a[0]))
	case "sa-info":
		out(adm.InfoServiceAccount(ctx, a[0]))
	case "ldap-keys": // dn
		out(adm.ListAccessKeysLDAP(ctx, a[0], "all"))
	case "cfg-help": // subsys
		h, err := adm.HelpConfigKV(ctx, a[0], "", false)
		out(h, err)
	case "kms-status":
		out(adm.KMSStatus(ctx))
	case "kms-create":
		out("ok", adm.CreateKey(ctx, a[0]))
	case "kms-keys":
		out(adm.ListKeys(ctx, "feat*"))
	case "kms-key-status":
		out(adm.GetKeyStatus(ctx, a[0]))
	case "key-info": // accessKey
		out(adm.InfoAccessKey(ctx, a[0]))
	case "restart":
		out("ok", adm.ServiceRestart(ctx))
	case "info":
		i, err := adm.ServerInfo(ctx)
		out(map[string]any{"mode": i.Mode, "deployment": i.DeploymentID != ""}, err)
	default:
		out(nil, fmt.Errorf("unknown cmd %s", cmd))
	}
}
