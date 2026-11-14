// Go reference for the DOS-83 signed `time.Duration` (src/vendor/time/signed_duration.rs, tests/duration_signed_diff.rs).
//
// Prints what the real time.ParseDuration makes of a table of strings (the nanoseconds as a decimal string, or the error
// text) and what Duration.String / Seconds / Minutes / Hours / Milliseconds / Microseconds / Abs / Truncate / Round give for
// a table of int64 values. Regenerate with scripts/gen_go_duration.sh (Docker + the silo-gomod volume).
package main

import (
	"encoding/json"
	"fmt"
	"math"
	"os"
	"strconv"
	"strings"
	"time"
)

type parseCase struct {
	In  string `json:"in"`
	OK  bool   `json:"ok"`
	Ns  string `json:"ns,omitempty"`
	Err string `json:"err,omitempty"`
	Str string `json:"str,omitempty"`
}

type opCase struct {
	Ns   string            `json:"ns"`
	Str  string            `json:"str"`
	Sec  string            `json:"sec"`
	Min  string            `json:"min"`
	Hour string            `json:"hour"`
	Ms   string            `json:"ms"`
	Us   string            `json:"us"`
	Abs  string            `json:"abs"`
	Trunc map[string]string `json:"trunc"`
	Round map[string]string `json:"round"`
}

// the IEEE bits in hex: no float formatting differences between the languages
func f(x float64) string { return strconv.FormatUint(math.Float64bits(x), 16) }

var inputs = []string{
	"", "0", "+0", "-0", "0s", "-0s", "1", "-1", "s", ".s", "-.s", "+.s", "1.s", ".5s", "-.5s", "5s", "-5s", "+5s", "--5s", "-+5s",
	"1ns", "1us", "1µs", "1μs", "1ms", "1s", "1m", "1h", "1d", "1w", "1y", "1S", "1 s", " 1s", "1s ", "1\ts", "1.5h", "-1.5h", "1.25ms",
	"1h30m", "-1h30m", "1h30m15s", "1h-30m", "-1h-30m", "1h+30m", "2h45m30.5s", "0.000000001s", "0.0000000001s", "-0.0000000001s",
	"1.0000000000000000000001s", "1e3s", "1,5s", "1__s", "1m1", "1m1x", "1.2.3s", "1..2s", "5xs", "5és",
	"9223372036854775807ns", "9223372036854775808ns", "-9223372036854775808ns", "-9223372036854775809ns", "9223372036854775807",
	"9223372036s", "9223372037s", "-9223372036s", "-9223372037s", "2562047h47m16.854775807s", "2562047h47m16.854775808s",
	"-2562047h47m16.854775808s", "-2562047h47m16.854775809s", "2562048h", "-2562048h", "2562047h47m17s", "99999999999999999999s",
	"-99999999999999999999s", "18446744073709551615ns", "18446744073709551616ns", "0.9223372036854775807s", "9223372036.854775807s",
	"9223372036.854775808s", "-9223372036.854775808s", "9223372036.9s", "100000000000000000000ns", "000000000005s", "-000000000005s",
	"1h1h1h", "1h-1h", "-1h1h", "0h0m0s", "-0h0m0s", "0.0s", "-0.0s", ".0s", "0.", "0.s", "0.0", "-0.0", "1.0", ".1", "5.m", "5.5.5m",
	"3.141592653589793h", "-3.141592653589793h", "1.7976931348623157e308s", "123456789012345678s", "0.123456789123456789s",
	"1h0.5m", "1m0.5h", "-1m0.5h", "1ns1ns", "9223372036854775807ns1ns", "9223372036854775807ns-1ns", "-9223372036854775807ns-1ns",
	"-9223372036854775807ns-2ns", "1000000000000000000000ns", "36e11ns", "1.5µs", "-1.5µs", "1.5µs", "1.5μs", "1.5us",
	"250ms", "-250ms", "15m", "-15m", "168h", "-168h", "72h", "-72h", "720h", "-720h", "8760h", "-8760h", "87600h", "-87600h",
}

var values = []int64{
	0, 1, -1, 999, 1000, 1001, -1000, 999999, 1000000, 1500000, -1500000, 999999999, 1000000000, -1000000000, 1500000000,
	-1500000000, 59999999999, 60000000000, 3600000000000, -3600000000000, 3661001001001, -3661001001001, 86400000000000,
	math.MaxInt64, math.MinInt64, math.MinInt64 + 1, math.MaxInt64 - 1, 9223372036854775000, -9223372036854775000,
	4567890123456789, -4567890123456789, 123456789, -123456789, 1234567890123, 100, -100, 10, 60, 600, 6000,
}

var mods = []time.Duration{1, 7, 1000, 1000000, 1000000000, 60000000000, 3600000000000, -1000000000, 0, math.MaxInt64, math.MinInt64}

func main() {
	var out struct {
		Parse []parseCase `json:"parse"`
		Ops   []opCase    `json:"ops"`
	}
	seen := map[string]bool{}
	add := func(s string) {
		if seen[s] {
			return
		}
		seen[s] = true
		c := parseCase{In: s}
		d, err := time.ParseDuration(s)
		if err != nil {
			c.Err = err.Error()
		} else {
			c.OK = true
			c.Ns = strconv.FormatInt(int64(d), 10)
			c.Str = d.String()
		}
		out.Parse = append(out.Parse, c)
	}
	for _, s := range inputs {
		add(s)
	}
	// every unit with a sign, a fraction and a few magnitudes
	for _, sign := range []string{"", "-", "+"} {
		for _, num := range []string{"0", "1", "7", "1.5", "0.5", ".5", "12.345678901", "100", "9999999999", "9223372036", "9223372036.854775807"} {
			for _, unit := range []string{"ns", "us", "µs", "ms", "s", "m", "h", "x", ""} {
				add(sign + num + unit)
			}
		}
	}
	for _, v := range values {
		d := time.Duration(v)
		add(d.String())
		add(strings.ToUpper(d.String()))
	}
	for _, v := range values {
		d := time.Duration(v)
		c := opCase{Ns: strconv.FormatInt(v, 10), Str: d.String(), Sec: f(d.Seconds()), Min: f(d.Minutes()), Hour: f(d.Hours()),
			Ms: strconv.FormatInt(d.Milliseconds(), 10), Us: strconv.FormatInt(d.Microseconds(), 10), Abs: strconv.FormatInt(int64(d.Abs()), 10),
			Trunc: map[string]string{}, Round: map[string]string{}}
		for _, m := range mods {
			c.Trunc[strconv.FormatInt(int64(m), 10)] = strconv.FormatInt(int64(d.Truncate(m)), 10)
			c.Round[strconv.FormatInt(int64(m), 10)] = strconv.FormatInt(int64(d.Round(m)), 10)
		}
		out.Ops = append(out.Ops, c)
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", " ")
	if err := enc.Encode(out); err != nil {
		fmt.Fprintln(os.Stderr, err)
		os.Exit(1)
	}
}
