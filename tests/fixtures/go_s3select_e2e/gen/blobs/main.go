package main

import (
	"bytes"
	"encoding/base64"
	"encoding/binary"
	"encoding/json"
	"fmt"
	"math/rand"
	"os"
	"sort"

	"github.com/klauspost/compress/s2"
	"github.com/klauspost/compress/zstd"
	"github.com/pierrec/lz4/v4"
)

var csv = []byte("a,b,c\n1,2,x\n3,4,y\n5,,z\n\"q,1\",7,\"he said \"\"hi\"\"\"\n")

var out = map[string][]byte{}

func flip(b []byte, i int) []byte {
	c := append([]byte{}, b...)
	if i < 0 {
		i = len(c) + i
	}
	c[i] ^= 0x5a
	return c
}

// rows makes a CSV of n records out of a small vocabulary with a period of 960 records: compressible, so that a several
// block frame stays small. The seed is only there to tell the objects apart.
func rows(n int, seed int64) []byte {
	words := []string{"alpha", "beta", "gamma", "delta", "eps", "zeta", "eta", "theta"}
	var b bytes.Buffer
	b.WriteString("a,b,c\n")
	for i := 0; i < n; i++ {
		fmt.Fprintf(&b, "%d,%s,%d\n", i%64, words[(i/3+i%5)%8], (i*7)%8)
	}
	return b.Bytes()
}

func zst(data []byte, opts ...zstd.EOption) []byte {
	var zb bytes.Buffer
	zw, _ := zstd.NewWriter(&zb, append([]zstd.EOption{zstd.WithEncoderConcurrency(1)}, opts...)...)
	zw.Write(data)
	zw.Close()
	return zb.Bytes()
}

func l4(data []byte, opts ...lz4.Option) []byte {
	var lb bytes.Buffer
	lw := lz4.NewWriter(&lb)
	_ = lw.Apply(opts...)
	lw.Write(data)
	lw.Close()
	return lb.Bytes()
}

// variants adds the blob cut at a spread of offsets and with single bytes changed at a spread of offsets.
func variants(name string, z []byte) {
	out[name] = z
	cuts := map[int]bool{}
	for _, c := range []int{1, 3, 5, 8, 13, len(z) / 8, len(z) / 4, len(z) / 2, len(z) * 3 / 4,
		len(z) - 8, len(z) - 6, len(z) - 5, len(z) - 4, len(z) - 3, len(z) - 1} {
		if c > 0 && c < len(z) {
			cuts[c] = true
		}
	}
	var cs []int
	for c := range cuts {
		cs = append(cs, c)
	}
	sort.Ints(cs)
	for _, c := range cs {
		out[fmt.Sprintf("%s.cut%d", name, c)] = z[:c]
	}
	flips := map[int]bool{}
	for _, f := range []int{0, 5, 6, 8, 10, 12, len(z) / 4, len(z) / 2, len(z) * 3 / 4,
		len(z) - 8, len(z) - 6, len(z) - 5, len(z) - 4, len(z) - 3, len(z) - 2, len(z) - 1} {
		if f >= 0 && f < len(z) {
			flips[f] = true
		}
	}
	var fs []int
	for f := range flips {
		fs = append(fs, f)
	}
	sort.Ints(fs)
	for _, f := range fs {
		out[fmt.Sprintf("%s.flip%d", name, f)] = flip(z, f)
	}
}

func skippable(n int) []byte {
	b := make([]byte, 8+n)
	binary.LittleEndian.PutUint32(b, 0x184D2A53)
	binary.LittleEndian.PutUint32(b[4:], uint32(n))
	return b
}

func zstdBlobs() {
	small := zst(csv)
	out["data.csv.zst"] = small
	out["trunc.csv.zst"] = small[:len(small)-6]
	out["trunc5.csv.zst"] = small[:5]
	out["magic.csv.zst"] = flip(small, 0)
	out["flip.csv.zst"] = flip(small, len(small)/2)
	out["flipcrc.csv.zst"] = flip(small, -2)
	big := rows(14000, 1)
	variants("zbig", zst(big))
	variants("zsmall", zst(rows(60, 2)))
	variants("zncrc", zst(rows(3000, 3), zstd.WithEncoderCRC(false)))
	out["zbest"] = zst(rows(400, 4), zstd.WithEncoderLevel(zstd.SpeedBestCompression))
	rnd := rand.New(rand.NewSource(9))
	noise := make([]byte, 3000)
	for i := range noise {
		noise[i] = byte('a' + rnd.Intn(26))
		if i%7 == 6 {
			noise[i] = ','
		}
		if i%31 == 30 {
			noise[i] = '\n'
		}
	}
	variants("znoise", zst(noise, zstd.WithEncoderLevel(zstd.SpeedFastest)))
	variants("zrle", zst(bytes.Repeat([]byte("a"), 20000)))
	two := append(append([]byte{}, zst(rows(30, 6))...), zst(rows(30, 7))...)
	variants("ztwo", two)
	out["zskip"] = append(append(skippable(5), make([]byte, 0)...), zst(rows(30, 8))...)
	out["zskip_only"] = skippable(5)
	out["zskip_cut"] = append(zst(rows(30, 8)), skippable(9)[:6]...)
	out["ztrail_zero"] = append(zst(rows(30, 8)), 0, 0, 0, 0)
	out["ztrail_two"] = append(zst(rows(30, 8)), 0x28, 0xb5)
	out["ztrail_junk"] = append(zst(rows(30, 8)), []byte("junkjunk")...)
	out["ztrail_magic"] = append(zst(rows(30, 8)), 0x28, 0xb5, 0x2f, 0xfd)
}

func lz4Blobs() {
	big := rows(14000, 11)
	variants("lbig", l4(big, lz4.BlockSizeOption(lz4.Block64Kb)))
	variants("lbck", l4(rows(9000, 12), lz4.BlockSizeOption(lz4.Block64Kb), lz4.BlockChecksumOption(true)))
	variants("lncs", l4(rows(3000, 13), lz4.ChecksumOption(false), lz4.BlockSizeOption(lz4.Block64Kb)))
	variants("lsize", l4(rows(500, 14), lz4.SizeOption(uint64(len(rows(500, 14))))))
	variants("lsmall", l4(rows(40, 15)))
	out["lhc"] = l4(rows(2000, 16), lz4.CompressionLevelOption(lz4.Level9), lz4.BlockSizeOption(lz4.Block64Kb), lz4.BlockChecksumOption(true))
	two := append(append([]byte{}, l4(rows(30, 17))...), l4(rows(30, 18))...)
	variants("ltwo", two)
	rnd := rand.New(rand.NewSource(19))
	noise := make([]byte, 3000)
	for i := range noise {
		noise[i] = byte('a' + rnd.Intn(26))
		if i%7 == 6 {
			noise[i] = ','
		}
		if i%31 == 30 {
			noise[i] = '\n'
		}
	}
	variants("lnoise", l4(noise, lz4.BlockSizeOption(lz4.Block64Kb)))
	out["llegacy"] = l4(rows(2000, 20), lz4.LegacyOption(true))
	out["lskip"] = append(skippable(5), l4(rows(30, 21))...)
	out["ltrail_zero"] = append(l4(rows(30, 22)), 0, 0, 0, 0)
	out["ltrail_two"] = append(l4(rows(30, 22)), 0x04, 0x22)
	out["ltrail_junk"] = append(l4(rows(30, 22)), []byte("junkjunk")...)
	out["ltrail_magic"] = append(l4(rows(30, 22)), 0x04, 0x22, 0x4d, 0x18)
	l := l4(csv)
	out["data.csv.lz4"] = l
	out["trunc.csv.lz4"] = l[:len(l)-6]
	out["magic.csv.lz4"] = flip(l, 0)
	out["flip.csv.lz4"] = flip(l, len(l)/2)
}

func s2Blobs() {
	var sb bytes.Buffer
	sw := s2.NewWriter(&sb)
	sw.Write(csv)
	sw.Close()
	s := sb.Bytes()
	out["data.csv.s2"] = s
	out["trunc.csv.s2"] = s[:len(s)-6]
	out["magic.csv.s2"] = flip(s, 0)
	out["flip.csv.s2"] = flip(s, len(s)/2)
	var nb bytes.Buffer
	nw := s2.NewWriter(&nb, s2.WriterSnappyCompat())
	nw.Write(csv)
	nw.Close()
	n := nb.Bytes()
	out["data.csv.snappy"] = n
	out["trunc.csv.snappy"] = n[:len(n)-6]
	out["flip.csv.snappy"] = flip(n, len(n)/2)
}

func main() {
	zstdBlobs()
	lz4Blobs()
	s2Blobs()
	enc := map[string]string{}
	for k, v := range out {
		enc[k] = base64.StdEncoding.EncodeToString(v)
	}
	json.NewEncoder(os.Stdout).Encode(enc)
}
