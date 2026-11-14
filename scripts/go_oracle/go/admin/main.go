// oracle-admin: scratch madmin client used by scripts/gen_go_oracle.sh to populate IAM state on the Go server.
package main

import (
	"context"
	"encoding/json"
	"fmt"
	"os"
	"strings"

	"github.com/minio/madmin-go/v3"
	"github.com/minio/minio-go/v7/pkg/credentials"
)

func must(what string, err error) {
	if err != nil {
		fmt.Fprintf(os.Stderr, "FAIL %s: %v\n", what, err)
		os.Exit(1)
	}
	fmt.Println("ok", what)
}

func main() {
	ep, ak, sk := os.Args[1], os.Args[2], os.Args[3]
	secure := strings.HasPrefix(ep, "https://")
	host := strings.TrimPrefix(strings.TrimPrefix(ep, "https://"), "http://")
	adm, err := madmin.NewWithOptions(host, &madmin.Options{Creds: credentials.NewStaticV4(ak, sk, ""), Secure: secure})
	must("client", err)
	if secure {
		// self-signed test certificate
		adm.SetCustomTransport(insecureTransport())
	}
	ctx := context.Background()
	if len(os.Args) > 4 && os.Args[4] == "dump" {
		dump(ctx, adm)
		return
	}
	if len(os.Args) > 4 && os.Args[4] == "cfg" {
		cfgDump(ctx, adm)
		return
	}
	if len(os.Args) > 4 && (os.Args[4] == "heal" || os.Args[4] == "heal-list") {
		healListItems = os.Args[4] == "heal-list" // heal-list: additionally print every heal item (type bucket/object version)
		heal(ctx, adm)
		return
	}

	rw := `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:*"],"Resource":["arn:aws:s3:::plain/*","arn:aws:s3:::plain"]}]}`
	must("AddCannedPolicy oracle-rw", adm.AddCannedPolicy(ctx, "oracle-rw", []byte(rw)))
	must("AddUser oracleuser", adm.AddUser(ctx, "oracleuser", "oraclesecret123"))
	must("SetPolicy oracleuser", adm.SetPolicy(ctx, "oracle-rw", "oracleuser", false))
	must("AddUser oracleuser2", adm.AddUser(ctx, "oracleuser2", "oraclesecret456"))
	must("AddUser oracledisabled", adm.AddUser(ctx, "oracledisabled", "oraclesecret789"))
	must("SetUserStatus disabled", adm.SetUserStatus(ctx, "oracledisabled", madmin.AccountDisabled))
	must("UpdateGroupMembers", adm.UpdateGroupMembers(ctx, madmin.GroupAddRemove{Group: "oraclegrp", Members: []string{"oracleuser2"}}))
	must("SetPolicy group readonly", adm.SetPolicy(ctx, "readonly", "oraclegrp", true))
	svcPol := `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:ListBucket"],"Resource":["arn:aws:s3:::plain/*","arn:aws:s3:::plain"]}]}`
	c, err := adm.AddServiceAccount(ctx, madmin.AddServiceAccountReq{TargetUser: "oracleuser", AccessKey: "ORACLESVCACCT0001", SecretKey: "oraclesvcsecret0001", Name: "oracle-svc", Description: "oracle", Policy: json.RawMessage(svcPol)})
	must("AddServiceAccount", err)
	fmt.Println("svc", c.AccessKey)
	c2, err := adm.AddServiceAccount(ctx, madmin.AddServiceAccountReq{AccessKey: "ORACLEROOTSVC0001", SecretKey: "oraclerootsvc0001x"})
	must("AddServiceAccount root", err)
	fmt.Println("svc", c2.AccessKey)
	_, err = adm.SetConfigKV(ctx, "api stale_uploads_expiry=48h")
	must("SetConfigKV api", err)
	_, err = adm.SetConfigKV(ctx, "scanner speed=fastest")
	must("SetConfigKV scanner", err)
	must("SetBucketQuota", adm.SetBucketQuota(ctx, "plain", &madmin.BucketQuota{Quota: 1 << 30, Type: madmin.HardQuota}))
}

func dump(ctx context.Context, adm *madmin.AdminClient) {
	out := map[string]any{}
	users, err := adm.ListUsers(ctx)
	out["users_err"] = fmt.Sprint(err)
	um := map[string]any{}
	for k, v := range users {
		um[k] = map[string]any{"status": v.Status, "policy": v.PolicyName, "groups": v.MemberOf}
	}
	out["users"] = um
	pols, err := adm.ListCannedPolicies(ctx)
	out["policies_err"] = fmt.Sprint(err)
	names := []string{}
	for k := range pols {
		names = append(names, k)
	}
	out["policy_names"] = names
	if p, ok := pols["oracle-rw"]; ok {
		out["oracle_rw"] = json.RawMessage(p)
	}
	groups, err := adm.ListGroups(ctx)
	out["groups"] = groups
	out["groups_err"] = fmt.Sprint(err)
	gd, err := adm.GetGroupDescription(ctx, "oraclegrp")
	out["group_desc"] = gd
	out["group_desc_err"] = fmt.Sprint(err)
	sa, err := adm.ListServiceAccounts(ctx, "oracleuser")
	out["svc_oracleuser"] = sa
	out["svc_err"] = fmt.Sprint(err)
	info, err := adm.InfoServiceAccount(ctx, "ORACLESVCACCT0001")
	out["svc_info"] = map[string]any{"parent": info.ParentUser, "state": info.AccountStatus, "name": info.Name, "policy": info.Policy, "impliedPolicy": info.ImpliedPolicy}
	out["svc_info_err"] = fmt.Sprint(err)
	cfg, err := adm.GetConfigKV(ctx, "api")
	out["config_api"] = string(cfg)
	out["config_api_err"] = fmt.Sprint(err)
	q, err := adm.GetBucketQuota(ctx, "plain")
	out["quota"] = q
	out["quota_err"] = fmt.Sprint(err)
	b, _ := json.MarshalIndent(out, "", " ")
	fmt.Println(string(b))
}

// cfgDump prints the server config key/values of the subsystems a legacy config.json (V29..V33) can set, one JSON document.
func cfgDump(ctx context.Context, adm *madmin.AdminClient) {
	out := map[string]string{}
	for _, sub := range []string{"region", "storage_class", "compression", "api", "scanner", "heal", "identity_openid", "identity_ldap", "policy_opa",
		"notify_webhook", "notify_amqp", "notify_elasticsearch", "notify_kafka", "notify_mqtt", "notify_mysql", "notify_nats", "notify_nsq",
		"notify_postgres", "notify_redis", "logger_webhook", "audit_webhook"} {
		cfg, err := adm.GetConfigKV(ctx, sub)
		if err != nil {
			out[sub] = "ERROR: " + err.Error()
			continue
		}
		out[sub] = string(cfg)
	}
	b, _ := json.MarshalIndent(out, "", " ")
	fmt.Println(string(b))
}
