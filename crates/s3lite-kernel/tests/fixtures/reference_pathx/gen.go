// Generates cases.json: the answers of the reference implementation (Go path and path/filepath on Linux) for a fixed,
// exhaustive set of short inputs. Run from this directory:
//
//	docker run --rm -v "$PWD:/w" -w /w golang:1.27.4 go run gen.go > cases.json
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path"
	"path/filepath"
)

var tokens = []string{"/", ".", "..", "a", "b.c", "//"}

func words(n int) []string {
	out := []string{""}
	prev := []string{""}
	for i := 0; i < n; i++ {
		var next []string
		for _, p := range prev {
			for _, t := range tokens {
				next = append(next, p+t)
			}
		}
		out = append(out, next...)
		prev = next
	}
	return out
}

func main() {
	single := words(4)
	var unary [][]string
	for _, s := range single {
		_, f := path.Split(s)
		d, _ := path.Split(s)
		unary = append(unary, []string{s, path.Clean(s), path.Dir(s), path.Base(s), path.Ext(s), d, f})
	}
	pick := []string{"", "/", "a", "a/", "/a", "a/b", "/a/b/", "..", "../a", "a/..", "./a", "a//b", "b.c", "//a"}
	var joins [][]any
	for _, x := range pick {
		for _, y := range pick {
			joins = append(joins, []any{[]string{x, y}, path.Join(x, y), filepath.Join(x, y)})
			for _, z := range pick[:8] {
				joins = append(joins, []any{[]string{x, y, z}, path.Join(x, y, z), filepath.Join(x, y, z)})
			}
		}
	}
	relPick := []string{"", ".", "..", "a", "a/b", "/a", "/a/b", "/a/b/c", "a/../..", "../a", "/", "a/b/c", "a/c", "../../a"}
	var rels [][]any
	for _, b := range relPick {
		for _, t := range relPick {
			r, err := filepath.Rel(b, t)
			rels = append(rels, []any{b, t, r, err == nil})
		}
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	if err := enc.Encode(map[string]any{"unary": unary, "joins": joins, "rels": rels}); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
