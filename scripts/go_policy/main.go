// Differential-test driver for the IAM/bucket policy engine (DOS-83).
//
// Built inside the go-src module graph (so it links the real github.com/pgsty/silo-pkg/v3 policy,
// policy/condition and wildcard packages) through a `go build -overlay`, see regen.sh.
//
//	policydiff cases.jsonl > expected.jsonl     one JSON result per input line
//
// Every input line is {"op": ..., ...}; see the handlers below. Go map iteration order is random,
// so every operation whose output may depend on it is repeated and all distinct outputs are kept
// ("alts"); the Rust test accepts any of them.
package main

import (
	"bufio"
	"encoding/json"
	"fmt"
	"os"
	"sort"
	"strings"

	"github.com/pgsty/silo-pkg/v3/policy"
	"github.com/pgsty/silo-pkg/v3/policy/condition"
	"github.com/pgsty/silo-pkg/v3/wildcard"
)

const (
	repeats     = 100
	maxRepeats  = 1500
	quietWindow = 150
)

type evalArgs struct {
	policy.Args
	Allowed *bool `json:"-"`
}

type bpArgs = policy.BucketPolicyArgs

type input struct {
	Op       string            `json:"op"`
	Policy   string            `json:"policy"`
	Policies []string          `json:"policies"`
	Bucket   string            `json:"bucket"`
	Args     []json.RawMessage `json:"args"`
	Actions  []string          `json:"actions"`
	Pairs    [][2]string       `json:"pairs"`
	Claims   map[string]any    `json:"claims"`
	Name     string            `json:"name"`
	Cond     map[string][]string `json:"cond"`
	ActionsFor *actionsFor     `json:"actionsFor"`
}

type actionsFor struct {
	Bucket string              `json:"bucket"`
	Object string              `json:"object"`
	Cond   map[string][]string `json:"cond"`
}

type output map[string]any

func errStr(err error) string {
	if err == nil {
		return "ok"
	}
	return "err:" + err.Error()
}

// alts runs f repeatedly and returns the distinct results, sorted. It keeps going while new results keep
// turning up (a map iteration order that is rare in Go's randomisation needs many draws).
func alts(f func() string) []string {
	seen := map[string]struct{}{}
	lastNew := 0
	for i := 0; i < maxRepeats; i++ {
		s := f()
		if _, ok := seen[s]; !ok {
			seen[s] = struct{}{}
			lastNew = i
		}
		if i >= repeats && i-lastNew >= quietWindow {
			break
		}
	}
	out := make([]string, 0, len(seen))
	for s := range seen {
		out = append(out, s)
	}
	sort.Strings(out)
	return out
}

const evalRepeats = 30

// collect runs f repeatedly (every run unmarshals the policy afresh, so the random order of its condition
// functions changes) and returns, per result slot, the distinct values seen: a panic only happens when a function
// that indexes an empty value list is evaluated before another one decides.
func collect(f func() []any) [][]any {
	var slots []map[string]any
	for i := 0; i < evalRepeats; i++ {
		for j, v := range f() {
			if j >= len(slots) {
				slots = append(slots, map[string]any{})
			}
			slots[j][fmt.Sprint(v)] = v
		}
	}
	out := make([][]any, len(slots))
	for j, m := range slots {
		keys := make([]string, 0, len(m))
		for k := range m {
			keys = append(keys, k)
		}
		sort.Strings(keys)
		for _, k := range keys {
			out[j] = append(out[j], m[k])
		}
	}
	return out
}

func canon(v any, key string, depth int, inCond bool) any {
	switch t := v.(type) {
	case map[string]any:
		for k, e := range t {
			t[k] = canon(e, k, depth+1, inCond || k == "Condition")
		}
		return t
	case []any:
		for i, e := range t {
			t[i] = canon(e, key, depth+1, inCond)
		}
		switch key {
		case "Action", "NotAction", "Resource", "NotResource", "AWS":
			sortAny(t)
		default:
			if inCond && depth >= 4 {
				sortAny(t)
			}
		}
		return t
	}
	return v
}

func sortAny(a []any) {
	sort.Slice(a, func(i, j int) bool {
		x, _ := json.Marshal(a[i])
		y, _ := json.Marshal(a[j])
		return string(x) < string(y)
	})
}

// canonJSON re-encodes raw JSON with sets sorted, as a JSON value (not a string); numbers keep their text.
func canonJSON(raw []byte) any {
	var v any
	dec := json.NewDecoder(strings.NewReader(string(raw)))
	dec.UseNumber()
	if err := dec.Decode(&v); err != nil {
		return "unparsable:" + err.Error()
	}
	return canon(v, "", 0, false)
}

// marshalInfo marshals what mk builds (a freshly unmarshalled value every time: the order of a policy's condition
// functions is random) until no new result turns up. "json" lists the distinct canonical encodings; "raw" is the
// exact text when every run produced the same bytes.
func marshalInfo(mk func() any) output {
	o := output{}
	jsons := map[string]any{}
	errs := map[string]struct{}{}
	var first string
	stable := true
	lastNew := 0
	for i := 0; i < maxRepeats; i++ {
		b, err := json.Marshal(mk())
		before := len(jsons) + len(errs)
		if err != nil {
			errs[err.Error()] = struct{}{}
		} else {
			c := canonJSON(b)
			key, _ := json.Marshal(c)
			jsons[string(key)] = c
			if first == "" {
				first = string(b)
			} else if string(b) != first {
				stable = false
			}
		}
		if len(jsons)+len(errs) > before {
			lastNew = i
		}
		if i >= repeats && i-lastNew >= quietWindow {
			break
		}
	}
	if len(errs) > 0 {
		list := []string{}
		for e := range errs {
			list = append(list, e)
		}
		sort.Strings(list)
		o["marshalErr"] = list
	}
	keys := []string{}
	for k := range jsons {
		keys = append(keys, k)
	}
	sort.Strings(keys)
	list := []any{}
	for _, k := range keys {
		list = append(list, jsons[k])
	}
	o["json"] = list
	if stable && first != "" && len(errs) == 0 {
		o["raw"] = first
	}
	return o
}

func decodeArgs(raws []json.RawMessage) []policy.Args {
	out := make([]policy.Args, 0, len(raws))
	for _, r := range raws {
		var a policy.Args
		if err := json.Unmarshal(r, &a); err != nil {
			panic(err)
		}
		out = append(out, a)
	}
	return out
}

func actionList(s policy.ActionSet) []string {
	out := make([]string, 0, len(s))
	for a := range s {
		out = append(out, string(a))
	}
	sort.Strings(out)
	return out
}

// safely runs f; a Go panic (index out of range on an empty condition value list, ...) is reported as "panic".
func safely(f func() bool) (res any) {
	defer func() {
		if recover() != nil {
			res = "panic"
		}
	}()
	return f()
}

func evalPolicy(p *policy.Policy, raws []json.RawMessage) []any {
	res := []any{}
	for _, a := range decodeArgs(raws) {
		a := a
		res = append(res, safely(func() bool { return p.IsAllowed(a) }))
	}
	return res
}

// allowedActionsText: the actions IsAllowedActions reports, comma separated, or "panic".
func allowedActionsText(p *policy.Policy, af *actionsFor) (res string) {
	defer func() {
		if recover() != nil {
			res = "panic"
		}
	}()
	return strings.Join(actionList(p.IsAllowedActions(af.Bucket, af.Object, af.Cond)), ",")
}

func opPolicy(in input) output {
	o := output{}
	o["cfg"] = alts(func() string {
		_, err := policy.ParseConfig(strings.NewReader(in.Policy))
		return errStr(err)
	})
	o["strict"] = alts(func() string {
		_, err := policy.ParseConfigStrict(strings.NewReader(in.Policy))
		return errStr(err)
	})
	var p policy.Policy
	if u := alts(func() string { var q policy.Policy; return errStr(json.Unmarshal([]byte(in.Policy), &q)) }); len(u) != 1 || u[0] != "ok" {
		o["unm"] = u
		return o
	}
	_ = json.Unmarshal([]byte(in.Policy), &p)
	o["unm"] = "ok"
	o["validate"] = alts(func() string { return errStr(p.Validate()) })
	o["validateStrict"] = alts(func() string { return errStr(p.ValidateStrict()) })
	for k, v := range marshalInfo(func() any { var q policy.Policy; _ = json.Unmarshal([]byte(in.Policy), &q); return &q }) {
		o[k] = v
	}
	o["empty"] = p.IsEmpty()
	o["hasDeny"] = p.HasDenyStatement()
	o["allowed"] = collect(func() []any {
		var q policy.Policy
		_ = json.Unmarshal([]byte(in.Policy), &q)
		return evalPolicy(&q, in.Args)
	})
	if len(in.Actions) > 0 {
		o["matchResource"] = p.MatchResource(in.Actions[0])
	}
	if af := in.ActionsFor; af != nil {
		o["allowedActions"] = alts(func() string {
			var q policy.Policy
			_ = json.Unmarshal([]byte(in.Policy), &q)
			return allowedActionsText(&q, af)
		})
	}
	return o
}

func opMerge(in input) output {
	o := output{}
	ps := make([]policy.Policy, 0, len(in.Policies))
	for _, s := range in.Policies {
		var p policy.Policy
		if u := alts(func() string { var q policy.Policy; return errStr(json.Unmarshal([]byte(s), &q)) }); len(u) != 1 || u[0] != "ok" {
			o["unm"] = u
			return o
		}
		_ = json.Unmarshal([]byte(s), &p)
		ps = append(ps, p)
	}
	for k, v := range marshalInfo(func() any {
		qs := make([]policy.Policy, 0, len(in.Policies))
		for _, t := range in.Policies {
			var q policy.Policy
			_ = json.Unmarshal([]byte(t), &q)
			qs = append(qs, q)
		}
		m := policy.MergePolicies(qs...)
		return &m
	}) {
		o[k] = v
	}
	both := collect(func() []any {
		qs := make([]policy.Policy, 0, len(in.Policies))
		for _, t := range in.Policies {
			var q policy.Policy
			_ = json.Unmarshal([]byte(t), &q)
			qs = append(qs, q)
		}
		m := policy.MergePolicies(qs...)
		res := evalPolicy(&m, in.Args)
		for _, a := range decodeArgs(in.Args) {
			a := a
			res = append(res, safely(func() bool { return policy.IsAllowedSerial(qs, a) }))
		}
		return res
	})
	n := len(in.Args)
	o["allowed"] = both[:n]
	o["serial"] = both[n:]
	return o
}

func opBucketPolicy(in input) output {
	o := output{}
	o["cfg"] = alts(func() string {
		_, err := policy.ParseBucketPolicyConfig(strings.NewReader(in.Policy), in.Bucket)
		return errStr(err)
	})
	var p policy.BucketPolicy
	if u := alts(func() string { var q policy.BucketPolicy; return errStr(json.Unmarshal([]byte(in.Policy), &q)) }); len(u) != 1 || u[0] != "ok" {
		o["unm"] = u
		return o
	}
	_ = json.Unmarshal([]byte(in.Policy), &p)
	o["unm"] = "ok"
	o["validate"] = alts(func() string { return errStr(p.Validate(in.Bucket)) })
	for k, v := range marshalInfo(func() any { var q policy.BucketPolicy; _ = json.Unmarshal([]byte(in.Policy), &q); return &q }) {
		o[k] = v
	}
	o["allowed"] = collect(func() []any {
		var q policy.BucketPolicy
		_ = json.Unmarshal([]byte(in.Policy), &q)
		res := []any{}
		for _, r := range in.Args {
			var a bpArgs
			if err := json.Unmarshal(r, &a); err != nil {
				panic(err)
			}
			res = append(res, safely(func() bool { return q.IsAllowed(a) }))
		}
		return res
	})
	return o
}

func opWildcard(in input) output {
	res := [][]bool{}
	for _, pr := range in.Pairs {
		res = append(res, []bool{
			wildcard.Match(pr[0], pr[1]),
			wildcard.MatchSimple(pr[0], pr[1]),
			wildcard.MatchAsPatternPrefix(pr[0], pr[1]),
			wildcard.Has(pr[0]),
		})
	}
	return output{"res": res}
}

func opClaims(in input) output {
	s, ok := policy.GetValuesFromClaims(in.Claims, in.Name)
	return output{"set": s.ToSlice(), "ok": ok}
}

func opResource(in input) output {
	o := output{}
	r, err := policy.ParseResource(in.Policy)
	o["parse"] = errStr(err)
	if err != nil {
		return o
	}
	o["type"] = int(r.Type)
	o["pattern"] = r.Pattern
	o["valid"] = r.IsValid()
	o["bare"] = r.IsBareARN()
	o["string"] = r.String()
	o["validateBucket"] = errStr(r.ValidateBucket(in.Bucket))
	matches := []any{}
	for _, s := range in.Actions {
		s := s
		matches = append(matches, safely(func() bool { return r.Match(s, in.Cond) }))
	}
	o["match"] = matches
	return o
}

func keyList(ks condition.KeySet) []string {
	out := []string{}
	for k := range ks {
		out = append(out, k.String())
	}
	sort.Strings(out)
	return out
}

func opProbe(in input) output {
	rows := []map[string]any{}
	for _, s := range in.Actions {
		a := policy.Action(s)
		rows = append(rows, map[string]any{
			"valid":     a.IsValid(),
			"object":    a.IsObjectAction(),
			"admin":     policy.AdminAction(s).IsValid(),
			"adminRes":  policy.AdminAction(s).HasResource(),
			"kms":       policy.KMSAction(s).IsValid(),
			"sts":       policy.STSAction(s).IsValid(),
			"table":     policy.TableAction(s).IsValid(),
			"vectors":   policy.VectorsAction(s).IsValid(),
			"keys":      keyList(policy.IAMActionConditionKeyMap.Lookup(a)),
		})
	}
	return output{"rows": rows}
}

func sortedMapKeys[K ~string, V any](m map[K]V) []string {
	out := make([]string, 0, len(m))
	for k := range m {
		out = append(out, string(k))
	}
	sort.Strings(out)
	return out
}

func keyNames(ks []condition.KeyName) []string {
	out := make([]string, 0, len(ks))
	for _, k := range ks {
		out = append(out, string(k))
	}
	return out
}

func keyMapDump(m map[policy.Action]condition.KeySet) map[string][]string {
	out := map[string][]string{}
	for a, ks := range m {
		out[string(a)] = keyList(ks)
	}
	return out
}

func opStatic(in input) output {
	o := output{}
	o["supportedActions"] = sortedMapKeys(policy.SupportedActions)
	o["supportedObjectActions"] = sortedMapKeys(policy.SupportedObjectActions)
	o["supportedAdminActions"] = sortedMapKeys(policy.SupportedAdminActions)
	o["adminActionsWithResource"] = sortedMapKeys(policy.AdminActionsWithResource)
	o["supportedTableActions"] = sortedMapKeys(policy.SupportedTableActions)
	o["supportedVectorsActions"] = sortedMapKeys(policy.SupportedVectorsActions)
	o["iamKeyMap"] = keyMapDump(policy.IAMActionConditionKeyMap)
	o["vectorsKeyMap"] = keyMapDump(policy.VectorsActionConditionKeyMap)
	o["allSupportedKeys"] = keyNames(condition.AllSupportedKeys)
	o["commonKeys"] = keyNames(condition.CommonKeys)
	o["jwtKeys"] = keyNames(condition.JWTKeys)
	o["adminKeys"] = keyNames(condition.AllSupportedAdminKeys)
	o["stsKeys"] = keyNames(condition.AllSupportedSTSKeys)
	o["names"] = sortedMapKeys(condition.Names)
	o["qualifiers"] = sortedMapKeys(condition.Qualifiers)
	canned := []map[string]any{}
	for _, d := range policy.DefaultPolicies {
		d := d
		m := marshalInfo(func() any { def := d.Definition; return &def })
		canned = append(canned, map[string]any{"name": d.Name, "json": m["json"], "raw": m["raw"], "err": m["marshalErr"]})
	}
	o["canned"] = canned
	for k, v := range policy.DumpInternals() {
		o[k] = v
	}
	o["defaultVersion"] = policy.DefaultVersion
	o["policyName"] = policy.PolicyName
	o["sessionPolicyName"] = policy.SessionPolicyName
	o["arnPrefixes"] = []string{policy.ResourceARNPrefix, policy.ResourceARNS3TablesPrefix, policy.ResourceARNKMSPrefix}
	return o
}

// opSprint: fmt.Sprintf("%v") of the interface{} encoding/json decodes each text into (what set.StringSet stores).
func opSprint(in input) output {
	res := []string{}
	for _, t := range in.Actions {
		var v any
		if err := json.Unmarshal([]byte(t), &v); err != nil {
			res = append(res, "err:"+err.Error())
			continue
		}
		res = append(res, fmt.Sprintf("%v", v))
	}
	return output{"res": res}
}

func handle(in input) output {
	switch in.Op {
	case "policy":
		return opPolicy(in)
	case "merge":
		return opMerge(in)
	case "bucketpolicy":
		return opBucketPolicy(in)
	case "wildcard":
		return opWildcard(in)
	case "claims":
		return opClaims(in)
	case "resource":
		return opResource(in)
	case "probe":
		return opProbe(in)
	case "static":
		return opStatic(in)
	case "sprint":
		return opSprint(in)
	}
	return output{"error": "unknown op " + in.Op}
}

func main() {
	sc := bufio.NewScanner(os.Stdin)
	sc.Buffer(make([]byte, 1<<20), 64<<20)
	w := bufio.NewWriter(os.Stdout)
	defer w.Flush()
	enc := json.NewEncoder(w)
	enc.SetEscapeHTML(false)
	for sc.Scan() {
		line := strings.TrimSpace(sc.Text())
		if line == "" {
			continue
		}
		var in input
		if err := json.Unmarshal([]byte(line), &in); err != nil {
			fmt.Fprintln(os.Stderr, "bad input:", err)
			os.Exit(2)
		}
		if err := enc.Encode(handle(in)); err != nil {
			fmt.Fprintln(os.Stderr, "encode:", err)
			os.Exit(2)
		}
	}
}
