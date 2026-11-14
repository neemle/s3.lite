package cmd

// Scratch test (NOT part of go-src): puts the server config and IAM files of releases before the KMS encryption of
// .minio.sys/config into the 4 drive export at ORACLE_DATA_DIR. Like zz_oracle_legacycfg_test.go the files are written
// through the real ObjectLayer into scratch drives and the xl.meta objects are copied drive by drive.
//   ORACLE_SYS_SET=config|iam ORACLE_DATA_DIR=<root holding d1..d4> go test -overlay overlay.json -run TestOracleLegacySys ./cmd/
// config: .minio.sys/config/config.json in the pre-KV format (serverConfigV33, plain JSON, written with the real struct)
// iam:    users / groups / policies / policy mappings as plain JSON (iam releases before 2021) and as madmin.EncryptData
//         with the root credentials (releases without KMS); the legacy policy is the bare policy document, not a PolicyDoc.

import (
	"context"
	"encoding/json"
	"os"
	"os/exec"
	"path/filepath"
	"testing"

	"github.com/minio/madmin-go/v3"
	"github.com/minio/minio/internal/auth"
	"github.com/minio/minio/internal/config/compress"
	"github.com/minio/minio/internal/config/notify"
	"github.com/minio/minio/internal/config/storageclass"
	"github.com/minio/minio/internal/event/target"
	xnet "github.com/pgsty/silo-pkg/v3/net"
)

func TestOracleLegacySys(t *testing.T) {
	root, set := os.Getenv("ORACLE_DATA_DIR"), os.Getenv("ORACLE_SYS_SET")
	if root == "" || set == "" {
		t.Skip("ORACLE_DATA_DIR / ORACLE_SYS_SET not set")
	}
	files := map[string][]byte{}
	rootCred := auth.Credentials{AccessKey: "oracleroot", SecretKey: "oraclerootsecret"}
	enc := func(b []byte) []byte {
		e, err := madmin.EncryptData(rootCred.String(), b)
		if err != nil {
			t.Fatal(err)
		}
		return e
	}
	switch set {
	case "config":
		ver := os.Getenv("ORACLE_CFG_VERSION")
		if ver == "" {
			ver = "33"
		}
		cfg := &serverConfigV33{Version: ver, Notify: notify.NewConfig(), Credential: rootCred, Region: "eu-west-1"}
		cfg.StorageClass = storageclass.Config{Standard: storageclass.StorageClass{Parity: 2}, RRS: storageclass.StorageClass{Parity: 1}}
		cfg.Compression = compress.Config{Enabled: true, Extensions: []string{".txt", ".log"}, MimeTypes: []string{"text/*", "application/json"}}
		ep, err := xnet.ParseHTTPURL("http://127.0.0.1:9/legacy-hook")
		if err != nil {
			t.Fatal(err)
		}
		cfg.Notify.Webhook["legacy"] = target.WebhookArgs{Enable: true, Endpoint: *ep, AuthToken: "legacy-token"}
		b, err := json.Marshal(cfg)
		if err != nil {
			t.Fatal(err)
		}
		files["config/config.json"] = b
		if out := os.Getenv("ORACLE_SYS_DUMP"); out != "" {
			os.WriteFile(out, b, 0o644)
		}
	case "iam":
		put := func(p, v string, encrypted bool) {
			if encrypted {
				files[p] = enc([]byte(v))
			} else {
				files[p] = []byte(v)
			}
		}
		ident := func(ak, sk string) string {
			return `{"version":1,"credentials":{"accessKey":"` + ak + `","secretKey":"` + sk + `","status":"enabled"}}`
		}
		put("config/iam/users/legacyplain/identity.json", ident("legacyplain", "legacysecret1"), false)
		put("config/iam/policydb/users/legacyplain.json", `{"version":1,"policy":"readwrite"}`, false)
		put("config/iam/users/legacyenc/identity.json", ident("legacyenc", "legacysecret2"), true)
		put("config/iam/policydb/users/legacyenc.json", `{"version":1,"policy":"legacy-pol"}`, true)
		put("config/iam/policies/legacy-pol/policy.json", `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject","s3:ListBucket"],"Resource":["arn:aws:s3:::plain","arn:aws:s3:::plain/*"]}]}`, true)
		put("config/iam/policies/legacy-plain/policy.json", `{"Version":"2012-10-17","Statement":[{"Effect":"Allow","Action":["s3:GetObject"],"Resource":["arn:aws:s3:::sse/*"]}]}`, false)
		put("config/iam/users/legacyonly/identity.json", ident("legacyonly", "legacysecret4"), false)
		put("config/iam/policydb/users/legacyonly.json", `{"version":1,"policy":"legacy-plain"}`, false)
		put("config/iam/users/legacygrpuser/identity.json", ident("legacygrpuser", "legacysecret3"), false)
		put("config/iam/groups/legacygrp/members.json", `{"version":1,"status":"enabled","members":["legacygrpuser"]}`, false)
		put("config/iam/policydb/groups/legacygrp.json", `{"version":1,"policy":"readonly"}`, false)
	default:
		t.Fatalf("unknown ORACLE_SYS_SET %q", set)
	}

	ctx := context.Background()
	obj, dirs, err := prepareErasure(ctx, 4)
	if err != nil {
		t.Fatal(err)
	}
	defer removeRoots(dirs)
	for p, data := range files {
		if err := saveConfig(ctx, obj, p, data); err != nil {
			t.Fatalf("%s: %v", p, err)
		}
	}
	for i, dir := range dirs {
		dst := filepath.Join(root, "d"+string(rune('1'+i)))
		for p := range files {
			src := filepath.Join(dir, minioMetaBucket, filepath.FromSlash(p))
			to := filepath.Join(dst, minioMetaBucket, filepath.FromSlash(p))
			if err := os.RemoveAll(to); err != nil {
				t.Fatal(err)
			}
			if err := os.MkdirAll(filepath.Dir(to), 0o755); err != nil {
				t.Fatal(err)
			}
			if out, err := exec.Command("cp", "-a", src, to).CombinedOutput(); err != nil {
				t.Fatalf("cp %s: %v %s", src, err, out)
			}
		}
	}
}
