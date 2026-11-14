package cmd

// Scratch test (NOT part of go-src): writes the bucket level config files of releases before 2020-05 (policy.json,
// tagging.xml, ... directly under .minio.sys/buckets/<bucket>/) into the 4 drive export at ORACLE_DATA_DIR and removes the
// .metadata.bin of those buckets, so that the volume looks like one that was never started by a newer release.
// The files are written through the real ObjectLayer (saveConfig) into scratch drives and the resulting xl.meta objects are
// copied drive by drive (same drive position, same object path => same erasure distribution), then
// zz_oracle_legacy_test.go (ORACLE_LEGACY_ONLY) turns them into xl.json objects.
//   ORACLE_DATA_DIR=<root holding d1..d4> go test -overlay overlay.json -run TestOracleLegacyConfigs ./cmd/

import (
	"context"
	"os"
	"os/exec"
	"path"
	"path/filepath"
	"testing"
)

var oracleLegacyConfigs = map[string]map[string]string{
	"plain": {
		"policy.json": `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::plain/folder/*"]}]}`,
		"tagging.xml": `<Tagging><TagSet><Tag><Key>env</Key><Value>legacy</Value></Tag></TagSet></Tagging>`,
		"quota.json":  `{"quota":1073741824,"quotatype":"hard"}`,
	},
	"lifecycle": {
		"lifecycle.xml":         `<LifecycleConfiguration><Rule><ID>expire-logs</ID><Filter><Prefix>logs/</Prefix></Filter><Status>Enabled</Status><Expiration><Days>3650</Days></Expiration></Rule></LifecycleConfiguration>`,
		"bucket-encryption.xml": `<ServerSideEncryptionConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>`,
	},
	"sse": {
		"bucket-encryption.xml": `<ServerSideEncryptionConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>`,
	},
	"lock": {
		"object-lock.xml": `<ObjectLockConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>1</Days></DefaultRetention></Rule></ObjectLockConfiguration>`,
	},
	"ver": {
		"object-lock-enabled.json": `{"x-amz-bucket-object-lock-enabled":true}`,
	},
	"nullver": {
		"notification.xml": `<NotificationConfiguration></NotificationConfiguration>`,
		"quota.json":       `{"quota":5368709120,"quotatype":"hard"}`,
	},
}

func TestOracleLegacyConfigs(t *testing.T) {
	root := os.Getenv("ORACLE_DATA_DIR")
	if root == "" {
		t.Skip("ORACLE_DATA_DIR not set")
	}
	ctx := context.Background()
	obj, dirs, err := prepareErasure(ctx, 4)
	if err != nil {
		t.Fatal(err)
	}
	defer removeRoots(dirs)
	for bucket, files := range oracleLegacyConfigs {
		for name, data := range files {
			if err := saveConfig(ctx, obj, path.Join(bucketMetaPrefix, bucket, name), []byte(data)); err != nil {
				t.Fatalf("%s/%s: %v", bucket, name, err)
			}
		}
	}
	for i, dir := range dirs {
		dst := filepath.Join(root, "d"+string(rune('1'+i)))
		for bucket, files := range oracleLegacyConfigs {
			if err := os.RemoveAll(filepath.Join(dst, minioMetaBucket, bucketMetaPrefix, bucket, bucketMetadataFile)); err != nil {
				t.Fatal(err)
			}
			for name := range files {
				src := filepath.Join(dir, minioMetaBucket, bucketMetaPrefix, bucket, name)
				to := filepath.Join(dst, minioMetaBucket, bucketMetaPrefix, bucket, name)
				if err := os.RemoveAll(to); err != nil {
					t.Fatal(err)
				}
				if out, err := exec.Command("cp", "-a", src, to).CombinedOutput(); err != nil {
					t.Fatalf("cp %s: %v %s", src, err, out)
				}
			}
		}
	}
}
