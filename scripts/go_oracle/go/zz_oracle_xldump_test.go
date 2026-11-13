package cmd

// Scratch test (NOT part of go-src): reads every xl.meta below ORACLE_DATA_DIR with the real Go reader and writes one JSON
// document describing what Go sees (versions, erasure info, parts, inline data size, metadata keys). IAM identity files are
// additionally decrypted with the static KMS key (ORACLE_KMS_KEY, "<id>:<base64>") so their plaintext can be compared.
//   go test -overlay overlay.json -run TestOracleDumpXLMeta ./cmd/

import (
	"bytes"
	"context"
	"encoding/json"
	"os"
	"path"
	"path/filepath"
	"sort"
	"strings"
	"testing"

	"github.com/minio/minio/internal/config"
	"github.com/minio/minio/internal/kms"
)

func TestOracleDumpXLMeta(t *testing.T) {
	root := os.Getenv("ORACLE_DATA_DIR")
	if root == "" {
		t.Skip("ORACLE_DATA_DIR not set")
	}
	var k *kms.KMS
	if s := os.Getenv("ORACLE_KMS_KEY"); s != "" {
		var err error
		if k, err = kms.ParseSecretKey(s); err != nil {
			t.Fatal(err)
		}
	}
	type ver struct {
		Index        int               `json:"index"`
		VersionID    string            `json:"versionId"`
		IsLatest     bool              `json:"isLatest"`
		Deleted      bool              `json:"deleted"`
		DataDir      string            `json:"dataDir"`
		Size         int64             `json:"size"`
		ModTime      string            `json:"modTime"`
		Written      uint64            `json:"writtenByVersion"`
		MetaKeys     []string          `json:"metaKeys"`
		Meta         map[string]string `json:"meta,omitempty"`
		Parts        []ObjectPartInfo  `json:"parts"`
		Erasure      ErasureInfo       `json:"erasure"`
		InlineLen    int               `json:"inlineLen"`
		TransitionSt string            `json:"transition,omitempty"`
		XLV1         bool              `json:"xlv1"`
		Fresh        bool              `json:"fresh"`
		NumVersions  int               `json:"numVersions"`
		Checksum     []byte            `json:"checksum,omitempty"`
	}
	type file struct {
		Path       string `json:"path"`
		Major      uint16 `json:"major"`
		Minor      uint16 `json:"minor"`
		FileSize   int    `json:"fileSize"`
		Error      string `json:"error,omitempty"`
		Versions   []ver  `json:"versions"`
		IAMPlain   string `json:"iamPlain,omitempty"`
		IAMDecrErr string `json:"iamDecryptError,omitempty"`
	}
	var out []file
	filepath.Walk(root, func(p string, info os.FileInfo, err error) error {
		if err != nil || info.IsDir() || filepath.Base(p) != "xl.meta" {
			return nil
		}
		rel, _ := filepath.Rel(root, filepath.Dir(p))
		rel = filepath.ToSlash(rel)
		if strings.HasPrefix(rel, ".minio.sys/tmp") || strings.HasPrefix(rel, ".minio.sys/multipart/") && strings.Count(rel, "/") > 4 {
			return nil
		}
		buf, err := os.ReadFile(p)
		f := file{Path: rel, FileSize: len(buf)}
		if err != nil {
			f.Error = err.Error()
			out = append(out, f)
			return nil
		}
		_, maj, mino, _ := checkXL2V1(buf)
		f.Major, f.Minor = maj, mino
		var xl xlMetaV2
		if err := xl.Load(buf); err != nil {
			f.Error = "load: " + err.Error()
			out = append(out, f)
			return nil
		}
		fis, err := xl.ListVersions("vol", "obj", true)
		if err != nil {
			f.Error = "list: " + err.Error()
		}
		for i, fi := range fis {
			v := ver{Index: i, VersionID: fi.VersionID, IsLatest: fi.IsLatest, Deleted: fi.Deleted, DataDir: fi.DataDir, Size: fi.Size,
				ModTime: fi.ModTime.UTC().Format("2006-01-02T15:04:05.000000000Z"), Written: fi.WrittenByVersion, Parts: fi.Parts, Erasure: fi.Erasure,
				InlineLen: len(fi.Data), TransitionSt: fi.TransitionStatus, XLV1: fi.XLV1, Fresh: fi.Fresh, NumVersions: fi.NumVersions, Checksum: fi.Checksum}
			for mk := range fi.Metadata {
				v.MetaKeys = append(v.MetaKeys, mk)
			}
			sort.Strings(v.MetaKeys)
			v.Meta = fi.Metadata
			for pi := range v.Parts {
				v.Parts[pi].ModTime = v.Parts[pi].ModTime.UTC()
			}
			vkey := fi.VersionID
			if vkey == "" {
				vkey = nullVersionID
			}
			inline := xl.data.find(vkey)
			v.InlineLen = len(inline)
			if len(inline) > 32 { // inline shards carry the 32 byte HighwayHash256S bitrot prefix of the single block
				fi.Data = inline[32:]
			}
			f.Versions = append(f.Versions, v)
			if k != nil && strings.HasPrefix(rel, ".minio.sys/config/") && len(fi.Data) > 0 && !fi.Deleted {
				objPath := strings.TrimPrefix(rel, ".minio.sys/")
				if bytes.HasPrefix(fi.Data, []byte("{")) && json.Valid(fi.Data) {
					f.IAMPlain = string(fi.Data)
				} else if pl, err := config.DecryptBytes(context.Background(), k, fi.Data, kms.Context{minioMetaBucket: path.Join(minioMetaBucket, objPath)}); err == nil {
					f.IAMPlain = string(pl)
				} else {
					f.IAMDecrErr = err.Error()
				}
			}
		}
		out = append(out, f)
		return nil
	})
	sort.Slice(out, func(i, j int) bool { return out[i].Path < out[j].Path })
	b, _ := json.MarshalIndent(out, "", " ")
	if err := os.WriteFile(os.Getenv("ORACLE_XLDUMP_OUT"), b, 0o644); err != nil {
		t.Fatal(err)
	}
}
