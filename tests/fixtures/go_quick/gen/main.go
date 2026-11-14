// Go reference for the DOS-83 `pkg::quick` differential test (tests/quick_diff.rs).
//
// Runs the REAL github.com/pgsty/silo-pkg/v3/quick over a table of config files: LoadConfig / GetVersion on valid,
// malformed and mistyped JSON (error texts), SaveConfig on structs (bytes written, the `.old` backup, file and directory
// modes) and on values CheckData rejects. Regenerate with scripts/gen_go_quick.sh (Docker + silo-gomod volume).
package main

import (
	"encoding/json"
	"fmt"
	"os"
	"path/filepath"
	"strings"

	"github.com/pgsty/silo-pkg/v3/quick"
)

type Inner struct {
	A int      `json:"a"`
	B []string `json:"b"`
}

type Cfg struct {
	Version string            `json:"version"`
	Name    string            `json:"name"`
	Count   int               `json:"count"`
	Ratio   float64           `json:"ratio"`
	On      bool              `json:"on"`
	Tags    []string          `json:"tags"`
	In      Inner             `json:"in"`
	M       map[string]string `json:"m"`
}

type NoVer struct {
	Name string `json:"name"`
}

type BadVer struct {
	Version int `json:"version"`
}

type loadCase struct {
	Input      string `json:"input"`
	OK         bool   `json:"ok"`
	Err        string `json:"err,omitempty"`
	Remarshal  string `json:"remarshal,omitempty"`
	Version    string `json:"version,omitempty"`
	VersionErr string `json:"versionErr,omitempty"`
}

type saveCase struct {
	Name     string `json:"name"`
	Err      string `json:"err,omitempty"`
	File     string `json:"file,omitempty"`
	Old      string `json:"old,omitempty"`
	FileMode string `json:"fileMode,omitempty"`
	DirMode  string `json:"dirMode,omitempty"`
}

var loadInputs = []string{
	`{"Version":"33","NAME":"x","In":{"A":2,"B":["p"]},"M":{"K":"v"},"TAGS":["a","b"],"Count":3,"RATIO":0.5,"On":true}`,
	`{"version":"33","in":{"a":1},"IN":{"b":["z"]}}`, `{"version":"33","name":"a","Name":"b"}`, `{"version":"33","in":{"A":"s"}}`, `{"version":"33","IN":[]}`,
	`{"version":"33","m":{"k":1,"K":"x"}}`, `{"version":"33","m":"s"}`, `{"version":"33","m":5}`, `{"version":"33","tags":{}}`, `{"version":"33","tags":true}`,
	`{"version":"33","tags":null,"m":null,"in":null}`, `{"version":"33","tags":[null,"a"]}`, `{"version":"33","count":-1}`,
	`{"version":"33","count":9223372036854775808}`, `{"version":"33","in":"x"}`, `{"version":"33","in":5}`, `{"version":"33","in":true}`,
	`{"version":"33","in":{"b":{}}}`, `{"version":"33","in":{"b":"s"}}`, `{"version":"33","in":{"b":[[1]]}}`, `{"version":"33","tags":[["a"]]}`,
	`{"version":"33","tags":[{"a":1}]}`, `{"version":"33","m":{"k":["v"]}}`, `{"version":"33","m":{"k":{"x":1}}}`, `{"version":"33","m":{"k":null}}`,
	`{"version":"33","name":"a","count":1,"ratio":1.5,"on":true,"tags":["x","y"],"in":{"a":2,"b":["p"]},"m":{"k":"v","a":"b"}}`,
	"{\n\t\"version\": \"33\",\n\t\"name\": \"<b>&amp;</b>\",\n\t\"count\": 7\n}\n",
	`{"version":"33","name":"  "}`,
	`{}`, `{"VERSION":"1"}`, `{"Version":"2","NAME":"n"}`, `{"version":"33","unknown":1}`, `null`, `[]`, `"str"`, `5`,
	``, ` `, `{`, `{"version"`, `{"version":`, `{"version":"33"`, `{"version":"33",}`, `{"version":"33" "name":"x"}`, `{version:"33"}`,
	"{\n\t\"version\": \"33\",\n\t\"name\": ,\n}", "{\n  \"version\": \"33\"\n  \"name\": \"x\"\n}", "{\r\n\"version\": \"33\",\r\n\"count\": x\r\n}",
	`{"version":"33","count":"1"}`, `{"version":"33","count":1.5}`, `{"version":"33","count":true}`, `{"version":"33","count":[1]}`,
	`{"version":"33","count":{}}`, `{"version":"33","name":1}`, `{"version":"33","name":true}`, `{"version":"33","name":["a"]}`,
	`{"version":"33","on":"yes"}`, `{"version":"33","on":1}`, `{"version":"33","ratio":"x"}`, `{"version":"33","tags":"x"}`,
	`{"version":"33","tags":[1]}`, `{"version":"33","in":[]}`, `{"version":"33","in":{"a":"s"}}`, `{"version":"33","m":[]}`,
	`{"version":"33","m":{"k":1}}`, `{"version":33}`, `{"version":null}`, `{"version":["33"]}`,
	`{"version":"33","name":"` + strings.Repeat("x", 80) + `",}`, `{"version":"33","name":"` + strings.Repeat("y", 80) + `" 1}`,
	"{\"version\":\"33\",\n\"name\":\"ok\",\n\t\t\"count\": 5 5}", "\xef\xbb\xbf{\"version\":\"33\"}", `{"version":"33"}   x`, `{"version":"33"}{"version":"34"}`,
}

func marshalMode(fi os.FileInfo, err error) string {
	if err != nil {
		return "err"
	}
	return fmt.Sprintf("%04o", fi.Mode().Perm())
}

func doLoad(dir string) []loadCase {
	var out []loadCase
	for i, in := range loadInputs {
		path := filepath.Join(dir, fmt.Sprintf("load%03d.json", i))
		if err := os.WriteFile(path, []byte(in), 0o644); err != nil {
			panic(err)
		}
		c := loadCase{Input: in}
		var cfg Cfg
		_, err := quick.LoadConfig(path, nil, &cfg)
		if err != nil {
			c.Err = err.Error()
		} else {
			c.OK = true
			b, _ := json.Marshal(cfg)
			c.Remarshal = string(b)
		}
		v, verr := quick.GetVersion(path, nil)
		c.Version = v
		if verr != nil {
			c.VersionErr = verr.Error()
		}
		out = append(out, c)
	}
	// missing file
	var cfg Cfg
	_, err := quick.LoadConfig(filepath.Join(dir, "does-not-exist.json"), nil, &cfg)
	out = append(out, loadCase{Input: "<missing file>", Err: strings.ReplaceAll(err.Error(), dir, "<dir>")})
	return out
}

func doSave(dir string) []saveCase {
	var out []saveCase
	read := func(p string) string {
		b, err := os.ReadFile(p)
		if err != nil {
			return "<" + err.Error() + ">"
		}
		return string(b)
	}
	// plain save into a directory that does not exist yet, then a second save that backs up the first
	p := filepath.Join(dir, "sub", "deep", "config.json")
	c1 := Cfg{Version: "33", Name: "<first>&", Count: 1, Ratio: 2.5, On: true, Tags: []string{"a", "b"}, In: Inner{A: 3, B: []string{"x"}}, M: map[string]string{"z": "1", "a": "2"}}
	err := quick.SaveConfig(&c1, p, nil)
	sc := saveCase{Name: "first", File: read(p), FileMode: marshalMode(os.Stat(p)), DirMode: marshalMode(os.Stat(filepath.Dir(p)))}
	if err != nil {
		sc.Err = err.Error()
	}
	out = append(out, sc)
	c2 := Cfg{Version: "34", Name: "second"}
	err = quick.SaveConfig(c2, p, nil)
	sc = saveCase{Name: "second", File: read(p), Old: read(p + ".old"), FileMode: marshalMode(os.Stat(p)), DirMode: marshalMode(os.Stat(p + ".old"))}
	if err != nil {
		sc.Err = err.Error()
	}
	out = append(out, sc)
	// values CheckData rejects
	for _, nv := range []struct {
		name string
		v    any
	}{{"map", map[string]string{"version": "1"}}, {"string", "x"}, {"int", 5}, {"nover", NoVer{Name: "n"}}, {"badver", BadVer{Version: 3}}} {
		name, v := nv.name, nv.v
		err := func() (err error) {
			defer func() {
				if r := recover(); r != nil {
					err = fmt.Errorf("panic")
				}
			}()
			return quick.SaveConfig(v, filepath.Join(dir, name+".json"), nil)
		}()
		sc := saveCase{Name: "check_" + name}
		if err != nil {
			sc.Err = err.Error()
		}
		out = append(out, sc)
	}
	// String(): tab indented JSON of the struct
	cfg, _ := quick.NewConfig(&c1, nil)
	out = append(out, saveCase{Name: "string", File: cfg.String()})
	return out
}

func main() {
	dir, err := os.MkdirTemp("", "quickgen")
	if err != nil {
		panic(err)
	}
	defer os.RemoveAll(dir)
	res := map[string]any{"load": doLoad(dir), "save": doSave(dir)}
	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", " ")
	if err := enc.Encode(res); err != nil {
		panic(err)
	}
}
