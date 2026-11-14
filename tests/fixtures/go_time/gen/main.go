// Go reference for the DOS-83 `time.Time` semantics tests (tests/time_diff.rs).
//
// Prints, for a fixed table of instants (Go's zero time, the Unix epoch, far past / future, nanoseconds, the
// UnixNano overflow edge, time zones), what Go's `time` package, encoding/json, encoding/xml and tinylib/msgp make of
// them. The Rust side rebuilds each instant from `spec` and has to produce the same bytes. Regenerate with
// scripts/gen_go_time.sh (needs Docker and the silo-gomod volume); output: tests/fixtures/go_time/cases.json.
package main

import (
	"encoding/hex"
	"encoding/json"
	"encoding/xml"
	"os"
	"runtime"
	"time"

	"github.com/tinylib/msgp/msgp"
)

type spec struct {
	Kind string `json:"kind"` // "zero" | "unix" | "rfc3339" (parsed with its zone, then .UTC())
	Sec  int64  `json:"sec,omitempty"`
	Nsec int64  `json:"nsec,omitempty"`
	Text string `json:"text,omitempty"`
}

type pair struct {
	Sec  int64 `json:"sec"`
	Nsec int64 `json:"nsec"`
}

type result struct {
	Name      string            `json:"name"`
	Spec      spec              `json:"spec"`
	IsZero    bool              `json:"isZero"`
	Unix      int64             `json:"unix"`
	UnixMilli int64             `json:"unixMilli"`
	UnixMicro int64             `json:"unixMicro"`
	UnixNano  int64             `json:"unixNano"`
	JSON      string            `json:"json"`
	JSONErr   bool              `json:"jsonErr"`
	Text      string            `json:"text"`
	TextErr   bool              `json:"textErr"`
	XML       string            `json:"xml"`
	String    string            `json:"string"`
	Msgp      string            `json:"msgp"`
	Formats   map[string]string `json:"formats"`
	Weekday   int               `json:"weekday"`
	YearDay   int               `json:"yearDay"`
	Date      [3]int            `json:"date"`
	Clock     [3]int            `json:"clock"`
	Ops       map[string]pair   `json:"ops"`
	SubRef    int64             `json:"subRef"` // t.Sub(ref) in ns (Go saturates)
	RefSub    int64             `json:"refSub"` // ref.Sub(t)
	Before    bool              `json:"beforeRef"`
	After     bool              `json:"afterRef"`
	EqualUnix bool              `json:"equalEpoch"`
	Compare   int               `json:"compareRef"`
}

type parseCase struct {
	Layout string `json:"layout"`
	Value  string `json:"value"`
	OK     bool   `json:"ok"`
	Sec    int64  `json:"sec"`
	Nsec   int64  `json:"nsec"`
	IsZero bool   `json:"isZero"`
}

type xmlDoc struct {
	XMLName xml.Name  `xml:"X"`
	T       time.Time `xml:"T"`
}

var layouts = []string{
	time.RFC3339, time.RFC3339Nano, time.RFC1123, time.RFC1123Z, time.RFC850, time.RFC822, time.ANSIC, time.UnixDate,
	time.Kitchen, time.StampMilli, time.DateTime,
	"2006-01-02T15:04:05.000Z", "20060102T150405Z", "Mon, 02 Jan 2006 15:04:05 GMT", "Jan 2, 2006 at 3:04pm (MST)",
	"2006-01-02T15:04:05.999999999Z07:00", "Monday, 02-Jan-06 15:04:05 MST", "06/1/2 03:04:05.000000 PM -07:00", "002 __2 2006",
}

var ref = time.Date(2023, 11, 14, 22, 13, 20, 0, time.UTC)

func mk(s spec) time.Time {
	switch s.Kind {
	case "zero":
		return time.Time{}
	case "unix":
		return time.Unix(s.Sec, s.Nsec).UTC()
	case "rfc3339":
		t, err := time.Parse(time.RFC3339Nano, s.Text)
		if err != nil {
			panic(err)
		}
		return t.UTC()
	}
	panic("kind")
}

func pr(t time.Time) pair { return pair{t.Unix(), int64(t.Nanosecond())} }

func main() {
	cases := []struct {
		name string
		s    spec
	}{
		{"zero", spec{Kind: "zero"}},
		{"epoch", spec{Kind: "unix"}},
		{"epoch_plus_1ns", spec{Kind: "unix", Nsec: 1}},
		{"epoch_minus_1s", spec{Kind: "unix", Sec: -1}},
		{"epoch_minus_1ns", spec{Kind: "unix", Sec: -1, Nsec: 999999999}},
		{"year1_plus_1s", spec{Kind: "unix", Sec: -62135596799}},
		{"year1_plus_1ns", spec{Kind: "unix", Sec: -62135596800, Nsec: 1}},
		{"year0_last_second", spec{Kind: "unix", Sec: -62135596801}},
		{"year_minus1", spec{Kind: "unix", Sec: -62167219200 - 86400}},
		{"year_100", spec{Kind: "unix", Sec: -59011459200}},
		{"year_1678", spec{Kind: "unix", Sec: -9223372036 + 1}},
		{"y2k", spec{Kind: "unix", Sec: 946684800}},
		{"ref", spec{Kind: "unix", Sec: 1700000000}},
		{"ref_ms", spec{Kind: "unix", Sec: 1700000000, Nsec: 120000000}},
		{"ref_us", spec{Kind: "unix", Sec: 1700000000, Nsec: 123456000}},
		{"ref_ns", spec{Kind: "unix", Sec: 1700000000, Nsec: 123456789}},
		{"ref_1ns", spec{Kind: "unix", Sec: 1700000000, Nsec: 1}},
		{"leap_day", spec{Kind: "rfc3339", Text: "2024-02-29T12:34:56Z"}},
		{"midnight_sunday", spec{Kind: "rfc3339", Text: "2023-11-12T00:00:00Z"}},
		{"unixnano_max", spec{Kind: "unix", Sec: 9223372036, Nsec: 854775807}},
		{"unixnano_overflow", spec{Kind: "unix", Sec: 9223372036, Nsec: 854775808}},
		{"year_3000", spec{Kind: "rfc3339", Text: "3000-06-15T08:09:10.5Z"}},
		{"year_9999_end", spec{Kind: "rfc3339", Text: "9999-12-31T23:59:59.999999999Z"}},
		{"year_10000", spec{Kind: "unix", Sec: 253402300800}},
		{"zone_plus0530", spec{Kind: "rfc3339", Text: "2023-11-14T22:13:20+05:30"}},
		{"zone_minus0800_frac", spec{Kind: "rfc3339", Text: "2023-11-14T22:13:20.25-08:00"}},
		{"zone_plus1400_year1", spec{Kind: "rfc3339", Text: "0001-01-01T14:00:00+14:00"}},
		{"zone_minus0100_before_zero", spec{Kind: "rfc3339", Text: "0001-01-01T00:00:00-01:00"}},
	}
	var out []result
	for _, c := range cases {
		t := mk(c.s)
		r := result{Name: c.name, Spec: c.s, Formats: map[string]string{}, Ops: map[string]pair{}}
		r.IsZero = t.IsZero()
		r.Unix, r.UnixMilli, r.UnixMicro, r.UnixNano = t.Unix(), t.UnixMilli(), t.UnixMicro(), t.UnixNano()
		if b, err := t.MarshalJSON(); err != nil {
			r.JSONErr = true
		} else {
			r.JSON = string(b)
		}
		if b, err := t.MarshalText(); err != nil {
			r.TextErr = true
		} else {
			r.Text = string(b)
		}
		if b, err := xml.Marshal(xmlDoc{T: t}); err == nil {
			r.XML = string(b)
		} else {
			r.XML = "ERR"
		}
		r.String = t.String()
		r.Msgp = hex.EncodeToString(msgp.AppendTime(nil, t))
		for _, l := range layouts {
			r.Formats[l] = t.Format(l)
		}
		r.Weekday = int(t.Weekday())
		r.YearDay = t.YearDay()
		y, m, d := t.Date()
		r.Date = [3]int{y, int(m), d}
		h, mi, s := t.Clock()
		r.Clock = [3]int{h, mi, s}
		r.Ops["add_1h"] = pr(t.Add(time.Hour))
		r.Ops["add_neg1h"] = pr(t.Add(-time.Hour))
		r.Ops["add_1ns"] = pr(t.Add(time.Nanosecond))
		r.Ops["trunc_1s"] = pr(t.Truncate(time.Second))
		r.Ops["trunc_1h"] = pr(t.Truncate(time.Hour))
		r.Ops["trunc_24h"] = pr(t.Truncate(24 * time.Hour))
		r.Ops["trunc_168h"] = pr(t.Truncate(7 * 24 * time.Hour))
		r.Ops["round_1h"] = pr(t.Round(time.Hour))
		r.Ops["round_24h"] = pr(t.Round(24 * time.Hour))
		r.Ops["add_date_1y"] = pr(t.AddDate(1, 0, 0))
		r.Ops["add_date_1m_31d"] = pr(t.AddDate(0, 1, 31))
		r.SubRef = int64(t.Sub(ref))
		r.RefSub = int64(ref.Sub(t))
		r.Before, r.After = t.Before(ref), t.After(ref)
		r.EqualUnix = t.Equal(time.Unix(0, 0))
		r.Compare = t.Compare(ref)
		out = append(out, r)
	}

	var parses []parseCase
	pv := []struct{ l, v string }{
		{time.RFC3339, "2023-11-14T22:13:20Z"},
		{time.RFC3339, "2023-11-14T22:13:20.123456789Z"},
		{time.RFC3339, "2023-11-14T22:13:20+05:30"},
		{time.RFC3339, "2023-11-14T22:13:20-08:00"},
		{time.RFC3339, "0001-01-01T00:00:00Z"},
		{time.RFC3339, "0001-01-01T05:30:00+05:30"},
		{time.RFC3339, "1970-01-01T00:00:00Z"},
		{time.RFC3339, "1969-12-31T23:59:59Z"},
		{time.RFC3339, "9999-12-31T23:59:59Z"},
		{time.RFC3339, "2024-02-29T00:00:00Z"},
		{time.RFC3339, "2023-02-29T00:00:00Z"},
		{time.RFC3339, "2023-13-01T00:00:00Z"},
		{time.RFC3339, "2023-11-14T24:00:00Z"},
		{time.RFC3339, "2023-11-14T22:13:20"},
		{time.RFC3339, "2023-11-14 22:13:20Z"},
		{time.RFC3339, ""},
		{time.RFC3339, "garbage"},
		{time.RFC3339Nano, "2023-11-14T22:13:20.5Z"},
		{time.RFC1123, "Tue, 14 Nov 2023 22:13:20 GMT"},
		{time.RFC1123, "Tue, 14 Nov 2023 22:13:20 UTC"},
		{time.RFC850, "Tuesday, 14-Nov-23 22:13:20 GMT"},
		{time.ANSIC, "Tue Nov 14 22:13:20 2023"},
		{"20060102T150405Z", "20231114T221320Z"},
		{"2006-01-02T15:04:05.000Z", "2023-11-14T22:13:20.120Z"},
		{"2006-01-02", "2023-11-14"},
		{"2006-01-02", "0001-01-01"},
		{"2006-01-02", "1970-01-01"},
		{"2006-01-02", "2023-11-31"},
		{"Jan 2, 2006", "Nov 14, 2023"},
	}
	for _, p := range pv {
		t, err := time.Parse(p.l, p.v)
		pc := parseCase{Layout: p.l, Value: p.v, OK: err == nil}
		if err == nil {
			t = t.UTC()
			pc.Sec, pc.Nsec, pc.IsZero = t.Unix(), int64(t.Nanosecond()), t.IsZero()
		}
		parses = append(parses, pc)
	}

	enc := json.NewEncoder(os.Stdout)
	enc.SetIndent("", " ")
	if err := enc.Encode(map[string]any{
		"goVersion": runtime.Version(),
		"ref":       pair{ref.Unix(), 0},
		"layouts":   layouts,
		"cases":     out,
		"parses":    parses,
	}); err != nil {
		panic(err)
	}
}
