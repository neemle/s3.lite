// gobgo: Go encoding/gob vectors for the peer REST types of DOS-83 and a checker for what the Rust side writes.
//
//	gobgo gen            -> JSON {name: {"hex": ..., "json": ...}} of values encoded by Go
//	gobgo check FILE     -> decodes {name: hex} written by Rust with encoding/gob and prints {name: json or error}
package main

import (
	"bytes"
	"encoding/gob"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"os"
	"time"

	"github.com/minio/madmin-go/v3"
)

type SpeedTestResult struct {
	Endpoint      string
	Uploads       uint64
	Downloads     uint64
	UploadTimes   madmin.TimeDurations
	DownloadTimes madmin.TimeDurations
	DownloadTTFB  madmin.TimeDurations
	Error         string
}

func mk(name string) any {
	switch name {
	case "drive":
		return &madmin.DriveSpeedTestResult{}
	case "speed":
		return &SpeedTestResult{}
	case "net":
		return &madmin.NetperfNodeResult{}
	case "site":
		return &madmin.SiteNetPerfNodeResult{}
	case "mrf":
		return &madmin.ReplicationMRF{}
	}
	return &map[string][]byte{}
}

func main() {
	vals := map[string]any{
		"drive": madmin.DriveSpeedTestResult{Version: "v1", Endpoint: "http://node1:9000", DrivePerf: []madmin.DrivePerf{
			{Path: "/data1", ReadThroughput: 123456789, WriteThroughput: 98765}, {Path: "/data2", Error: "faulty"}}},
		"speed": SpeedTestResult{Endpoint: "http://node2:9000", Uploads: 1 << 40, Downloads: 77,
			UploadTimes:   madmin.TimeDurations{time.Millisecond, 3 * time.Second},
			DownloadTimes: madmin.TimeDurations{5 * time.Nanosecond}, DownloadTTFB: nil, Error: ""},
		"net":  madmin.NetperfNodeResult{Endpoint: "node3:9000", TX: 1 << 33, RX: 12345, Error: "network disconnection issues detected"},
		"site": madmin.SiteNetPerfNodeResult{Endpoint: "https://site2", TX: 99, TXTotalDuration: 10 * time.Second, RX: 100, RXTotalDuration: 9 * time.Second, TotalConn: 32},
		"mrf":  madmin.ReplicationMRF{NodeName: "n1", Bucket: "b", Object: "o/p", VersionID: "v", RetryCount: 3, Err: "e"},
		"prof": map[string][]byte{"cpu.pprof": []byte("abc\x00\xff"), "heap": {}},
	}
	if len(os.Args) > 2 && os.Args[1] == "check" {
		var in map[string]string
		b, _ := os.ReadFile(os.Args[2])
		json.Unmarshal(b, &in)
		out := map[string]any{}
		for n, h := range in {
			raw, _ := hex.DecodeString(h)
			v := mk(n)
			if err := gob.NewDecoder(bytes.NewReader(raw)).Decode(v); err != nil {
				out[n] = "ERR " + err.Error()
			} else {
				out[n] = v
			}
		}
		j, _ := json.Marshal(out)
		fmt.Println(string(j))
		return
	}
	out := map[string]any{}
	for n, v := range vals {
		var buf bytes.Buffer
		if err := gob.NewEncoder(&buf).Encode(v); err != nil {
			panic(err)
		}
		out[n] = map[string]any{"hex": hex.EncodeToString(buf.Bytes()), "json": v}
	}
	j, _ := json.Marshal(out)
	fmt.Println(string(j))
}
