// Go oracle driver for the DOS-83 .minio.sys compatibility fixtures.
//
// It is NOT part of the Rust build: scripts/gen_go_iam.sh overlays this file into the go-src module
// (as github.com/minio/minio/zz/iamgen) so it can use the module's internal packages (internal/kms,
// internal/config, internal/crypto) together with madmin-go and minio-go exactly as pinned in go.mod.
//
// Sub commands:
//
//	setup    <endpoint> <rootUser> <rootPass> <kms 0|1> <manifest.json>
//	         drive a running Go server: users, groups, policies, service accounts, STS, bucket
//	         configuration, objects (versions, delete markers, multipart, tags, SSE-S3/KMS/C), config
//	         KV and a tier, then write everything a verifier needs into manifest.json.
//	verify   <endpoint> <manifest.json>
//	         check a server (Go or Rust) against the manifest through its public APIs.
//	crypto   <outDir>
//	         write encrypted vectors (madmin EncryptData / config.EncryptBytes / object key sealing).
//	checkcrypto <dir>
//	         decrypt the files a Rust test wrote into <dir> (rust_*.bin) and compare with expected.
package main

import (
	"bytes"
	"crypto/tls"
	"context"
	"crypto/rand"
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"net/http"
	"net/url"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"time"

	"github.com/minio/madmin-go/v3"
	"github.com/minio/minio-go/v7"
	"github.com/minio/minio-go/v7/pkg/cors"
	"github.com/minio/minio-go/v7/pkg/credentials"
	"github.com/minio/minio-go/v7/pkg/encrypt"
	"github.com/minio/minio-go/v7/pkg/lifecycle"
	"github.com/minio/minio-go/v7/pkg/replication"
	"github.com/minio/minio-go/v7/pkg/sse"
	"github.com/minio/minio-go/v7/pkg/tags"
)

// Manifest is what verify needs. All credentials are test values.
type Manifest struct {
	Endpoint    string              `json:"endpoint"`
	RootUser    string              `json:"rootUser"`
	RootPass    string              `json:"rootPass"`
	KMS         bool                `json:"kms"`
	KMSKey      string              `json:"kmsKey,omitempty"`
	Users       map[string]UserRec  `json:"users"`
	Groups      map[string][]string `json:"groups"`
	Policies    map[string]string   `json:"policies"`
	ServiceAcct []SvcRec            `json:"serviceAccounts"`
	STS         []STSRec            `json:"sts"`
	Buckets     []string            `json:"buckets"`
	Objects     []ObjRec            `json:"objects"`
	ConfigKV    map[string]string   `json:"configKV"`
	Tier        string              `json:"tier,omitempty"`
	SR          *SRRec              `json:"siteReplication,omitempty"`
}

// SRRec records the site replication setup (site A is the volume that is captured).
type SRRec struct {
	Name   string   `json:"name"`
	Peers  []string `json:"peers"`
	SvcAcc string   `json:"serviceAccountAccessKey"`
}

type UserRec struct {
	Secret   string   `json:"secret"`
	Status   string   `json:"status"`
	Policies []string `json:"policies"`
	Groups   []string `json:"groups"`
}

type SvcRec struct {
	Access      string `json:"access"`
	Secret      string `json:"secret"`
	Parent      string `json:"parent"`
	Name        string `json:"name,omitempty"`
	Description string `json:"description,omitempty"`
	InlinePolicy bool  `json:"inlinePolicy"`
	Expiry      string `json:"expiry,omitempty"`
}

type STSRec struct {
	Access  string `json:"access"`
	Secret  string `json:"secret"`
	Token   string `json:"token"`
	Parent  string `json:"parent"`
	Expires string `json:"expires"`
}

type ObjRec struct {
	Bucket    string            `json:"bucket"`
	Key       string            `json:"key"`
	VersionID string            `json:"versionId,omitempty"`
	Size      int64             `json:"size"`
	SHA256    string            `json:"sha256,omitempty"`
	ETag      string            `json:"etag,omitempty"`
	Marker    bool              `json:"deleteMarker,omitempty"`
	SSE       string            `json:"sse,omitempty"` // "", "s3", "kms", "c"
	SSECKey   string            `json:"ssecKey,omitempty"`
	UserMeta  map[string]string `json:"userMeta,omitempty"`
	Tags      map[string]string `json:"tags,omitempty"`
}

func trace(s string) { fmt.Fprintln(os.Stderr, "step:", s) }

var insecureTransport = &http.Transport{TLSClientConfig: &tls.Config{InsecureSkipVerify: true}}

func hostOf(endpoint string) (string, bool) {
	secure := strings.HasPrefix(endpoint, "https://")
	return strings.TrimPrefix(strings.TrimPrefix(endpoint, "http://"), "https://"), secure
}

func newMinio(endpoint string, creds *credentials.Credentials) (*minio.Client, error) {
	host, secure := hostOf(endpoint)
	return minio.New(host, &minio.Options{Creds: creds, Secure: secure, Transport: insecureTransport})
}

func newAdmin(endpoint, ak, sk string) (*madmin.AdminClient, error) {
	host, secure := hostOf(endpoint)
	adm, err := madmin.NewWithOptions(host, &madmin.Options{Creds: credentials.NewStaticV4(ak, sk, ""), Secure: secure})
	if err != nil {
		return nil, err
	}
	adm.SetCustomTransport(insecureTransport)
	return adm, nil
}

func (m *Manifest) hasBucket(b string) bool {
	for _, x := range m.Buckets {
		if x == b {
			return true
		}
	}
	return false
}

func die(err error) {
	if err != nil {
		fmt.Fprintln(os.Stderr, "iamgen:", err)
		os.Exit(1)
	}
}

func main() {
	if len(os.Args) < 2 {
		die(fmt.Errorf("usage: iamgen setup|verify|crypto|checkcrypto ..."))
	}
	switch os.Args[1] {
	case "setup":
		die(setup(os.Args[2:]))
	case "cfgset", "cfgget", "rbsetup", "rbverify":
		die(rollbackCmds(os.Args[1], os.Args[2:]))
	case "probe":
		die(probe(os.Args[2:]))
	case "setupsr":
		die(setupSR(os.Args[2:]))
	case "verify":
		die(verify(os.Args[2:]))
	case "crypto":
		die(genCrypto(os.Args[2:]))
	case "checkcrypto":
		die(checkCrypto(os.Args[2:]))
	default:
		die(fmt.Errorf("unknown command %q", os.Args[1]))
	}
}

func payload(seed string, n int) []byte {
	out := make([]byte, 0, n)
	var ctr uint32
	for len(out) < n {
		h := sha256.Sum256([]byte(fmt.Sprintf("%s/%d", seed, ctr)))
		out = append(out, h[:]...)
		ctr++
	}
	return out[:n]
}

// repeating returns n bytes made of one repeated 1 KiB block: erasure shards of it gzip well, which keeps
// the committed multipart fixture small.
func repeating(seed string, n int) []byte {
	blk := payload(seed, 1024)
	out := make([]byte, 0, n)
	for len(out) < n {
		out = append(out, blk...)
	}
	return out[:n]
}

func sum(b []byte) string { h := sha256.Sum256(b); return hex.EncodeToString(h[:]) }

func setup(args []string) error {
	if len(args) < 5 {
		return fmt.Errorf("setup <endpoint> <user> <pass> <kms> <manifest>")
	}
	endpoint, ru, rp := args[0], args[1], args[2]
	useKMS := args[3] == "1"
	manifestPath := args[4]
	ctx := context.Background()
	host := strings.TrimPrefix(strings.TrimPrefix(endpoint, "http://"), "https://")

	m := &Manifest{Endpoint: endpoint, RootUser: ru, RootPass: rp, KMS: useKMS,
		Users: map[string]UserRec{}, Groups: map[string][]string{}, Policies: map[string]string{}, ConfigKV: map[string]string{}}
	if useKMS {
		m.KMSKey = "iam-test-key"
	}

	adm, err := newAdmin(endpoint, ru, rp)
	if err != nil {
		return err
	}
	root, err := newMinio(endpoint, credentials.NewStaticV4(ru, rp, ""))
	if err != nil {
		return err
	}

	// ---- policies
	pol := func(name, body string) error {
		m.Policies[name] = body
		return adm.AddCannedPolicy(ctx, name, []byte(body))
	}
	if err := pol("readdata1", `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:ListBucket","s3:GetBucketLocation"],"Resource":["arn:aws:s3:::data1","arn:aws:s3:::data1/*"]}]}`); err != nil {
		return err
	}
	if err := pol("writedata1", `{"Version":"2012-10-17","Statement":[{"Sid":"w","Effect":"Allow","Action":["s3:PutObject"],"Resource":"arn:aws:s3:::data1/upload/*","Condition":{"StringEquals":{"s3:x-amz-server-side-encryption":["AES256"]},"IpAddress":{"aws:SourceIp":"10.0.0.0/8"}}},{"Effect":"Allow","Action":["s3:DeleteObject"],"Resource":"arn:aws:s3:::data1/upload/*"},{"Effect":"Deny","Action":"s3:DeleteBucket","Resource":"arn:aws:s3:::*"}]}`); err != nil {
		return err
	}
	if err := pol("notres", `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","NotAction":["s3:DeleteObject"],"Resource":["arn:aws:s3:::plain/*"]}]}`); err != nil {
		return err
	}

	// ---- users / groups
	mkUser := func(ak, sk string, disabled bool, pols []string, groups []string) error {
		trace("AddUser ...")
		if err := adm.AddUser(ctx, ak, sk); err != nil {
			return err
		}
		if len(pols) > 0 {
			trace("SetPolicy ...")
			if err := adm.SetPolicy(ctx, strings.Join(pols, ","), ak, false); err != nil {
				return err
			}
		}
		st := "enabled"
		if disabled {
			st = "disabled"
			trace("SetUserStatus ...")
			if err := adm.SetUserStatus(ctx, ak, madmin.AccountDisabled); err != nil {
				return err
			}
		}
		m.Users[ak] = UserRec{Secret: sk, Status: st, Policies: pols, Groups: groups}
		return nil
	}
	if err := mkUser("alice", "alicesecret123", false, []string{"readdata1"}, []string{"devs"}); err != nil {
		return err
	}
	if err := mkUser("bob", "bobsecret12345", true, []string{"readwrite"}, nil); err != nil {
		return err
	}
	if err := mkUser("carol", "carolsecret123", false, []string{"readonly", "notres"}, []string{"devs"}); err != nil {
		return err
	}
	trace("UpdateGroupMembers ...")
	if err := adm.UpdateGroupMembers(ctx, madmin.GroupAddRemove{Group: "devs", Members: []string{"alice", "carol"}, Status: madmin.GroupEnabled}); err != nil {
		return err
	}
	m.Groups["devs"] = []string{"alice", "carol"}
	trace("SetPolicy ...")
	if err := adm.SetPolicy(ctx, "writedata1", "devs", true); err != nil {
		return err
	}
	// a group without members and a disabled group
	trace("UpdateGroupMembers ...")
	if err := adm.UpdateGroupMembers(ctx, madmin.GroupAddRemove{Group: "ops", Members: []string{"bob"}, Status: madmin.GroupDisabled}); err != nil {
		return err
	}
	m.Groups["ops"] = []string{"bob"}
	trace("UpdateGroupMembers ...")
	if err := adm.UpdateGroupMembers(ctx, madmin.GroupAddRemove{Group: "ops", Members: []string{"bob"}, IsRemove: true}); err != nil {
		return err
	}
	m.Groups["ops"] = []string{}

	// ---- buckets
	for _, b := range []string{"data1", "plain", "repl-dst", "tierbkt"} {
		trace("MakeBucket ...")
		if err := root.MakeBucket(ctx, b, minio.MakeBucketOptions{}); err != nil {
			return err
		}
		m.Buckets = append(m.Buckets, b)
	}
	trace("MakeBucket ...")
	if err := root.MakeBucket(ctx, "locked", minio.MakeBucketOptions{ObjectLocking: true}); err != nil {
		return err
	}
	m.Buckets = append(m.Buckets, "locked")
	trace("SetBucketVersioning ...")
	if err := root.SetBucketVersioning(ctx, "data1", minio.BucketVersioningConfiguration{Status: "Enabled"}); err != nil {
		return err
	}
	trace("SetBucketVersioning ...")
	if err := root.SetBucketVersioning(ctx, "repl-dst", minio.BucketVersioningConfiguration{Status: "Enabled"}); err != nil {
		return err
	}
	trace("SetBucketVersioning ...")
	if err := root.SetBucketVersioning(ctx, "plain", minio.BucketVersioningConfiguration{Status: "Enabled"}); err != nil {
		return err
	}
	trace("SetBucketVersioning ...")
	if err := root.SetBucketVersioning(ctx, "plain", minio.BucketVersioningConfiguration{Status: "Suspended"}); err != nil {
		return err
	}
	// bucket policy
	trace("SetBucketPolicy ...")
	if err := root.SetBucketPolicy(ctx, "data1", `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::data1/public/*"]}]}`); err != nil {
		return err
	}
	// lifecycle
	lc := lifecycle.NewConfiguration()
	lc.Rules = []lifecycle.Rule{{
		ID: "expire-tmp", Status: "Enabled",
		RuleFilter: lifecycle.Filter{Prefix: "tmp/"},
		Expiration: lifecycle.Expiration{Days: 30},
	}, {
		ID: "noncurrent", Status: "Enabled",
		NoncurrentVersionExpiration: lifecycle.NoncurrentVersionExpiration{NoncurrentDays: 7},
	}}
	trace("SetBucketLifecycle ...")
	if err := root.SetBucketLifecycle(ctx, "data1", lc); err != nil {
		return err
	}
	// tagging
	bt, _ := tags.NewTags(map[string]string{"team": "storage", "env": "gen"}, false)
	trace("SetBucketTagging ...")
	if err := root.SetBucketTagging(ctx, "data1", bt); err != nil {
		return err
	}
	// SSE configuration (SSE-S3 default when KMS is configured)
	if useKMS {
		trace("SetBucketEncryption ...")
		if err := root.SetBucketEncryption(ctx, "plain", sse.NewConfigurationSSES3()); err != nil {
			return err
		}
		trace("SetBucketEncryption ...")
		if err := root.SetBucketEncryption(ctx, "repl-dst", sse.NewConfigurationSSEKMS("iam-test-key")); err != nil {
			return err
		}
	}
	// CORS
	trace("SetBucketCors ...")
	if err := root.SetBucketCors(ctx, "data1", &cors.Config{CORSRules: []cors.Rule{{AllowedOrigin: []string{"https://example.com"}, AllowedMethod: []string{"GET", "PUT"}, AllowedHeader: []string{"*"}, MaxAgeSeconds: 600}}}); err != nil {
		fmt.Fprintln(os.Stderr, "note: SetBucketCors:", err)
	}
	// object lock default retention
	mode := minio.Governance
	days := uint(1)
	unit := minio.Days
	trace("SetObjectLockConfig ...")
	if err := root.SetObjectLockConfig(ctx, "locked", &mode, &days, &unit); err != nil {
		return err
	}
	// quota
	trace("SetBucketQuota ...")
	if err := adm.SetBucketQuota(ctx, "data1", &madmin.BucketQuota{Quota: 1 << 30, Type: madmin.HardQuota}); err != nil {
		fmt.Fprintln(os.Stderr, "note: SetBucketQuota:", err)
	}
	// replication: remote target = this very server, bucket repl-dst
	arn, err := adm.SetRemoteTarget(ctx, "data1", &madmin.BucketTarget{
		SourceBucket: "data1", Endpoint: host, TargetBucket: "repl-dst", Secure: strings.HasPrefix(endpoint, "https://"),
		Credentials: &madmin.Credentials{AccessKey: ru, SecretKey: rp},
		Type:        madmin.ReplicationService, Region: "", ReplicationSync: false,
	})
	if err != nil {
		fmt.Fprintln(os.Stderr, "note: SetRemoteTarget:", err)
	} else {
		rc := replication.Config{Role: arn, Rules: []replication.Rule{{
			ID: "r1", Status: replication.Enabled, Priority: 1,
			DeleteMarkerReplication: replication.DeleteMarkerReplication{Status: replication.Enabled},
			DeleteReplication:       replication.DeleteReplication{Status: replication.Enabled},
			Destination:             replication.Destination{Bucket: arn},
			Filter:                  replication.Filter{Prefix: "repl/"},
		}}}
		trace("SetBucketReplication ...")
		if err := root.SetBucketReplication(ctx, "data1", rc); err != nil {
			fmt.Fprintln(os.Stderr, "note: SetBucketReplication:", err)
		}
	}

	// ---- config KV
	for _, kv := range []struct{ k, v string }{
		{"api requests_max", "1000"},
		{"scanner speed", "slow"},
		{"storage_class standard", "EC:2"},
		{"compression extensions", ".txt,.xyz"},
	} {
		if _, err := adm.SetConfigKV(ctx, kv.k+"="+kv.v); err != nil {
			// shaped as `subsys key=value`; retry with the Go syntax
			parts := strings.SplitN(kv.k, " ", 2)
			if _, err2 := adm.SetConfigKV(ctx, parts[0]+" "+parts[1]+"="+kv.v); err2 != nil {
				return fmt.Errorf("config %s: %v / %v", kv.k, err, err2)
			}
		}
		m.ConfigKV[kv.k] = kv.v
	}

	// ---- objects
	put := func(c *minio.Client, bucket, key string, data []byte, o minio.PutObjectOptions, rec ObjRec) error {
		info, err := c.PutObject(ctx, bucket, key, bytes.NewReader(data), int64(len(data)), o)
		if err != nil {
			return fmt.Errorf("put %s/%s: %v", bucket, key, err)
		}
		rec.Bucket, rec.Key, rec.VersionID, rec.Size, rec.ETag, rec.SHA256 = bucket, key, info.VersionID, int64(len(data)), info.ETag, sum(data)
		m.Objects = append(m.Objects, rec)
		return nil
	}
	if err := put(root, "data1", "a/one.txt", payload("one", 1000), minio.PutObjectOptions{UserMetadata: map[string]string{"color": "red"}, UserTags: map[string]string{"k": "v"}}, ObjRec{UserMeta: map[string]string{"color": "red"}, Tags: map[string]string{"k": "v"}}); err != nil {
		return err
	}
	// two versions + a delete marker
	if err := put(root, "data1", "ver.txt", payload("v1", 300), minio.PutObjectOptions{}, ObjRec{}); err != nil {
		return err
	}
	if err := put(root, "data1", "ver.txt", payload("v2", 400), minio.PutObjectOptions{}, ObjRec{}); err != nil {
		return err
	}
	if err := put(root, "data1", "gone.txt", payload("gone", 50), minio.PutObjectOptions{}, ObjRec{}); err != nil {
		return err
	}
	trace("RemoveObject ...")
	if err := root.RemoveObject(ctx, "data1", "gone.txt", minio.RemoveObjectOptions{}); err != nil {
		return err
	}
	// big enough to leave xl.meta inline limits, multipart
	if err := put(root, "data1", "big/multi.bin", repeating("big", 11*1024*1024), minio.PutObjectOptions{PartSize: 5 * 1024 * 1024}, ObjRec{}); err != nil {
		return err
	}
	if err := put(root, "data1", "public/hello.txt", []byte("hello public"), minio.PutObjectOptions{ContentType: "text/plain"}, ObjRec{}); err != nil {
		return err
	}
	if err := put(root, "data1", "upload/seed.txt", payload("seed", 10), minio.PutObjectOptions{}, ObjRec{}); err != nil {
		return err
	}
	if err := put(root, "plain", "p.txt", payload("p", 20), minio.PutObjectOptions{}, ObjRec{}); err != nil {
		return err
	}
	if err := put(root, "locked", "lock.txt", payload("lock", 64), minio.PutObjectOptions{}, ObjRec{}); err != nil {
		return err
	}
	if useKMS {
		if err := put(root, "data1", "enc/s3.bin", payload("sses3", 70000), minio.PutObjectOptions{ServerSideEncryption: encrypt.NewSSE()}, ObjRec{SSE: "s3"}); err != nil {
			return err
		}
		kmsEnc, err := encrypt.NewSSEKMS("iam-test-key", nil)
		if err != nil {
			return err
		}
		if err := put(root, "data1", "enc/kms.bin", payload("ssekms", 70001), minio.PutObjectOptions{ServerSideEncryption: kmsEnc}, ObjRec{SSE: "kms"}); err != nil {
			return err
		}
		ckey := []byte("0123456789abcdef0123456789abcdef")
		cenc, err := encrypt.NewSSEC(ckey)
		if err != nil {
			return err
		}
		if err := put(root, "data1", "enc/c.bin", payload("ssec", 70002), minio.PutObjectOptions{ServerSideEncryption: cenc}, ObjRec{SSE: "c", SSECKey: base64.StdEncoding.EncodeToString(ckey)}); err != nil {
			return err
		}
	}

	// ---- service accounts and STS
	cr, err := adm.AddServiceAccount(ctx, madmin.AddServiceAccountReq{
		TargetUser: "alice", AccessKey: "alicesvc01", SecretKey: "alicesvcsecret01",
		Policy: json.RawMessage(`{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::data1/a/*"]}]}`),
		Name:   "svc-one", Description: "inline policy",
	})
	if err != nil {
		return err
	}
	m.ServiceAcct = append(m.ServiceAcct, SvcRec{Access: cr.AccessKey, Secret: cr.SecretKey, Parent: "alice", Name: "svc-one", Description: "inline policy", InlinePolicy: true})
	exp := time.Now().UTC().Add(300 * 24 * time.Hour).Truncate(time.Second)
	cr, err = adm.AddServiceAccount(ctx, madmin.AddServiceAccountReq{AccessKey: "rootsvc0001", SecretKey: "rootsvcsecret0001", Expiration: &exp, Description: "inherits root"})
	if err != nil {
		return err
	}
	m.ServiceAcct = append(m.ServiceAcct, SvcRec{Access: cr.AccessKey, Secret: cr.SecretKey, Parent: ru, Description: "inherits root", Expiry: exp.Format(time.RFC3339)})
	cr, err = adm.AddServiceAccount(ctx, madmin.AddServiceAccountReq{TargetUser: "carol"})
	if err != nil {
		return err
	}
	m.ServiceAcct = append(m.ServiceAcct, SvcRec{Access: cr.AccessKey, Secret: cr.SecretKey, Parent: "carol"})

	sts, err := credentials.NewSTSAssumeRole(endpoint, credentials.STSAssumeRoleOptions{
		AccessKey: "alice", SecretKey: "alicesecret123", DurationSeconds: 7 * 24 * 3600,
		Policy: `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::data1"]}]}`,
	})
	if err != nil {
		return err
	}
	sv, err := sts.GetWithContext(&credentials.CredContext{Client: &http.Client{Transport: insecureTransport}})
	if err != nil {
		return fmt.Errorf("assume role: %v", err)
	}
	m.STS = append(m.STS, STSRec{Access: sv.AccessKeyID, Secret: sv.SecretAccessKey, Token: sv.SessionToken, Parent: "alice", Expires: sv.Expiration.UTC().Format(time.RFC3339)})

	// ---- tier
	if len(args) > 5 {
		// the warm tier lives on a second server: adding a tier that points at the server being
		// configured deadlocks the tier verification, and that is not what we want to record anyway.
		tierEP := args[5]
				tcl, err := newMinio(tierEP, credentials.NewStaticV4(ru, rp, ""))
		if err != nil {
			return err
		}
		if err := tcl.MakeBucket(ctx, "tierbkt", minio.MakeBucketOptions{}); err != nil {
			return err
		}
		tc, err := madmin.NewTierMinIO("WARMTIER", tierEP, ru, rp, "tierbkt", madmin.MinIOPrefix("tier/"))
		if err != nil {
			return err
		}
		tctx, cancel := context.WithTimeout(ctx, 60*time.Second)
		defer cancel()
		trace("AddTier ...")
		if err = adm.AddTier(tctx, tc); err != nil {
			fmt.Fprintln(os.Stderr, "note: AddTier:", err)
		} else {
			m.Tier = "WARMTIER"
		}
	}

	sort.Slice(m.Objects, func(i, j int) bool {
		if m.Objects[i].Bucket != m.Objects[j].Bucket {
			return m.Objects[i].Bucket < m.Objects[j].Bucket
		}
		return m.Objects[i].Key < m.Objects[j].Key
	})
	b, _ := json.MarshalIndent(m, "", "  ")
	return os.WriteFile(manifestPath, b, 0o644)
}

func verify(args []string) error {
	if len(args) < 2 {
		return fmt.Errorf("verify <endpoint> <manifest>")
	}
	endpoint := args[0]
	raw, err := os.ReadFile(args[1])
	if err != nil {
		return err
	}
	var m Manifest
	if err := json.Unmarshal(raw, &m); err != nil {
		return err
	}
	ctx := context.Background()
	fails := 0
	check := func(name string, err error) {
		if err != nil {
			fails++
			fmt.Printf("FAIL %s: %v\n", name, err)
		} else {
			fmt.Printf("ok   %s\n", name)
		}
	}
	adm, err := newAdmin(endpoint, m.RootUser, m.RootPass)
	if err != nil {
		return err
	}
	root, err := newMinio(endpoint, credentials.NewStaticV4(m.RootUser, m.RootPass, ""))
	if err != nil {
		return err
	}
	// users
	users, err := adm.ListUsers(ctx)
	check("list users", err)
	for name, u := range m.Users {
		ui, ok := users[name]
		if !ok {
			check("user "+name, fmt.Errorf("missing"))
			continue
		}
		var e error
		if string(ui.Status) != map[string]string{"enabled": "enabled", "disabled": "disabled"}[u.Status] {
			e = fmt.Errorf("status %q want %q", ui.Status, u.Status)
		}
		check("user "+name+" status", e)
	}
	for name, u := range m.Users {
		if u.Status != "enabled" {
			c, _ := newMinio(endpoint, credentials.NewStaticV4(name, u.Secret, ""))
			_, e := c.ListBuckets(ctx)
			if e == nil {
				e = nil
				check("disabled user "+name+" is denied", fmt.Errorf("list succeeded"))
			} else {
				check("disabled user "+name+" is denied", nil)
			}
			continue
		}
		c, _ := newMinio(endpoint, credentials.NewStaticV4(name, u.Secret, ""))
		_, e := c.ListBuckets(ctx)
		check("user "+name+" signs in (ListBuckets)", e)
	}
	// alice: readdata1 on data1 via policy + group writedata1
	if u, ok := m.Users["alice"]; ok && m.hasBucket("data1") {
		c, _ := newMinio(endpoint, credentials.NewStaticV4("alice", u.Secret, ""))
		_, e := c.StatObject(ctx, "data1", "a/one.txt", minio.StatObjectOptions{})
		check("alice may stat data1/a/one.txt", e)
		_, e = c.StatObject(ctx, "plain", "p.txt", minio.StatObjectOptions{})
		if e == nil {
			e = fmt.Errorf("alice read plain/p.txt")
		} else {
			e = nil
		}
		check("alice denied plain/p.txt", e)
	}
	// groups
	for g, members := range m.Groups {
		gd, e := adm.GetGroupDescription(ctx, g)
		if e == nil {
			ms := append([]string{}, gd.Members...)
			sort.Strings(ms)
			want := append([]string{}, members...)
			sort.Strings(want)
			if strings.Join(ms, ",") != strings.Join(want, ",") {
				e = fmt.Errorf("members %v want %v", ms, want)
			}
		}
		check("group "+g, e)
	}
	// policies
	pols, err := adm.ListCannedPolicies(ctx)
	check("list policies", err)
	for name := range m.Policies {
		if _, ok := pols[name]; !ok {
			check("policy "+name, fmt.Errorf("missing"))
		} else {
			check("policy "+name, nil)
		}
	}
	// service accounts
	for _, sa := range m.ServiceAcct {
		c, _ := newMinio(endpoint, credentials.NewStaticV4(sa.Access, sa.Secret, ""))
		_, e := c.ListBuckets(ctx)
		if sa.Parent == "alice" {
			// svc inline policy allows only data1/a/*
			_, e = c.StatObject(ctx, "data1", "a/one.txt", minio.StatObjectOptions{})
		}
		check("service account "+sa.Access, e)
	}
	// sts
	for _, s := range m.STS {
		t, _ := time.Parse(time.RFC3339, s.Expires)
		if time.Now().After(t) {
			fmt.Printf("skip STS %s (expired at %s)\n", s.Access, s.Expires)
			continue
		}
		c, _ := newMinio(endpoint, credentials.NewStaticV4(s.Access, s.Secret, s.Token))
		var e error
		n := 0
		for o := range c.ListObjects(ctx, "data1", minio.ListObjectsOptions{Recursive: true}) {
			if o.Err != nil {
				e = o.Err
				break
			}
			n++
		}
		if e == nil && n == 0 {
			e = fmt.Errorf("no objects listed")
		}
		// the session policy only allows ListBucket: reading an object must be denied
		if e == nil {
			if _, e2 := c.StatObject(ctx, "data1", "a/one.txt", minio.StatObjectOptions{}); e2 == nil {
				e = fmt.Errorf("session policy not enforced (StatObject allowed)")
			}
		}
		check("sts "+s.Access, e)
	}
	// buckets
	bl, err := root.ListBuckets(ctx)
	check("list buckets", err)
	have := map[string]bool{}
	for _, b := range bl {
		have[b.Name] = true
	}
	for _, b := range m.Buckets {
		var e error
		if !have[b] {
			e = fmt.Errorf("missing")
		}
		check("bucket "+b, e)
	}
	if have["data1"] {
	if v, e := root.GetBucketVersioning(ctx, "data1"); e != nil || v.Status != "Enabled" {
		check("data1 versioning", fmt.Errorf("%v %v", v, e))
	} else {
		check("data1 versioning", nil)
	}
	if p, e := root.GetBucketPolicy(ctx, "data1"); e != nil || !strings.Contains(p, "data1/public/*") {
		check("data1 policy", fmt.Errorf("%q %v", p, e))
	} else {
		check("data1 policy", nil)
	}
	if l, e := root.GetBucketLifecycle(ctx, "data1"); e != nil || len(l.Rules) != 2 {
		check("data1 lifecycle", fmt.Errorf("%v %v", l, e))
	} else {
		check("data1 lifecycle", nil)
	}
	if t, e := root.GetBucketTagging(ctx, "data1"); e != nil || t.ToMap()["team"] != "storage" {
		check("data1 tagging", fmt.Errorf("%v %v", t, e))
	} else {
		check("data1 tagging", nil)
	}
	if _, mode, _, _, e := root.GetObjectLockConfig(ctx, "locked"); e != nil || mode == nil || *mode != minio.Governance {
		check("locked object-lock", fmt.Errorf("%v %v", mode, e))
	} else {
		check("locked object-lock", nil)
	}
	if rc, e := root.GetBucketReplication(ctx, "data1"); e == nil && len(rc.Rules) == 0 {
		check("data1 replication", fmt.Errorf("no rules"))
	} else if e != nil {
		fmt.Println("skip data1 replication:", e)
	} else {
		check("data1 replication", nil)
	}
	}
	if have["legacy1"] {
		if p, e := root.GetBucketPolicy(ctx, "legacy1"); e != nil || !strings.Contains(p, "legacy1/pub/*") {
			check("legacy1 policy (legacy policy.json)", fmt.Errorf("%q %v", p, e))
		} else {
			check("legacy1 policy (legacy policy.json)", nil)
		}
		if l, e := root.GetBucketLifecycle(ctx, "legacy1"); e != nil || len(l.Rules) != 1 || l.Rules[0].ID != "old" {
			check("legacy1 lifecycle (legacy lifecycle.xml)", fmt.Errorf("%v %v", l, e))
		} else {
			check("legacy1 lifecycle (legacy lifecycle.xml)", nil)
		}
		if t, e := root.GetBucketTagging(ctx, "legacy1"); e != nil || t.ToMap()["owner"] != "legacy" {
			check("legacy1 tagging (legacy tagging.xml)", fmt.Errorf("%v %v", t, e))
		} else {
			check("legacy1 tagging (legacy tagging.xml)", nil)
		}
		if _, mode, _, _, e := root.GetObjectLockConfig(ctx, "locked-legacy"); e != nil || mode == nil || *mode != minio.Compliance {
			check("locked-legacy object-lock (legacy object-lock.xml)", fmt.Errorf("%v %v", mode, e))
		} else {
			check("locked-legacy object-lock (legacy object-lock.xml)", nil)
		}
	}
	if m.SR != nil {
		info, e := adm.SiteReplicationInfo(ctx)
		if e == nil && (!info.Enabled || info.Name != m.SR.Name || len(info.Sites) != len(m.SR.Peers) || info.ServiceAccountAccessKey != m.SR.SvcAcc) {
			e = fmt.Errorf("site replication info mismatch: %+v", info)
		}
		check("site replication info", e)
	}
	// config KV
	for k, v := range m.ConfigKV {
		out, e := adm.GetConfigKV(ctx, strings.SplitN(k, " ", 2)[0])
		if e == nil && !strings.Contains(string(out), strings.SplitN(k, " ", 2)[1]+"="+v) {
			e = fmt.Errorf("config %q lacks %s=%s", string(out), k, v)
		}
		check("config "+k, e)
	}
	// objects
	for _, o := range m.Objects {
		opts := minio.GetObjectOptions{VersionID: o.VersionID}
		if o.SSE == "c" {
			k, _ := base64.StdEncoding.DecodeString(o.SSECKey)
			opts.ServerSideEncryption, _ = encrypt.NewSSEC(k)
		}
		r, e := root.GetObject(ctx, o.Bucket, o.Key, opts)
		var data []byte
		if e == nil {
			data, e = io.ReadAll(r)
		}
		if e == nil && sum(data) != o.SHA256 {
			e = fmt.Errorf("sha256 mismatch")
		}
		if e == nil && int64(len(data)) != o.Size {
			e = fmt.Errorf("size %d want %d", len(data), o.Size)
		}
		check(fmt.Sprintf("object %s/%s?versionId=%s", o.Bucket, o.Key, o.VersionID), e)
	}
	// tier
	if m.Tier != "" {
		tl, e := adm.ListTiers(ctx)
		if e == nil {
			found := false
			for _, t := range tl {
				if t.Name == m.Tier {
					found = true
				}
			}
			if !found {
				e = fmt.Errorf("tier missing")
			}
		}
		check("tier "+m.Tier, e)
	}
	_ = url.PathEscape
	if fails > 0 {
		return fmt.Errorf("%d checks failed", fails)
	}
	return nil
}

func writeAll(dir, name string, b []byte) {
	die(os.WriteFile(filepath.Join(dir, name), b, 0o644))
}

var _ = rand.Reader

// setupSR configures site replication between the server under test (site A, the volume that gets
// captured) and a second empty server (site B). Both share the root credentials.
func setupSR(args []string) error {
	if len(args) < 6 {
		return fmt.Errorf("setupsr <endpointA> <user> <pass> <kms> <manifest> <endpointB>")
	}
	epA, ru, rp, manifestPath, epB := args[0], args[1], args[2], args[4], args[5]
	ctx := context.Background()
	adm, err := newAdmin(epA, ru, rp)
	if err != nil {
		return err
	}
	root, err := newMinio(epA, credentials.NewStaticV4(ru, rp, ""))
	if err != nil {
		return err
	}
	m := &Manifest{Endpoint: epA, RootUser: ru, RootPass: rp, Users: map[string]UserRec{}, Groups: map[string][]string{}, Policies: map[string]string{}, ConfigKV: map[string]string{}}
	if err := root.MakeBucket(ctx, "srbkt", minio.MakeBucketOptions{}); err != nil {
		return err
	}
	m.Buckets = append(m.Buckets, "srbkt")
	if err := adm.AddUser(ctx, "sralice", "sralicesecret1"); err != nil {
		return err
	}
	if err := adm.SetPolicy(ctx, "readwrite", "sralice", false); err != nil {
		return err
	}
	m.Users["sralice"] = UserRec{Secret: "sralicesecret1", Status: "enabled", Policies: []string{"readwrite"}}
	trace("SiteReplicationAdd ...")
	if _, err := adm.SiteReplicationAdd(ctx, []madmin.PeerSite{
		{Name: "siteA", Endpoint: epA, AccessKey: ru, SecretKey: rp},
		{Name: "siteB", Endpoint: epB, AccessKey: ru, SecretKey: rp},
	}, madmin.SRAddOptions{}); err != nil {
		return fmt.Errorf("site replication add: %v", err)
	}
	info, err := adm.SiteReplicationInfo(ctx)
	if err != nil {
		return err
	}
	m.SR = &SRRec{Name: info.Name, SvcAcc: info.ServiceAccountAccessKey}
	for _, p := range info.Sites {
		m.SR.Peers = append(m.SR.Peers, p.Name)
	}
	sort.Strings(m.SR.Peers)
	b, _ := json.MarshalIndent(m, "", "  ")
	return os.WriteFile(manifestPath, b, 0o644)
}

// probe <endpoint> <user> <pass> <nolc 0|1>: diagnostic for the object versions of data1 (is the data still
// there before and after touching it, does the bucket lifecycle remove it).
func probe(args []string) error {
	ctx := context.Background()
	ep, ru, rp, nolc := args[0], args[1], args[2], args[3] == "1"
	root, err := newMinio(ep, credentials.NewStaticV4(ru, rp, ""))
	if err != nil {
		return err
	}
	list := func(tag string) {
		n := 0
		for o := range root.ListObjects(ctx, "data1", minio.ListObjectsOptions{Recursive: true, WithVersions: true}) {
			if o.Err != nil {
				fmt.Println(tag, "list error:", o.Err)
				return
			}
			n++
			fmt.Printf("%s  %s v=%s latest=%v marker=%v size=%d\n", tag, o.Key, o.VersionID, o.IsLatest, o.IsDeleteMarker, o.Size)
		}
		fmt.Println(tag, "versions listed:", n)
	}
	list("before")
	if nolc {
		if err := root.SetBucketLifecycle(ctx, "data1", lifecycle.NewConfiguration()); err != nil {
			fmt.Println("remove lifecycle:", err)
		}
	}
	for _, k := range []string{"a/one.txt", "ver.txt", "gone.txt", "public/hello.txt"} {
		st, err := root.StatObject(ctx, "data1", k, minio.StatObjectOptions{})
		fmt.Printf("stat %s: err=%v size=%d\n", k, err, st.Size)
	}
	list("after")
	return nil
}

// rollbackCmds drives the cross-binary checks of scripts/gen_go_iam.sh rb:
//
//	cfgset  <ep> <user> <pass> "<subsys key=value>"   set a config key
//	cfgget  <ep> <user> <pass> <subsys> <key> <want>   fail unless the key has the wanted value
//	rbsetup <ep> <user> <pass> <stsfile>               user, service account under that user, STS credentials
//	rbverify <ep> <user> <pass> <stsfile>              everything created by rbsetup still works
func rollbackCmds(cmd string, args []string) error {
	ctx := context.Background()
	ep, ru, rp := args[0], args[1], args[2]
	adm, err := newAdmin(ep, ru, rp)
	if err != nil {
		return err
	}
	const ruser, rsecret, rsvc, rsvcsecret = "rbuser", "rbusersecret1", "rbsvc00001", "rbsvcsecret0001"
	switch cmd {
	case "cfgset":
		_, err := adm.SetConfigKV(ctx, args[3])
		return err
	case "cfgget":
		out, err := adm.GetConfigKV(ctx, args[3])
		if err != nil {
			return err
		}
		if !strings.Contains(string(out), args[4]+"="+args[5]) {
			return fmt.Errorf("config %s: want %s=%s, got %q", args[3], args[4], args[5], string(out))
		}
		fmt.Printf("ok   config %s %s=%s\n", args[3], args[4], args[5])
		return nil
	case "rbsetup":
		if err := adm.AddUser(ctx, ruser, rsecret); err != nil {
			return err
		}
		if err := adm.SetPolicy(ctx, "readwrite", ruser, false); err != nil {
			return err
		}
		if _, err := adm.AddServiceAccount(ctx, madmin.AddServiceAccountReq{TargetUser: ruser, AccessKey: rsvc, SecretKey: rsvcsecret, Name: "rb-svc"}); err != nil {
			return err
		}
		sts, err := credentials.NewSTSAssumeRole(ep, credentials.STSAssumeRoleOptions{AccessKey: ruser, SecretKey: rsecret, DurationSeconds: 3600})
		if err != nil {
			return err
		}
		sv, err := sts.GetWithContext(&credentials.CredContext{Client: &http.Client{Transport: insecureTransport}})
		if err != nil {
			return fmt.Errorf("assume role: %v", err)
		}
		b, _ := json.Marshal(sv)
		return os.WriteFile(args[3], b, 0o644)
	case "rbverify":
		fails := 0
		check := func(name string, err error) {
			if err != nil {
				fails++
				fmt.Printf("FAIL %s: %v\n", name, err)
			} else {
				fmt.Printf("ok   %s\n", name)
			}
		}
		for _, c := range []struct{ name, ak, sk, tok string }{{"user " + ruser, ruser, rsecret, ""}, {"service account " + rsvc + " (parent " + ruser + ")", rsvc, rsvcsecret, ""}} {
			cl, _ := newMinio(ep, credentials.NewStaticV4(c.ak, c.sk, c.tok))
			_, e := cl.ListBuckets(ctx)
			check(c.name+" signs in", e)
		}
		raw, e := os.ReadFile(args[3])
		if e == nil {
			var sv credentials.Value
			e = json.Unmarshal(raw, &sv)
			if e == nil {
				cl, _ := newMinio(ep, credentials.NewStaticV4(sv.AccessKeyID, sv.SecretAccessKey, sv.SessionToken))
				_, e = cl.ListBuckets(ctx)
			}
		}
		check("STS credentials of "+ruser+" sign in", e)
		_, e = adm.InfoServiceAccount(ctx, rsvc)
		check("InfoServiceAccount "+rsvc, e)
		pols, e := adm.ListCannedPolicies(ctx)
		for _, want := range []string{"consoleAdmin", "consolereadonly", "diagnostics", "iamAdmin", "infraAdmin", "readonly", "readwrite", "tablesAdmin", "tablesReadOnly", "tablesReadWrite", "writeonly"} {
			var e2 error
			if _, ok := pols[want]; !ok {
				e2 = fmt.Errorf("built-in policy missing")
			}
			if e != nil {
				e2 = e
			}
			check("canned policy "+want, e2)
		}
		if fails > 0 {
			return fmt.Errorf("%d checks failed", fails)
		}
		return nil
	}
	return nil
}
