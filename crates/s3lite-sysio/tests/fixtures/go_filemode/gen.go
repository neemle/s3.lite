// Generates cases.json: the answers of the reference implementation (Go os.FileMode) for every 5th combination of the
// 13 type/setuid bits (plus each single bit), with a deterministic permission pattern. Run from this directory:
//
//	docker run --rm -v "$PWD:/w" -w /w golang:1.27.4 go run gen.go > cases.json
package main

import (
	"encoding/json"
	"fmt"
	"io/fs"
)

func main() {
	var rows [][]interface{}
	seen := map[uint32]bool{}
	add := func(m uint32) {
		if seen[m] {
			return
		}
		seen[m] = true
		f := fs.FileMode(m)
		rows = append(rows, []interface{}{m, f.String(), f.IsDir(), f.IsRegular(), uint32(f.Perm()), uint32(f.Type())})
	}
	for bit := 0; bit < 13; bit++ {
		add(uint32(1) << (31 - bit))
	}
	for i := 0; i < 1<<13; i++ {
		var m uint32
		for bit := 0; bit < 13; bit++ {
			if i&(1<<bit) != 0 {
				m |= uint32(1) << (31 - bit)
			}
		}
		if i%5 == 0 {
			add(m | uint32(i*37)&0o777)
		}
	}
	add(0)
	add(0o644)
	add(0o777)
	out, err := json.Marshal(rows)
	if err != nil {
		panic(err)
	}
	fmt.Println(string(out))
}
