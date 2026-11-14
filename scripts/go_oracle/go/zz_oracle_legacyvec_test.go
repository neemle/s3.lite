package cmd

// Scratch test (NOT part of go-src): byte vectors for tests/legacy_volume.rs. Reads real legacy xl.json documents from the
// legacy volume (ORACLE_DATA_DIR, built by oracle_run.sh legacy-prep legacy), records how the real Go code decodes them
// (getFileInfo / getAllFileInfoVersions through xlMetaV2.LoadOrConvert, plus the xl.meta bytes Go would persist for them),
// and records the output of the format.json migrations (formatErasureMigrate on a drive directory).
//   ORACLE_DATA_DIR=<root holding d1..d4> ORACLE_LEGACY_VEC_OUT=<file> go test -overlay overlay.json -run TestOracleLegacyVectors ./cmd/

import (
	"encoding/hex"
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
	"time"
)

type vecPart struct {
	Number     int    `json:"number"`
	ETag       string `json:"etag"`
	Size       int64  `json:"size"`
	ActualSize int64  `json:"actualSize"`
}

type vecSum struct {
	PartNumber int    `json:"part"`
	Algorithm  string `json:"algorithm"`
	Hash       string `json:"hash"`
}

type vecFI struct {
	Volume      string            `json:"volume"`
	Name        string            `json:"name"`
	VersionID   string            `json:"versionId"`
	IsLatest    bool              `json:"isLatest"`
	Deleted     bool              `json:"deleted"`
	DataDir     string            `json:"dataDir"`
	XLV1        bool              `json:"xlv1"`
	ModTime     string            `json:"modTime"`
	Size        int64             `json:"size"`
	Metadata    map[string]string `json:"metadata"`
	Parts       []vecPart         `json:"parts"`
	Algorithm   string            `json:"algorithm"`
	Data        int               `json:"data"`
	Parity      int               `json:"parity"`
	BlockSize   int64             `json:"blockSize"`
	Index       int               `json:"index"`
	Distrib     []int             `json:"distribution"`
	Checksums   []vecSum          `json:"checksums"`
	NumVersions int               `json:"numVersions"`
}

func vecOf(fi FileInfo) vecFI {
	v := vecFI{Volume: fi.Volume, Name: fi.Name, VersionID: fi.VersionID, IsLatest: fi.IsLatest, Deleted: fi.Deleted, DataDir: fi.DataDir,
		XLV1: fi.XLV1, ModTime: fi.ModTime.UTC().Format(time.RFC3339Nano), Size: fi.Size, Metadata: fi.Metadata, Algorithm: fi.Erasure.Algorithm,
		Data: fi.Erasure.DataBlocks, Parity: fi.Erasure.ParityBlocks, BlockSize: fi.Erasure.BlockSize, Index: fi.Erasure.Index,
		Distrib: fi.Erasure.Distribution, NumVersions: fi.NumVersions}
	for _, p := range fi.Parts {
		v.Parts = append(v.Parts, vecPart{p.Number, p.ETag, p.Size, p.ActualSize})
	}
	for _, c := range fi.Erasure.Checksums {
		v.Checksums = append(v.Checksums, vecSum{c.PartNumber, c.Algorithm.String(), hex.EncodeToString(c.Hash)})
	}
	return v
}

func TestOracleLegacyVectors(t *testing.T) {
	root, outp := os.Getenv("ORACLE_DATA_DIR"), os.Getenv("ORACLE_LEGACY_VEC_OUT")
	if root == "" || outp == "" {
		t.Skip("ORACLE_DATA_DIR / ORACLE_LEGACY_VEC_OUT not set")
	}
	type xlVec struct {
		Drive    string  `json:"drive"`
		Bucket   string  `json:"bucket"`
		Name     string  `json:"name"`
		XLJSON   string  `json:"xlJson"`
		FileInfo *vecFI  `json:"fileInfo,omitempty"`
		Versions []vecFI `json:"versions,omitempty"`
		XLMeta   string  `json:"xlMetaHex,omitempty"`
		Err      string  `json:"error,omitempty"`
	}
	var vecs []xlVec
	pick := []struct{ drive, bucket, name string }{
		{"d1", "plain", "large-300k"}, {"d3", "plain", "large-300k"}, {"d2", "plain", "mp-3parts"}, {"d1", "plain", "small-100"},
		{"d4", "plain", "small-1k"}, {"d1", "plain", "zero"}, {"d2", "plain", "meta-ascii"}, {"d3", "plain", "tagged"},
		{"d1", "plain", "storage-class"}, {"d1", "plain", "meta-raw-utf8"}, {"d1", "sse", "ssec-small"}, {"d2", "sse", "sses3-large"},
		{"d4", "plain", "folder/nested/file.bin"},
	}
	for _, p := range pick {
		buf, err := os.ReadFile(filepath.Join(root, p.drive, p.bucket, filepath.FromSlash(p.name), "xl.json"))
		if err != nil {
			t.Fatal(err)
		}
		v := xlVec{Drive: p.drive, Bucket: p.bucket, Name: p.name, XLJSON: string(buf)}
		fi, err := getFileInfo(buf, p.bucket, p.name, "", fileInfoOpts{})
		if err != nil {
			v.Err = err.Error()
		} else {
			x := vecOf(fi)
			v.FileInfo = &x
		}
		fivs, err := getAllFileInfoVersions(buf, p.bucket, p.name, true)
		if err == nil {
			for _, f := range fivs.Versions {
				v.Versions = append(v.Versions, vecOf(f))
			}
		}
		var xl xlMetaV2
		if err := xl.LoadOrConvert(buf); err == nil {
			if b, err := xl.AppendTo(nil); err == nil {
				v.XLMeta = hex.EncodeToString(b)
			}
		}
		vecs = append(vecs, v)
	}
	// hand written documents: what old releases wrote in other shapes, and invalid ones (Go says errFileCorrupt)
	docs := []struct{ name, doc string }{
		{"not json", `{"version":`},
		{"wrong format", `{"version":"1.0.1","format":"fs","erasure":{"data":2,"parity":2}}`},
		{"wrong version", `{"version":"2.0.0","format":"xl","erasure":{"data":2,"parity":2}}`},
		{"data<parity", `{"version":"1.0.1","format":"xl","erasure":{"data":1,"parity":2}}`},
		{"bad checksum algorithm", `{"version":"1.0.1","format":"xl","erasure":{"data":2,"parity":2,"checksum":[{"name":"part.1","algorithm":"md5","hash":""}]}}`},
		{"bad checksum hex", `{"version":"1.0.1","format":"xl","erasure":{"data":2,"parity":2,"checksum":[{"name":"part.1","algorithm":"highwayhash256S","hash":"zz"}]}}`},
		{"1.0.0 minimal", `{"version":"1.0.0","format":"xl","stat":{"size":3,"modTime":"2019-03-04T05:06:07.123456789Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":10485760,"index":1,"distribution":[1,2,3,4]},"minio":{"release":"x"},"meta":{"etag":"d41d8cd98f00b204e9800998ecf8427e"},"parts":[{"number":1,"name":"part.1","etag":"","size":3}]}`},
		{"sha256 checksum and hash", `{"version":"1.0.1","format":"xl","stat":{"size":3,"modTime":"2018-11-01T00:00:00Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":2,"parity":2,"blockSize":10485760,"index":3,"distribution":[3,4,1,2],"checksum":[{"name":"part.1","algorithm":"blake2b","hash":"00ff"}]},"minio":{"release":"x"},"meta":{"content-type":"text/plain"},"parts":[{"number":1,"name":"part.1","etag":"","size":3,"actualSize":3}]}`},
		{"no meta no parts", `{"version":"1.0.1","format":"xl","stat":{"size":0,"modTime":"2019-03-04T05:06:07Z"},"erasure":{"algorithm":"klauspost/reedsolomon/vandermonde","data":1,"parity":1,"blockSize":10485760,"index":1,"distribution":[1,2]}}`},
	}
	type docVec struct {
		Name     string `json:"name"`
		XLJSON   string `json:"xlJson"`
		Err      string `json:"error,omitempty"`
		FileInfo *vecFI `json:"fileInfo,omitempty"`
		XLMeta   string `json:"xlMetaHex,omitempty"`
	}
	var dvs []docVec
	for _, d := range docs {
		b := docVec{Name: d.name, XLJSON: d.doc}
		if fi, err := getFileInfo([]byte(d.doc), "bkt", "obj", "", fileInfoOpts{}); err != nil {
			b.Err = err.Error()
		} else {
			x := vecOf(fi)
			b.FileInfo = &x
			var xl xlMetaV2
			if err := xl.LoadOrConvert([]byte(d.doc)); err == nil {
				if mb, err := xl.AppendTo(nil); err == nil {
					b.XLMeta = hex.EncodeToString(mb)
				}
			}
		}
		dvs = append(dvs, b)
	}

	// format.json migrations
	type fmtVec struct {
		Name      string `json:"name"`
		Input     string `json:"input"`
		Output    string `json:"output,omitempty"`
		Err       string `json:"error,omitempty"`
		Multipart bool   `json:"multipartDirMovedAway"`
	}
	var fmts []fmtVec
	sets := `["9fda9dc5-898a-4bc9-af3d-72f3128280b5","f182e48f-447a-42a0-b661-c6d579248e7c","211e383e-c8df-49b5-9a25-415539c94ed7","00e999b5-6a3c-4d21-84b0-28b79b638feb"]`
	v1 := `{"version":"1","format":"xl","xl":{"version":"1","drive":"9fda9dc5-898a-4bc9-af3d-72f3128280b5","jbod":` + sets + `}}`
	v2 := `{"version":"1","format":"xl","id":"ec71db4e-b81d-4b28-b8b6-3882b0ba8a88","xl":{"version":"2","this":"9fda9dc5-898a-4bc9-af3d-72f3128280b5","sets":[` + sets + `],"distributionAlgo":"CRCMOD"}}`
	v3 := `{"version":"1","format":"xl","id":"ec71db4e-b81d-4b28-b8b6-3882b0ba8a88","xl":{"version":"3","this":"9fda9dc5-898a-4bc9-af3d-72f3128280b5","sets":[` + sets + `],"distributionAlgo":"SIPMOD+PARITY"}}`
	fsf := `{"version":"1","format":"fs","id":"6f1c5d1e-8c1b-4d3a-9a55-0d4f3a0b6a11","fs":{"version":"2"}}`
	for _, tc := range []struct{ name, in string }{
		{"v1", v1}, {"v2", v2}, {"v3", v3}, {"fs", fsf}, {"unknown xl version", `{"version":"1","format":"xl","xl":{"version":"9"}}`},
		{"badjson", `{`}, {"meta version 2", `{"version":"2","format":"xl","xl":{"version":"3"}}`},
		{"xl-single v2", `{"version":"1","format":"xl-single","xl":{"version":"2","this":"a","sets":[["a"]],"distributionAlgo":"CRCMOD"}}`},
	} {
		dir := t.TempDir()
		if err := os.MkdirAll(filepath.Join(dir, minioMetaBucket), 0o755); err != nil {
			t.Fatal(err)
		}
		os.MkdirAll(filepath.Join(dir, minioMetaMultipartBucket, "bkt", "obj"), 0o755)
		if err := os.WriteFile(filepath.Join(dir, minioMetaBucket, formatConfigFile), []byte(tc.in), 0o666); err != nil {
			t.Fatal(err)
		}
		f := fmtVec{Name: tc.name, Input: tc.in}
		data, _, err := formatErasureMigrate(dir)
		if err != nil {
			f.Err = strings.ReplaceAll(filepath.ToSlash(err.Error()), filepath.ToSlash(dir), "<drive>")
		} else {
			f.Output = string(data)
			disk, _ := os.ReadFile(filepath.Join(dir, minioMetaBucket, formatConfigFile))
			if string(disk) != string(data) {
				t.Fatalf("%s: returned format differs from the file on disk", tc.name)
			}
		}
		_, statErr := os.Stat(filepath.Join(dir, minioMetaMultipartBucket, "bkt", "obj"))
		f.Multipart = statErr != nil
		fmts = append(fmts, f)
	}
	doc := map[string]any{"xlJson": vecs, "documents": dvs, "formatMigrate": fmts}
	b, _ := json.MarshalIndent(doc, "", " ")
	if err := os.WriteFile(outp, b, 0o644); err != nil {
		t.Fatal(err)
	}
}
