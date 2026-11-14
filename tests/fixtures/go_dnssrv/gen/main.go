// Go reference for the DOS-83 `net.LookupSRV` differential test (src/pkg/ldap/dns_srv.rs unit tests).
//
// A UDP stub answers SRV questions with scripted records / response codes; the real Go pure resolver (net.Resolver with
// PreferGo and a Dial hook that talks to the stub) looks up `_ldap._tcp.example.com`. Output per scenario: the records Go
// returned (grouped by priority: Go shuffles by weight inside a group) and the error text with the server address masked.
// Regenerate with scripts/gen_go_dnssrv.sh (Docker + silo-gomod volume).
package main

import (
	"context"
	"encoding/binary"
	"encoding/json"
	"net"
	"os"
	"regexp"
	"sort"
	"strings"
)

type rec struct {
	Prio, Weight, Port uint16
	Target             string
}

type scenario struct {
	Name  string `json:"name"`
	Rcode int    `json:"rcode"`
	Recs  []rec  `json:"recs"`
}

type outRec struct {
	Target string `json:"target"`
	Port   uint16 `json:"port"`
	Prio   uint16 `json:"prio"`
	Weight uint16 `json:"weight"`
}

type result struct {
	scenario
	Records []outRec `json:"records"`
	Err     string   `json:"err"`
	Cname   string   `json:"cname"`
}

func name(b []byte, n string) []byte {
	for _, l := range strings.Split(strings.TrimSuffix(n, "."), ".") {
		b = append(b, byte(len(l)))
		b = append(b, l...)
	}
	return append(b, 0)
}

func serve(pc net.PacketConn, sc *scenario) {
	buf := make([]byte, 1500)
	for {
		n, from, err := pc.ReadFrom(buf)
		if err != nil {
			return
		}
		q := append([]byte(nil), buf[:n]...)
		// echo the header and the question only (the query carries an EDNS OPT record that must not precede the answers)
		qend := 12
		for q[qend] != 0 {
			qend += int(q[qend]) + 1
		}
		r := append([]byte(nil), q[:qend+5]...)
		r[2], r[3] = 0x81, 0x80|byte(sc.Rcode)
		binary.BigEndian.PutUint16(r[6:], 0)
		binary.BigEndian.PutUint16(r[10:], 0)
		if sc.Rcode == 0 {
			binary.BigEndian.PutUint16(r[6:], uint16(len(sc.Recs)))
			for _, rc := range sc.Recs {
				r = append(r, 0xc0, 0x0c, 0, 33, 0, 1, 0, 0, 0, 60)
				rd := make([]byte, 6)
				binary.BigEndian.PutUint16(rd[0:], rc.Prio)
				binary.BigEndian.PutUint16(rd[2:], rc.Weight)
				binary.BigEndian.PutUint16(rd[4:], rc.Port)
				rd = name(rd, rc.Target)
				r = append(r, byte(len(rd)>>8), byte(len(rd)))
				r = append(r, rd...)
			}
		}
		pc.WriteTo(r, from)
	}
}

var serverRe = regexp.MustCompile(` on [^ ]+: `)

func run(sc scenario) result {
	pc, err := net.ListenPacket("udp", "127.0.0.1:0")
	if err != nil {
		panic(err)
	}
	defer pc.Close()
	go serve(pc, &sc)
	res := &net.Resolver{PreferGo: true, Dial: func(ctx context.Context, network, address string) (net.Conn, error) {
		var d net.Dialer
		return d.DialContext(ctx, "udp", pc.LocalAddr().String())
	}}
	cname, addrs, err := res.LookupSRV(context.Background(), "ldap", "tcp", "example.com")
	out := result{scenario: sc, Cname: cname}
	if err != nil {
		out.Err = serverRe.ReplaceAllString(err.Error(), " on <server>: ")
	}
	for _, a := range addrs {
		out.Records = append(out.Records, outRec{a.Target, a.Port, a.Priority, a.Weight})
	}
	sort.SliceStable(out.Records, func(i, j int) bool {
		a, b := out.Records[i], out.Records[j]
		if a.Prio != b.Prio {
			return a.Prio < b.Prio
		}
		return a.Target < b.Target
	})
	return out
}

func main() {
	scs := []scenario{
		{Name: "three_priorities", Recs: []rec{{20, 1, 389, "b.example.com."}, {10, 1, 636, "a.example.com."}, {30, 5, 389, "c.example.com."}}},
		{Name: "same_priority", Recs: []rec{{10, 5, 389, "a.example.com."}, {10, 1, 389, "b.example.com."}, {10, 0, 389, "c.example.com."}}},
		{Name: "single", Recs: []rec{{0, 0, 389, "ldap.example.com."}}},
		{Name: "nxdomain", Rcode: 3},
		{Name: "no_answers", Rcode: 0},
		{Name: "servfail", Rcode: 2},
		{Name: "refused", Rcode: 5},
		{Name: "notimp", Rcode: 4},
		{Name: "bad_target", Recs: []rec{{10, 1, 389, "bad target.example.com."}}},
		{Name: "dot_target", Recs: []rec{{10, 1, 389, "."}}},
		{Name: "numeric_target", Recs: []rec{{10, 1, 389, "1234."}}},
		{Name: "underscore_target", Recs: []rec{{10, 1, 389, "_ldap.example.com."}}},
	}
	var out []result
	for _, sc := range scs {
		out = append(out, run(sc))
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetIndent("", " ")
	if err := enc.Encode(out); err != nil {
		panic(err)
	}
}
