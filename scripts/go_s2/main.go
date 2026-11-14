// Command go_s2 produces and verifies compression test vectors with the exact Go libraries that s3.lite
// uses (klauspost/compress s2, zstd, gzip; golang/snappy). It is run by scripts/gen_go_s2.sh inside the
// golang container and never ships in the product.
//
//	go_s2 gen    <outdir>   write fixtures + manifest.json (decoded by tests/golden_s2.rs)
//	go_s2 verify <dir>      decode everything listed in <dir>/rust_manifest.json (written by tests/golden_s2.rs)
package main

import (
	"bytes"
	"crypto/sha256"
	"encoding/binary"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"io"
	"math/rand"
	"os"
	"path/filepath"
	"strings"

	"github.com/golang/snappy"
	"github.com/klauspost/compress/gzip"
	"github.com/klauspost/compress/s2"
	"github.com/klauspost/compress/zstd"
)

// ---------------------------------------------------------------------------------------------
// deterministic plain data (mirrored in tests/golden_s2.rs)
// ---------------------------------------------------------------------------------------------

type sm struct{ s uint64 }

func (r *sm) next() uint64 {
	r.s += 0x9E3779B97F4A7C15
	z := r.s
	z = (z ^ (z >> 30)) * 0xBF58476D1CE4E5B9
	z = (z ^ (z >> 27)) * 0x94D049BB133111EB
	return z ^ (z >> 31)
}

const wordList = "the of and to in is that it was for on are as with his they at be this from have or by one had not but what all were when we there can an your which their said if do will each about how up out them then she many some so these would other into has more her two like him see time could no make than first been its who now people my made over did down only way find use may water long little very after words called just where most know get through back much before go good new write our me man too any day same right look think also around another came come work three word must because does part even place well such here take why things help put years different away again off went old number great tell men say small every found still between name should home big give air line set own under read last never us left end along while might next sound below saw something thought both few those always looked show large often together asked house don't world going want school important until form food keep children feet land side without boy once animals life enough took sometimes four head above kind began almost live page got earth need far hand high year mother light country father let night picture being study second soon story since white ever paper hard near sentence better best across during today however sure knew it's try told young sun thing whole hear example heard several change answer room sea against top turned learn point city play toward five using himself usually"

func genRandom(n int, seed uint64) []byte {
	r := sm{seed}
	b := make([]byte, 0, n+8)
	for len(b) < n {
		var t [8]byte
		binary.LittleEndian.PutUint64(t[:], r.next())
		b = append(b, t[:]...)
	}
	return b[:n]
}

func genText(n int, seed uint64) []byte { return genTextV(n, seed, 64) }

// genTextV generates words drawn from the first vocab words of the list.
func genTextV(n int, seed uint64, vocab uint64) []byte {
	words := strings.Fields(wordList)[:64]
	r := sm{seed}
	b := make([]byte, 0, n+16)
	for len(b) < n {
		b = append(b, words[r.next()%vocab]...)
		if r.next()%16 == 0 {
			b = append(b, ".\n"...)
		} else {
			b = append(b, ' ')
		}
	}
	return b[:n]
}

func genRepeat(n int, seed uint64, seg int) []byte {
	s := genRandom(seg, seed)
	b := make([]byte, 0, n+seg)
	for len(b) < n {
		b = append(b, s...)
	}
	return b[:n]
}

func genMixed(n int, seed uint64) []byte {
	b := make([]byte, 0, n+100000)
	i := uint64(0)
	for len(b) < n {
		switch i % 3 {
		case 0:
			b = append(b, genRandom(300, seed+i)...)
		case 1:
			b = append(b, genTextV(6000, seed+i, 4)...)
		default:
			b = append(b, genRepeat(20000, seed+i, 777)...)
		}
		i++
	}
	return b[:n]
}

// Plain describes deterministic input data.
type Plain struct {
	Gen  string `json:"gen"`
	Size int    `json:"size"`
	Seed uint64 `json:"seed"`
	Seg  int    `json:"seg,omitempty"`
}

func (p Plain) Bytes() []byte {
	switch p.Gen {
	case "random":
		return genRandom(p.Size, p.Seed)
	case "text":
		return genText(p.Size, p.Seed)
	case "repeat":
		return genRepeat(p.Size, p.Seed, p.Seg)
	case "mixed":
		return genMixed(p.Size, p.Seed)
	}
	panic("unknown gen " + p.Gen)
}

func sha(b []byte) string { h := sha256.Sum256(b); return hex.EncodeToString(h[:]) }

// ---------------------------------------------------------------------------------------------
// manifest
// ---------------------------------------------------------------------------------------------

type FindCheck struct {
	Offset       int64 `json:"offset"`
	CompressedAt int64 `json:"compressed"`
	UncompAt     int64 `json:"uncompressed"`
}

type Case struct {
	Name   string `json:"name"`
	Kind   string `json:"kind"` // s2stream, snappystream, s2block, snappyblock, zstd, gzip
	File   string `json:"file"`
	Plain  Plain  `json:"plain"`
	SHA256 string `json:"sha256"`
	Opts   string `json:"opts"`
	// Index (s2stream only): Go's CloseIndex output, full and as stored by s3.lite (RemoveIndexHeaders).
	IndexFile         string      `json:"index_file,omitempty"`
	IndexStrippedFile string      `json:"index_stripped_file,omitempty"`
	IndexTotalUncomp  int64       `json:"index_total_uncompressed,omitempty"`
	IndexTotalComp    int64       `json:"index_total_compressed,omitempty"`
	Finds             []FindCheck `json:"finds,omitempty"`
	// Stream carries a trailing index chunk (WriterAddIndex).
	TrailingIndex bool `json:"trailing_index,omitempty"`
}

type Manifest struct {
	Generator string `json:"generator"`
	Cases     []Case `json:"cases"`
}

func must(err error) {
	if err != nil {
		panic(err)
	}
}

func write(dir, name string, b []byte) {
	must(os.WriteFile(filepath.Join(dir, name), b, 0o644))
}

// padRand is the deterministic padding source (s3.lite uses math/rand seeded by time).
func padRand() io.Reader { return rand.New(rand.NewSource(1)) }

func compress(plain []byte, opts ...s2.WriterOption) ([]byte, []byte) {
	var out bytes.Buffer
	w := s2.NewWriter(&out, opts...)
	// io.Copy exactly like s3.lite's newS2CompressReader.
	_, err := io.Copy(w, io.LimitReader(bytes.NewReader(plain), int64(len(plain))))
	must(err)
	idx, err := w.CloseIndex()
	must(err)
	return out.Bytes(), idx
}

func finds(idx []byte, total int64) (*s2.Index, []FindCheck) {
	var ix s2.Index
	_, err := ix.Load(idx)
	must(err)
	var fc []FindCheck
	for _, off := range []int64{0, 1, 1 << 20, 1<<20 + 5, 2<<20 + 511, total / 2, total - 1, total / 3 * 2} {
		if off < 0 || off >= total {
			continue
		}
		c, u, err := ix.Find(off)
		must(err)
		fc = append(fc, FindCheck{Offset: off, CompressedAt: c, UncompAt: u})
	}
	return &ix, fc
}

func gen(dir string) {
	must(os.MkdirAll(dir, 0o755))
	var m Manifest
	m.Generator = "scripts/go_s2/main.go (klauspost/compress v1.20.4, golang/snappy v1.0.0)"

	add := func(c Case, data []byte) {
		c.File = c.Name + map[string]string{"s2stream": ".s2", "snappystream": ".sz", "s2block": ".s2b", "snappyblock": ".szb", "zstd": ".zst", "gzip": ".gz"}[c.Kind]
		c.SHA256 = sha(c.Plain.Bytes())
		write(dir, c.File, data)
		m.Cases = append(m.Cases, c)
	}

	srvOpts := []s2.WriterOption{s2.WriterBetterCompression()} // compressOpts on amd64
	type sc struct {
		name  string
		plain Plain
		opts  []s2.WriterOption
		desc  string
		index bool
		trail bool
	}
	pad := func(o ...s2.WriterOption) []s2.WriterOption {
		return append([]s2.WriterOption{s2.WriterPadding(256), s2.WriterPaddingSrc(padRand())}, o...)
	}
	cases := []sc{
		{name: "empty_ref", plain: Plain{"text", 0, 1, 0}, opts: srvOpts, desc: "s3.lite opts, empty input"},
		{name: "tiny1_ref", plain: Plain{"random", 1, 2, 0}, opts: srvOpts, desc: "s3.lite opts"},
		{name: "tiny17_ref", plain: Plain{"text", 17, 3, 0}, opts: srvOpts, desc: "s3.lite opts"},
		{name: "tiny100_ref", plain: Plain{"text", 100, 4, 0}, opts: srvOpts, desc: "s3.lite opts"},
		{name: "text100k_fast", plain: Plain{"text", 100_000, 5, 0}, desc: "default (fast) level"},
		{name: "text100k_ref", plain: Plain{"text", 100_000, 5, 0}, opts: srvOpts, desc: "s3.lite opts (WriterBetterCompression)"},
		{name: "text100k_best", plain: Plain{"text", 100_000, 5, 0}, opts: []s2.WriterOption{s2.WriterBestCompression()}, desc: "WriterBestCompression"},
		{name: "text100k_snappycompat", plain: Plain{"text", 100_000, 5, 0}, opts: []s2.WriterOption{s2.WriterSnappyCompat()}, desc: "WriterSnappyCompat"},
		{name: "random66k_ref", plain: Plain{"random", 66_000, 6, 0}, opts: srvOpts, desc: "incompressible: uncompressed chunks"},
		{name: "mixed2200k_ref", plain: Plain{"mixed", 2_200_000, 7, 0}, opts: srvOpts, desc: "s3.lite opts, >2 blocks, index", index: true},
		{name: "mixed900k_fast", plain: Plain{"mixed", 900_000, 7, 0}, desc: "fast level, index", index: true},
		{name: "mixed900k_best", plain: Plain{"mixed", 900_000, 7, 0}, opts: []s2.WriterOption{s2.WriterBestCompression()}, desc: "best level, index", index: true},
		{name: "mixed900k_snappycompat", plain: Plain{"mixed", 900_000, 7, 0}, opts: []s2.WriterOption{s2.WriterSnappyCompat()}, desc: "snappy compat (sNaPpY id)", index: true},
		{name: "mixed1100k_pad256", plain: Plain{"mixed", 1_100_000, 7, 0}, opts: pad(srvOpts...), desc: "s3.lite encrypted opts: padding 256, index has TotalCompressed=-1", index: true},
		{name: "tiny100_pad256", plain: Plain{"text", 100, 4, 0}, opts: pad(srvOpts...), desc: "s3.lite encrypted opts, tiny"},
		{name: "mixed900k_conc1", plain: Plain{"mixed", 900_000, 7, 0}, opts: append([]s2.WriterOption{s2.WriterConcurrency(1)}, srvOpts...), desc: "concurrency 1", index: true},
		{name: "mixed40k_uncompressed", plain: Plain{"mixed", 40_000, 7, 0}, opts: []s2.WriterOption{s2.WriterUncompressed()}, desc: "WriterUncompressed", index: true},
		{name: "repeat1m_ref", plain: Plain{"repeat", 1_000_000, 8, 70_000}, opts: srvOpts, desc: "70000 byte period x14: long copy offsets (copy4)", index: true},
		{name: "repeat3m_block4m", plain: Plain{"repeat", 3_000_000, 9, 1000}, opts: []s2.WriterOption{s2.WriterBlockSize(4 << 20), s2.WriterBetterCompression()}, desc: "4MiB block, 1000 byte period (long repeats)"},
		{name: "mixed600k_meta128k", plain: Plain{"mixed", 600_000, 10, 0}, opts: []s2.WriterOption{s2.WriterBlockSize(128 << 10), s2.WriterConcurrency(2)}, desc: "metacache writer options"},
		{name: "mixed1100k_addindex", plain: Plain{"mixed", 1_100_000, 7, 0}, opts: append([]s2.WriterOption{s2.WriterAddIndex()}, srvOpts...), desc: "WriterAddIndex: trailing index chunk", index: true, trail: true},
		{name: "mixed200k_blk4k", plain: Plain{"mixed", 200_000, 11, 0}, opts: []s2.WriterOption{s2.WriterBlockSize(4 << 10)}, desc: "4KiB blocks (index reduce)", index: true},
	}
	for _, c := range cases {
		plain := c.plain.Bytes()
		out, idx := compress(plain, c.opts...)
		cs := Case{Name: c.name, Kind: "s2stream", Plain: c.plain, Opts: c.desc, TrailingIndex: c.trail}
		if strings.Contains(c.name, "snappycompat") {
			cs.Kind = "s2stream" // still decodable by s2; sNaPpY identifier is part of the stream
		}
		if c.index && len(idx) > 0 {
			ix, fc := finds(idx, int64(len(plain)))
			cs.IndexFile = c.name + ".idx"
			cs.IndexStrippedFile = c.name + ".idx.stripped"
			write(dir, cs.IndexFile, idx)
			stripped := s2.RemoveIndexHeaders(idx)
			if stripped == nil {
				panic("RemoveIndexHeaders returned nil for " + c.name)
			}
			write(dir, cs.IndexStrippedFile, stripped)
			cs.IndexTotalUncomp = ix.TotalUncompressed
			cs.IndexTotalComp = ix.TotalCompressed
			cs.Finds = fc
		}
		add(cs, out)
	}

	// Stream with a user skippable chunk in the middle and a trailing padding chunk.
	{
		p := Plain{"mixed", 400_000, 12, 0}
		plain := p.Bytes()
		var out bytes.Buffer
		w := s2.NewWriter(&out, s2.WriterBlockSize(64<<10), s2.WriterConcurrency(1))
		_, err := w.Write(plain[:200_000])
		must(err)
		must(w.Flush())
		must(w.AddSkippableBlock(0x80, []byte("user skippable chunk")))
		must(w.AddSkippableBlock(0xfe, bytes.Repeat([]byte{7}, 100)))
		_, err = w.Write(plain[200_000:])
		must(err)
		must(w.Close())
		add(Case{Name: "mixed400k_skippable", Kind: "s2stream", Plain: p, Opts: "user skippable (0x80) + padding (0xfe) chunks between blocks"}, out.Bytes())
	}

	// golang/snappy streams (sNaPpY framing, as written by Snappy-based tools).
	for _, p := range []Plain{{"text", 100_000, 13, 0}, {"random", 30_000, 14, 0}, {"mixed", 300_000, 15, 0}} {
		var out bytes.Buffer
		w := snappy.NewBufferedWriter(&out)
		_, err := w.Write(p.Bytes())
		must(err)
		must(w.Close())
		add(Case{Name: fmt.Sprintf("snappy_%s%d", p.Gen, p.Size/1000), Kind: "snappystream", Plain: p, Opts: "golang/snappy NewBufferedWriter"}, out.Bytes())
	}

	// Block format (queue store events use s2.Encode / s2.Decode).
	blocks := []Plain{{"text", 0, 1, 0}, {"text", 100, 16, 0}, {"random", 5000, 17, 0}, {"text", 100_000, 18, 0}, {"repeat", 1_000_000, 19, 70_000}, {"repeat", 3_000_000, 19, 1000}, {"mixed", 200_000, 20, 0}}
	for _, p := range blocks {
		b := p.Bytes()
		if p.Seg != 70_000 { // fast encoder cannot reach back 70000 bytes: output would be ~1MB
			add(Case{Name: fmt.Sprintf("block_encode_%s%d", p.Gen, p.Size), Kind: "s2block", Plain: p, Opts: "s2.Encode"}, s2.Encode(nil, b))
		}
		add(Case{Name: fmt.Sprintf("block_better_%s%d", p.Gen, p.Size), Kind: "s2block", Plain: p, Opts: "s2.EncodeBetter"}, s2.EncodeBetter(nil, b))
		add(Case{Name: fmt.Sprintf("block_best_%s%d", p.Gen, p.Size), Kind: "s2block", Plain: p, Opts: "s2.EncodeBest"}, s2.EncodeBest(nil, b))
		if len(b) <= 1<<16 {
			add(Case{Name: fmt.Sprintf("block_snappylib_%s%d", p.Gen, p.Size), Kind: "snappyblock", Plain: p, Opts: "golang/snappy Encode"}, snappy.Encode(nil, b))
			add(Case{Name: fmt.Sprintf("block_s2snappy_%s%d", p.Gen, p.Size), Kind: "snappyblock", Plain: p, Opts: "s2.EncodeSnappy"}, s2.EncodeSnappy(nil, b))
		}
	}

	// zstd as used by the data usage cache (SpeedFastest, 1MiB window, concurrency 2) and defaults.
	zs := []struct {
		name string
		p    Plain
		opts []zstd.EOption
		desc string
	}{
		{"zstd_usagecache", Plain{"mixed", 200_000, 21, 0}, []zstd.EOption{zstd.WithEncoderLevel(zstd.SpeedFastest), zstd.WithWindowSize(1 << 20), zstd.WithEncoderConcurrency(2)}, "data-usage-cache options"},
		{"zstd_default", Plain{"text", 100_000, 22, 0}, nil, "defaults (peer-rest / update / untar)"},
		{"zstd_best", Plain{"mixed", 150_000, 23, 0}, []zstd.EOption{zstd.WithEncoderLevel(zstd.SpeedBestCompression)}, "best level"},
		{"zstd_empty", Plain{"text", 0, 24, 0}, nil, "empty frame"},
	}
	for _, z := range zs {
		var out bytes.Buffer
		w, err := zstd.NewWriter(&out, z.opts...)
		must(err)
		_, err = w.Write(z.p.Bytes())
		must(err)
		must(w.Close())
		add(Case{Name: z.name, Kind: "zstd", Plain: z.p, Opts: z.desc}, out.Bytes())
	}

	// gzip (klauspost) including a multi-member file.
	{
		p := Plain{"text", 100_000, 25, 0}
		var out bytes.Buffer
		w := gzip.NewWriter(&out)
		_, err := w.Write(p.Bytes())
		must(err)
		must(w.Close())
		add(Case{Name: "gzip_default", Kind: "gzip", Plain: p, Opts: "klauspost gzip default"}, out.Bytes())

		var out2 bytes.Buffer
		w2, err := gzip.NewWriterLevel(&out2, gzip.BestCompression)
		must(err)
		_, err = w2.Write(p.Bytes()[:60_000])
		must(err)
		must(w2.Close())
		w3 := gzip.NewWriter(&out2)
		_, err = w3.Write(p.Bytes()[60_000:])
		must(err)
		must(w3.Close())
		add(Case{Name: "gzip_multimember", Kind: "gzip", Plain: p, Opts: "two members (best + default)"}, out2.Bytes())
	}

	b, err := json.MarshalIndent(m, "", " ")
	must(err)
	write(dir, "manifest.json", append(b, '\n'))
	fmt.Printf("wrote %d cases to %s\n", len(m.Cases), dir)
}

// ---------------------------------------------------------------------------------------------
// verify: Go decodes what Rust produced
// ---------------------------------------------------------------------------------------------

func verify(dir string) {
	raw, err := os.ReadFile(filepath.Join(dir, "rust_manifest.json"))
	must(err)
	var m Manifest
	must(json.Unmarshal(raw, &m))
	fail := 0
	check := func(c Case, err error) {
		if err != nil {
			fail++
			fmt.Printf("FAIL %-44s %s: %v\n", c.Name, c.Opts, err)
		} else {
			fmt.Printf("ok   %-44s %s\n", c.Name, c.Opts)
		}
	}
	for _, c := range m.Cases {
		data, err := os.ReadFile(filepath.Join(dir, c.File))
		must(err)
		plain := c.Plain.Bytes()
		check(c, verifyOne(dir, c, data, plain))
	}
	if fail > 0 {
		fmt.Printf("%d FAILURES\n", fail)
		os.Exit(1)
	}
	fmt.Printf("all %d rust outputs verified by Go\n", len(m.Cases))
}

func eq(got, want []byte) error {
	if !bytes.Equal(got, want) {
		return fmt.Errorf("decoded mismatch: got %d bytes (%s) want %d bytes (%s)", len(got), sha(got)[:12], len(want), sha(want)[:12])
	}
	return nil
}

func verifyOne(dir string, c Case, data, plain []byte) error {
	switch c.Kind {
	case "s2stream", "snappystream":
		got, err := io.ReadAll(s2.NewReader(bytes.NewReader(data)))
		if err != nil {
			return fmt.Errorf("s2 reader: %w", err)
		}
		if err := eq(got, plain); err != nil {
			return err
		}
		// s2 reader with the default s3.lite decode options for a stream that starts at 0
		if c.Kind == "snappystream" || strings.Contains(c.Opts, "snappy") {
			got, err := io.ReadAll(snappy.NewReader(bytes.NewReader(data)))
			if err != nil {
				return fmt.Errorf("snappy reader: %w", err)
			}
			if err := eq(got, plain); err != nil {
				return err
			}
		}
		// Skip + read, like GET with a range.
		r := s2.NewReader(bytes.NewReader(data))
		skip := int64(len(plain) / 3)
		if err := r.Skip(skip); err != nil {
			return fmt.Errorf("skip: %w", err)
		}
		got, err = io.ReadAll(r)
		if err != nil {
			return fmt.Errorf("skip read: %w", err)
		}
		if err := eq(got, plain[skip:]); err != nil {
			return fmt.Errorf("after skip: %w", err)
		}
		if c.IndexFile != "" {
			idx, err := os.ReadFile(filepath.Join(dir, c.IndexFile))
			if err != nil {
				return err
			}
			// s3.lite stores RemoveIndexHeaders(idx) and restores it on read.
			stripped := s2.RemoveIndexHeaders(idx)
			if stripped == nil {
				return fmt.Errorf("RemoveIndexHeaders rejected the index")
			}
			var ix s2.Index
			if _, err := ix.Load(s2.RestoreIndexHeaders(stripped)); err != nil {
				return fmt.Errorf("index load: %w", err)
			}
			if ix.TotalUncompressed != int64(len(plain)) {
				return fmt.Errorf("index total uncompressed %d != %d", ix.TotalUncompressed, len(plain))
			}
			for _, off := range []int64{0, 1, 1 << 20, 1<<20 + 5, 2<<20 + 511, int64(len(plain)) / 2, int64(len(plain)) - 1, int64(len(plain)) / 3 * 2} {
				if off < 0 || off >= int64(len(plain)) {
					continue
				}
				co, uo, err := ix.Find(off)
				if err != nil {
					return fmt.Errorf("find %d: %w", off, err)
				}
				if co > int64(len(data)) {
					return fmt.Errorf("find %d: compressed offset %d past stream %d", off, co, len(data))
				}
				// getCompressedOffsets + GetObjectReader range path.
				rr := s2.NewReader(bytes.NewReader(data[co:]), s2.ReaderIgnoreStreamIdentifier())
				if off-uo > 0 {
					if err := rr.Skip(off - uo); err != nil {
						return fmt.Errorf("range skip: %w", err)
					}
				}
				n := int64(100000)
				if off+n > int64(len(plain)) {
					n = int64(len(plain)) - off
				}
				got, err := io.ReadAll(io.LimitReader(rr, n))
				if err != nil {
					return fmt.Errorf("range read at %d (comp %d uncomp %d): %w", off, co, uo, err)
				}
				if err := eq(got, plain[off:off+n]); err != nil {
					return fmt.Errorf("range at %d: %w", off, err)
				}
			}
		}
		return nil
	case "s2block":
		got, err := s2.Decode(nil, data)
		if err != nil {
			return fmt.Errorf("s2.Decode: %w", err)
		}
		return eq(got, plain)
	case "snappyblock":
		got, err := snappy.Decode(nil, data)
		if err != nil {
			return fmt.Errorf("snappy.Decode: %w", err)
		}
		if err := eq(got, plain); err != nil {
			return err
		}
		got, err = s2.Decode(nil, data)
		if err != nil {
			return fmt.Errorf("s2.Decode: %w", err)
		}
		return eq(got, plain)
	case "zstd":
		d, err := zstd.NewReader(bytes.NewReader(data), zstd.WithDecoderConcurrency(2))
		if err != nil {
			return err
		}
		defer d.Close()
		got, err := io.ReadAll(d)
		if err != nil {
			return fmt.Errorf("zstd: %w", err)
		}
		return eq(got, plain)
	case "gzip":
		r, err := gzip.NewReader(bytes.NewReader(data))
		if err != nil {
			return err
		}
		got, err := io.ReadAll(r)
		if err != nil {
			return fmt.Errorf("gzip: %w", err)
		}
		return eq(got, plain)
	}
	return fmt.Errorf("unknown kind %s", c.Kind)
}

func main() {
	if len(os.Args) != 3 {
		fmt.Fprintln(os.Stderr, "usage: go_s2 gen|verify <dir>")
		os.Exit(2)
	}
	switch os.Args[1] {
	case "gen":
		gen(os.Args[2])
	case "verify":
		verify(os.Args[2])
	default:
		fmt.Fprintln(os.Stderr, "unknown command")
		os.Exit(2)
	}
}
