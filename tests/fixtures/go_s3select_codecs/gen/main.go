package main

import (
	"bufio"
	"context"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"hash/crc32"
	"io"
	"os"
	"sort"
	"strings"

	"github.com/cosnicolaou/pbzip2"
	"github.com/klauspost/compress/zstd"
	"github.com/klauspost/pgzip"
	"github.com/pierrec/lz4/v4"
)

type counter struct {
	r io.Reader
	n int
}

func (c *counter) Read(p []byte) (int, error) {
	n, err := c.r.Read(p)
	c.n += n
	return n, err
}

func codec(k string) string {
	switch {
	case strings.HasPrefix(k, "g_") || strings.HasPrefix(k, "fl_"):
		return "gz"
	case strings.HasPrefix(k, "b_"):
		return "bz2"
	case strings.HasPrefix(k, "z") && !strings.HasPrefix(k, "zd_"):
		return "zst"
	case strings.HasPrefix(k, "l"):
		return "lz4"
	}
	return ""
}

func drain(r io.Reader) (int, uint32, string) {
	buf := make([]byte, 4096)
	h := crc32.NewIEEE()
	total := 0
	for {
		n, err := r.Read(buf)
		h.Write(buf[:n])
		total += n
		if err != nil {
			if err == io.EOF {
				return total, h.Sum32(), "EOF"
			}
			return total, h.Sum32(), err.Error()
		}
	}
}

func main() {
	raw, _ := os.ReadFile(os.Args[1])
	var fx struct {
		Objects map[string]string `json:"objects"`
	}
	json.Unmarshal(raw, &fx)
	var keys []string
	for k := range fx.Objects {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	w := bufio.NewWriter(os.Stdout)
	defer w.Flush()
	for _, k := range keys {
		c := codec(k)
		if c == "" {
			continue
		}
		data, _ := base64.StdEncoding.DecodeString(fx.Objects[k])
		src := &counter{r: strings.NewReader(string(data))}
		var total int
		var sum uint32
		var errs string
		switch c {
		case "gz":
			z, err := pgzip.NewReader(src)
			if err != nil {
				errs = "NEW:" + err.Error()
			} else {
				total, sum, errs = drain(z)
			}
		case "lz4":
			total, sum, errs = drain(lz4.NewReader(src))
		case "zst":
			z, err := zstd.NewReader(src, zstd.WithDecoderConcurrency(2), zstd.WithDecoderMaxWindow(64<<20))
			if err != nil {
				errs = "NEW:" + err.Error()
			} else {
				total, sum, errs = drain(z)
				z.Close()
			}
		case "bz2":
			total, sum, errs = drain(pbzip2.NewReader(context.Background(), src, pbzip2.DecompressionOptions(pbzip2.BZConcurrency(2))))
		}
		fmt.Fprintf(w, "%s\t%s\t%d\t%08x\t%d\t%s\n", k, c, total, sum, src.n, strings.ReplaceAll(errs, "\n", " "))
	}
}
