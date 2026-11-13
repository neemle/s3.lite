package cmd

// Overlaid into go-src/cmd by scripts/gen_go_iam.sh (never part of the Rust build). Builds the "legacy
// layout" volume of DOS-83: a real 4-drive Go erasure deployment whose .minio.sys uses the layouts that
// old MinIO releases wrote and that current Go still reads and migrates:
//
//   - (format.json V1/V2 layouts are not generated: the current Go server refuses to start on them, the
//     V1 -> V2 -> V3 migration does not carry the deployment id over),
//   - bucket configuration as individual files (policy.json, lifecycle.xml, ... no .metadata.bin),
//   - IAM policy as a bare policy document (no PolicyDoc wrapper), identities without timestamps,
//     an identity encrypted with madmin.EncryptData under the root secret,
//   - config/config.json in the legacy serverConfigV33 layout.
//
// Run: ZZ_OUT=/out go test -run TestZZGenLegacy ./cmd

import (
	"bytes"
	"context"
	"encoding/json"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
	"testing"

	"github.com/minio/madmin-go/v3"
	"github.com/minio/minio/internal/auth"
)

func TestZZGenLegacy(t *testing.T) {
	out := os.Getenv("ZZ_OUT")
	if out == "" {
		t.Skip("ZZ_OUT not set")
	}
	ctx := context.Background()
	obj, dirs, err := prepareErasure(ctx, 4)
	if err != nil {
		t.Fatal(err)
	}
	must := func(err error) {
		t.Helper()
		if err != nil {
			t.Fatal(err)
		}
	}
	save := func(p string, b []byte) { must(saveConfig(ctx, obj, p, b)) }

	must(obj.MakeBucket(ctx, "legacy1", MakeBucketOptions{}))
	must(obj.MakeBucket(ctx, "locked-legacy", MakeBucketOptions{}))
	hello := []byte("hello legacy volume")
	_, err = obj.PutObject(ctx, "legacy1", "hello.txt", mustGetPutObjReader(t, bytes.NewReader(hello), int64(len(hello)), "", ""), ObjectOptions{})
	must(err)

	// ---- legacy per-file bucket configuration (the bucket has no .metadata.bin: Created is zero, which
	// is what triggers the legacy migration on load)
	for _, b := range []string{"legacy1", "locked-legacy"} {
		must(deleteConfig(ctx, obj, "buckets/"+b+"/"+bucketMetadataFile))
	}
	const xmlns = `xmlns="http://s3.amazonaws.com/doc/2006-03-01/"`
	save("buckets/legacy1/policy.json", []byte(`{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::legacy1/pub/*"]}]}`))
	save("buckets/legacy1/lifecycle.xml", []byte(`<LifecycleConfiguration `+xmlns+`><Rule><ID>old</ID><Status>Enabled</Status><Filter><Prefix>tmp/</Prefix></Filter><Expiration><Days>7</Days></Expiration></Rule></LifecycleConfiguration>`))
	save("buckets/legacy1/notification.xml", []byte(`<NotificationConfiguration `+xmlns+`></NotificationConfiguration>`))
	save("buckets/legacy1/"+bucketSSEConfig+"", []byte(`<ServerSideEncryptionConfiguration `+xmlns+`><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>`))
	save("buckets/legacy1/tagging.xml", []byte(`<Tagging `+xmlns+`><TagSet><Tag><Key>owner</Key><Value>legacy</Value></Tag></TagSet></Tagging>`))
	save("buckets/legacy1/quota.json", []byte(`{"quota":1048576,"quotatype":"hard"}`))
	save("buckets/locked-legacy/object-lock-enabled.json", []byte(legacyBucketObjectLockEnabledConfig))
	save("buckets/locked-legacy/object-lock.xml", []byte(`<ObjectLockConfiguration `+xmlns+`><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>COMPLIANCE</Mode><Days>3</Days></DefaultRetention></Rule></ObjectLockConfiguration>`))

	// ---- legacy IAM
	save("config/iam/format.json", []byte(`{"version":1}`))
	// bare policy.Policy (before PolicyDoc, 2021)
	save("config/iam/policies/oldpolicy/policy.json", []byte(`{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:ListBucket"],"Resource":["arn:aws:s3:::legacy1","arn:aws:s3:::legacy1/*"]}]}`))
	// identity without updatedAt/expiration fields
	save("config/iam/users/olduser/identity.json", []byte(`{"version":1,"credentials":{"accessKey":"olduser","secretKey":"oldsecret123","status":"enabled"}}`))
	save("config/iam/policydb/users/olduser.json", []byte(`{"version":1,"policy":"oldpolicy"}`))
	// identity encrypted with the root credentials (madmin.EncryptData), as old releases did
	enc, err := madmin.EncryptData(auth.Credentials{AccessKey: "rootuser", SecretKey: "rootsecret123"}.String(), []byte(`{"version":1,"credentials":{"accessKey":"encuser","secretKey":"encsecret123","status":"enabled"}}`))
	must(err)
	save("config/iam/users/encuser/identity.json", enc)
	save("config/iam/policydb/users/encuser.json", []byte(`{"version":1,"policy":"readonly"}`))

	// ---- legacy config.json (serverConfigV33) carrying an older root credential and region
	cfg := serverConfigV33{Version: "33", Region: "us-legacy-1"}
	cfg.Credential = auth.Credentials{AccessKey: "rootuser", SecretKey: "rootsecret123"}
	cb, err := json.Marshal(&cfg)
	must(err)
	save("config/config.json", cb)

	// ---- copy the drives (without tmp)
	for i, d := range dirs {
		dst := filepath.Join(out, "d"+string(rune('1'+i)))
		must(filepath.WalkDir(d, func(p string, e fs.DirEntry, err error) error {
			if err != nil {
				return err
			}
			rel, _ := filepath.Rel(d, p)
			if strings.HasPrefix(filepath.ToSlash(rel), ".minio.sys/tmp/") || strings.HasPrefix(filepath.ToSlash(rel), ".minio.sys/multipart") {
				return nil
			}
			if e.IsDir() {
				return os.MkdirAll(filepath.Join(dst, rel), 0o755)
			}
			b, err := os.ReadFile(p)
			if err != nil {
				return err
			}
			return os.WriteFile(filepath.Join(dst, rel), b, 0o644)
		}))
	}
}
