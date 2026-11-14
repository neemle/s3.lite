package cmd

// Scratch test (NOT part of go-src): turns the objects of the given buckets of a 4 drive Go export into the layout of releases
// before 2020 (xl.json + part.N next to it, no xl.meta, no data dir, inline objects become real part.1 files), with the real
// Go types decoding the existing xl.meta. The xl.json documents are written with a local struct that mirrors what those releases
// wrote (ObjectPartInfo without modTime, statInfo, checksum hash omitted or empty), not with the current struct.
//   ORACLE_DATA_DIR=<root holding d1..dN> ORACLE_LEGACY_BUCKETS=plain,sse go test -overlay overlay.json -run TestOracleMakeLegacy ./cmd/

import (
	"encoding/json"
	"fmt"
	"hash/crc32"
	"os"
	"path/filepath"
	"sort"
	"strings"
	"testing"
	"time"
)

type oracleLegacyPart struct {
	Number     int    `json:"number"`
	Name       string `json:"name"`
	ETag       string `json:"etag"`
	Size       int64  `json:"size"`
	ActualSize int64  `json:"actualSize"`
}

type oracleLegacySum struct {
	Name      string `json:"name"`
	Algorithm string `json:"algorithm"`
	Hash      *string `json:"hash,omitempty"` // nil: key absent, pointer to "": "hash":""
}

type oracleLegacyXL struct {
	Version string `json:"version"`
	Format  string `json:"format"`
	Stat    struct {
		Size    int64     `json:"size"`
		ModTime time.Time `json:"modTime"`
	} `json:"stat"`
	Erasure struct {
		Algorithm    string            `json:"algorithm"`
		Data         int               `json:"data"`
		Parity       int               `json:"parity"`
		BlockSize    int64             `json:"blockSize"`
		Index        int               `json:"index"`
		Distribution []int             `json:"distribution"`
		Checksum     []oracleLegacySum `json:"checksum"`
	} `json:"erasure"`
	Minio struct {
		Release string `json:"release"`
	} `json:"minio"`
	Meta  map[string]string  `json:"meta"`
	Parts []oracleLegacyPart `json:"parts"`
}

func TestOracleMakeLegacy(t *testing.T) {
	root := os.Getenv("ORACLE_DATA_DIR")
	buckets := os.Getenv("ORACLE_LEGACY_BUCKETS")
	if root == "" || buckets == "" {
		t.Skip("ORACLE_DATA_DIR / ORACLE_LEGACY_BUCKETS not set")
	}
	only := map[string]bool{}
	for _, n := range strings.Split(os.Getenv("ORACLE_LEGACY_ONLY"), ",") {
		if n != "" {
			only[n] = true
		}
	}
	drives, _ := filepath.Glob(filepath.Join(root, "d*"))
	sort.Strings(drives)
	converted := 0
	for _, drive := range drives {
		for _, bucket := range strings.Split(buckets, ",") {
			bdir := filepath.Join(drive, bucket)
			var metas []string
			filepath.Walk(bdir, func(p string, info os.FileInfo, err error) error {
				if err == nil && !info.IsDir() && info.Name() == "xl.meta" {
					metas = append(metas, p)
				}
				return nil
			})
			for _, p := range metas {
				buf, err := os.ReadFile(p)
				if err != nil {
					t.Fatal(err)
				}
				var xl xlMetaV2
				if err := xl.Load(buf); err != nil {
					t.Fatalf("%s: %v", p, err)
				}
				odir := filepath.Dir(p)
				if len(only) > 0 && !only[filepath.Base(odir)] {
					continue
				}
				name := strings.TrimPrefix(filepath.ToSlash(odir), filepath.ToSlash(bdir)+"/")
				fi, err := xl.ToFileInfo(bucket, name, "", false, true)
				if err != nil || fi.Deleted || len(xl.versions) != 1 {
					t.Logf("skip %s (versions=%d err=%v)", p, len(xl.versions), err)
					continue
				}
				if fi.TransitionStatus != "" {
					continue
				}
				var out oracleLegacyXL
				out.Version, out.Format = "1.0.1", "xl"
				out.Stat.Size, out.Stat.ModTime = fi.Size, fi.ModTime
				out.Erasure.Algorithm = "klauspost/reedsolomon/vandermonde"
				out.Erasure.Data, out.Erasure.Parity = fi.Erasure.DataBlocks, fi.Erasure.ParityBlocks
				out.Erasure.BlockSize = fi.Erasure.BlockSize
				if fi.Size <= 1<<20 && crc32.ChecksumIEEE([]byte(bucket+"/"+name))%2 == 0 {
					out.Erasure.BlockSize = 10 << 20 // blockSizeV1 of old releases; a single block either way
				}
				out.Erasure.Index, out.Erasure.Distribution = fi.Erasure.Index, fi.Erasure.Distribution
				out.Minio.Release = "RELEASE.2019-12-17T23-16-33Z"
				out.Meta = fi.Metadata
				withHash := crc32.ChecksumIEEE([]byte(name))%2 == 0
				parts := fi.Parts
				if len(parts) == 0 && fi.Size > 0 {
					parts = []ObjectPartInfo{{Number: 1, Size: fi.Size, ActualSize: fi.Size}}
				}
				for _, pt := range parts {
					out.Parts = append(out.Parts, oracleLegacyPart{Number: pt.Number, Name: fmt.Sprintf("part.%d", pt.Number), Size: pt.Size, ActualSize: pt.ActualSize})
					cs := oracleLegacySum{Name: fmt.Sprintf("part.%d", pt.Number), Algorithm: "highwayhash256S"}
					if withHash {
						empty := ""
						cs.Hash = &empty
					}
					out.Erasure.Checksum = append(out.Erasure.Checksum, cs)
				}
				// data files: next to xl.json
				if inline := xl.data.find(nullVersionID); len(inline) > 0 {
					if err := os.WriteFile(filepath.Join(odir, "part.1"), inline, 0o644); err != nil {
						t.Fatal(err)
					}
				} else if fi.DataDir != "" {
					dd := filepath.Join(odir, fi.DataDir)
					ents, err := os.ReadDir(dd)
					if err != nil && !os.IsNotExist(err) { // zero byte objects have a data dir name but no files
						t.Fatal(err)
					}
					for _, e := range ents {
						if err := os.Rename(filepath.Join(dd, e.Name()), filepath.Join(odir, e.Name())); err != nil {
							t.Fatal(err)
						}
					}
					os.Remove(dd)
				}
				doc, err := json.Marshal(&out)
				if err != nil {
					t.Fatal(err)
				}
				if err := os.WriteFile(filepath.Join(odir, "xl.json"), doc, 0o644); err != nil {
					t.Fatal(err)
				}
				os.Remove(p)
				converted++
			}
		}
	}
	t.Logf("converted %d xl.meta files to xl.json", converted)
}
