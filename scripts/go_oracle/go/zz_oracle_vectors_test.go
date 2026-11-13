package cmd

// Scratch test (NOT part of go-src): dumps hex msgp encodings of fixed, populated values so the
// Rust port can be compared byte for byte. Run with:
//   go test -overlay overlay.json -run TestOracleDumpVectors ./cmd/
// Maps always hold a single entry (Go map iteration order is random, msgp does not sort).

import (
	"encoding/hex"
	"encoding/json"
	"os"
	"testing"
	"time"

	"github.com/google/uuid"
	"github.com/minio/minio/internal/bucket/replication"
)

func oracleTime(sec int64, nsec int64) time.Time { return time.Unix(sec, nsec).UTC() }

func TestOracleDumpVectors(t *testing.T) {
	globalVersionUnix = 1700000000
	out := map[string]string{}
	put := func(name string, b []byte, err error) {
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		out[name] = hex.EncodeToString(b)
	}

	vid1 := uuid.MustParse("11111111-2222-3333-4444-555555555555")
	vid2 := uuid.MustParse("aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee")
	vid3 := uuid.MustParse("01234567-89ab-cdef-0123-456789abcdef")
	dd1 := uuid.MustParse("fedcba98-7654-3210-fedc-ba9876543210")
	dd2 := uuid.MustParse("0f0e0d0c-0b0a-0908-0706-050403020100")
	mt := oracleTime(1700000000, 123456789)

	// 1. xlMetaV2VersionHeader (format 3: tuple with EcN/EcM)
	{
		h := xlMetaV2VersionHeader{
			VersionID: vid1, ModTime: mt.UnixNano(), Signature: [4]byte{1, 2, 3, 4},
			Type: ObjectType, Flags: xlFlagUsesDataDir | xlFlagInlineData, EcN: 2, EcM: 2,
		}
		b, err := h.MarshalMsg(nil)
		put("xlMetaV2VersionHeader", b, err)
		h2 := xlMetaV2VersionHeader{VersionID: vid2, ModTime: -5, Signature: [4]byte{0xff, 0, 0xaa, 0x55},
			Type: DeleteType, Flags: xlFlagFreeVersion, EcN: 0, EcM: 0}
		b, err = h2.MarshalMsg(nil)
		put("xlMetaV2VersionHeader_delete", b, err)
	}

	// 2. xlMetaV2DeleteMarker
	{
		d := xlMetaV2DeleteMarker{VersionID: vid2, ModTime: mt.UnixNano(), MetaSys: map[string][]byte{"X-Minio-Internal-replication-status": []byte("COMPLETED")}}
		b, err := d.MarshalMsg(nil)
		put("xlMetaV2DeleteMarker", b, err)
		d = xlMetaV2DeleteMarker{VersionID: vid2, ModTime: 42}
		b, err = d.MarshalMsg(nil)
		put("xlMetaV2DeleteMarker_nilmeta", b, err)
		d = xlMetaV2DeleteMarker{VersionID: vid2, ModTime: 42, MetaSys: map[string][]byte{}}
		b, err = d.MarshalMsg(nil)
		put("xlMetaV2DeleteMarker_emptymeta", b, err)
	}

	// 3. xlMetaV2Object
	objFull := xlMetaV2Object{
		VersionID: vid1, DataDir: dd1, ErasureAlgorithm: ReedSolomon, ErasureM: 2, ErasureN: 2,
		ErasureBlockSize: 1048576, ErasureIndex: 3, ErasureDist: []uint8{3, 4, 1, 2},
		BitrotChecksumAlgo: HighwayHash, PartNumbers: []int{1, 2, 3},
		PartETags: []string{"e1", "e2", "e3"}, PartSizes: []int64{5242880, 5242880, 1000},
		PartActualSizes: []int64{5242880, 5242880, 1000}, PartIndices: [][]byte{{1, 2}, {}, {3}},
		Size: 10486760, ModTime: mt.UnixNano(),
		MetaSys:  map[string][]byte{"X-Minio-Internal-actual-size": []byte("10486760")},
		MetaUser: map[string]string{"content-type": "application/octet-stream"},
	}
	{
		b, err := objFull.MarshalMsg(nil)
		put("xlMetaV2Object", b, err)
		o := objFull
		o.PartETags, o.PartActualSizes, o.PartIndices, o.MetaSys, o.MetaUser = nil, nil, nil, nil, nil
		b, err = o.MarshalMsg(nil)
		put("xlMetaV2Object_nils", b, err)
		o.PartETags, o.PartActualSizes, o.PartIndices, o.MetaSys, o.MetaUser = []string{}, []int64{}, [][]byte{}, map[string][]byte{}, map[string]string{}
		b, err = o.MarshalMsg(nil)
		put("xlMetaV2Object_empties", b, err)
	}

	// 4. xlMetaV2Version wrappers
	{
		v := xlMetaV2Version{Type: ObjectType, ObjectV2: &objFull, WrittenByVersion: 1700000000}
		b, err := v.MarshalMsg(nil)
		put("xlMetaV2Version_object", b, err)
		v = xlMetaV2Version{Type: DeleteType, DeleteMarker: &xlMetaV2DeleteMarker{VersionID: vid2, ModTime: 7}, WrittenByVersion: 1700000000}
		b, err = v.MarshalMsg(nil)
		put("xlMetaV2Version_delete", b, err)
	}

	// 5. legacy xlMetaV1Object, StatInfo, ErasureInfo, ChecksumInfo, ObjectPartInfo
	ei := ErasureInfo{
		Algorithm: "reedsolomon", DataBlocks: 2, ParityBlocks: 2, BlockSize: 10485760, Index: 1,
		Distribution: []int{1, 2, 3, 4},
		Checksums:    []ChecksumInfo{{PartNumber: 1, Algorithm: HighwayHash256S, Hash: []byte{9, 8, 7}}, {PartNumber: 2, Algorithm: HighwayHash256, Hash: nil}},
	}
	{
		b, err := ei.MarshalMsg(nil)
		put("ErasureInfo", b, err)
		emptyEI := ErasureInfo{}
		b, err = emptyEI.MarshalMsg(nil)
		put("ErasureInfo_empty", b, err)
		b, err = ei.Checksums[0].MarshalMsg(nil)
		put("ChecksumInfo", b, err)
		si := StatInfo{Size: 1234, ModTime: mt, Name: "obj", Dir: false, Mode: 0o644}
		b, err = si.MarshalMsg(nil)
		put("StatInfo", b, err)
		pi := ObjectPartInfo{ETag: "etag-1", Number: 2, Size: 100, ActualSize: 90, ModTime: mt, Index: []byte{0xde, 0xad}, Checksums: map[string]string{"CRC32C": "AAAAAA=="}, Error: "oops"}
		b, err = pi.MarshalMsg(nil)
		put("ObjectPartInfo", b, err)
		pi = ObjectPartInfo{Number: 1, Size: 5}
		b, err = pi.MarshalMsg(nil)
		put("ObjectPartInfo_min", b, err)
		v1 := xlMetaV1Object{Version: "1.0.2", Format: "xl", Stat: si, Erasure: ei, Meta: map[string]string{"etag": "abc"},
			Parts: []ObjectPartInfo{{ETag: "e", Number: 1, Size: 5, ActualSize: 5, ModTime: mt}}, VersionID: "", DataDir: "legacy"}
		v1.Minio.Release = "RELEASE.2020-01-01T00-00-00Z"
		b, err = v1.MarshalMsg(nil)
		put("xlMetaV1Object", b, err)
	}

	// 6. FileInfo
	fi := FileInfo{
		Volume: "bucket", Name: "dir/obj", VersionID: vid1.String(), IsLatest: true, Deleted: false,
		TransitionStatus: "complete", TransitionedObjName: "tobj", TransitionTier: "TIER", TransitionVersionID: "tv1",
		ExpireRestored: true, DataDir: dd1.String(), XLV1: false, ModTime: mt, Size: 12345, Mode: 0o644,
		WrittenByVersion: 1700000000, Metadata: map[string]string{"etag": "d41d8cd98f00b204e9800998ecf8427e"},
		Parts:   []ObjectPartInfo{{ETag: "e1", Number: 1, Size: 100, ActualSize: 100, ModTime: mt}},
		Erasure: ei, MarkDeleted: true,
		ReplicationState: ReplicationState{
			ReplicaTimeStamp: mt, ReplicaStatus: "REPLICA", DeleteMarker: true, ReplicationTimeStamp: mt,
			ReplicationStatusInternal: "arn1=COMPLETED;", VersionPurgeStatusInternal: "arn1=PENDING;", ReplicateDecisionStr: "arn1=true;false;arn1;",
			Targets: map[string]replication.StatusType{"arn1": "COMPLETED"}, PurgeTargets: map[string]VersionPurgeStatusType{"arn1": "PENDING"},
			ResetStatusesMap: map[string]string{"arn1": "reset-id"},
		},
		Data: []byte("inline-data"), NumVersions: 3, SuccessorModTime: mt, Fresh: true, Idx: 5, Checksum: []byte{1, 2, 3}, Versioned: true,
	}
	{
		b, err := fi.MarshalMsg(nil)
		put("FileInfo", b, err)
		emptyFI := FileInfo{}
		b, err = emptyFI.MarshalMsg(nil)
		put("FileInfo_empty", b, err)
	}

	// 7. BucketMetadata
	{
		bm := BucketMetadata{
			Name: "bucket", Created: mt, LockEnabled: true,
			PolicyConfigJSON: []byte(`{"Version":"2012-10-17"}`), NotificationConfigXML: []byte("<n/>"), LifecycleConfigXML: []byte("<l/>"),
			ObjectLockConfigXML: []byte("<o/>"), VersioningConfigXML: []byte("<v/>"), EncryptionConfigXML: []byte("<e/>"),
			TaggingConfigXML: []byte("<t/>"), QuotaConfigJSON: []byte(`{"quota":1}`), ReplicationConfigXML: []byte("<r/>"),
			BucketTargetsConfigJSON: []byte("[]"), BucketTargetsConfigMetaJSON: []byte("{}"), CorsConfigXML: []byte("<c/>"),
			PolicyConfigUpdatedAt: mt, ObjectLockConfigUpdatedAt: mt.Add(time.Second), EncryptionConfigUpdatedAt: mt.Add(2 * time.Second),
			TaggingConfigUpdatedAt: mt.Add(3 * time.Second), QuotaConfigUpdatedAt: mt.Add(4 * time.Second), ReplicationConfigUpdatedAt: mt.Add(5 * time.Second),
			VersioningConfigUpdatedAt: mt.Add(6 * time.Second), LifecycleConfigUpdatedAt: mt.Add(7 * time.Second), NotificationConfigUpdatedAt: mt.Add(8 * time.Second),
			BucketTargetsConfigUpdatedAt: mt.Add(9 * time.Second), BucketTargetsConfigMetaUpdatedAt: mt.Add(10 * time.Second), CorsConfigUpdatedAt: mt.Add(11 * time.Second),
		}
		b, err := bm.MarshalMsg(nil)
		put("BucketMetadata", b, err)
		b, err = (&BucketMetadata{Name: "b2"}).MarshalMsg(nil)
		put("BucketMetadata_min", b, err)
	}

	// 8. poolMeta
	{
		pm := poolMeta{Version: 1, Pools: []PoolStatus{
			{ID: 0, CmdLine: "/data/d{1...4}", LastUpdate: mt, Decommission: &PoolDecommissionInfo{
				StartTime: mt, StartSize: 100, TotalSize: 1000, CurrentSize: 900, Complete: false, Failed: true, Canceled: false,
				QueuedBuckets: []string{"a", "b"}, DecommissionedBuckets: []string{"c"}, Bucket: "a", Prefix: "p/", Object: "o",
				ItemsDecommissioned: 5, ItemsDecommissionFailed: 1, BytesDone: 50, BytesFailed: 2,
			}},
			{ID: 1, CmdLine: "/data2", LastUpdate: mt},
		}}
		b, err := pm.MarshalMsg(nil)
		put("poolMeta", b, err)
	}

	// 9. whole xl.meta containers built through the real AddVersion / AppendTo path
	mkfi := func(vid uuid.UUID, dd uuid.UUID, size int64, mod time.Time, data []byte, parts []ObjectPartInfo, meta map[string]string) FileInfo {
		vs := vid.String()
		if vid == uuid.Nil {
			vs = "" // unversioned object: the null version
		}
		return FileInfo{
			Volume: "bucket", Name: "obj", VersionID: vs, DataDir: dd.String(), ModTime: mod, Size: size,
			Metadata: meta, Parts: parts, Data: data,
			Erasure: ErasureInfo{Algorithm: "ReedSolomon", DataBlocks: 2, ParityBlocks: 2, BlockSize: 1048576, Index: 1, Distribution: []int{1, 2, 3, 4}},
		}
	}
	xl := func(name string, fis ...FileInfo) {
		var x xlMetaV2
		for _, f := range fis {
			if err := x.AddVersion(f); err != nil {
				t.Fatalf("%s AddVersion: %v", name, err)
			}
		}
		b, err := x.AppendTo(nil)
		put(name, b, err)
	}
	p1 := []ObjectPartInfo{{ETag: "", Number: 1, Size: 11, ActualSize: 11}}
	xl("xlmeta_inline_single", mkfi(vid1, dd1, 11, mt, []byte("hello world"), p1, map[string]string{"etag": "5eb63bbbe01eeed093cb22bb8f5acdc3"}))
	xl("xlmeta_inline_nullver", mkfi(uuid.Nil, dd1, 11, mt, []byte("hello world"), p1, map[string]string{"content-type": "text/plain"}))
	p3 := []ObjectPartInfo{{ETag: "a", Number: 1, Size: 5242880, ActualSize: 5242880}, {ETag: "b", Number: 2, Size: 5242880, ActualSize: 5242880}, {ETag: "c", Number: 3, Size: 10, ActualSize: 10}}
	del := FileInfo{Volume: "bucket", Name: "obj", VersionID: vid2.String(), Deleted: true, ModTime: mt.Add(2 * time.Second)}
	xl("xlmeta_versions_with_delete",
		mkfi(vid1, dd1, 11, mt, []byte("hello world"), p1, map[string]string{"etag": "5eb63bbbe01eeed093cb22bb8f5acdc3"}),
		del,
		mkfi(vid3, dd2, 10485770, mt.Add(time.Second), nil, p3, map[string]string{"etag": "deadbeef-3"}),
	)
	xl("xlmeta_delete_only", del)
	// legacy (xl.json converted) version in a v2 container
	{
		var x xlMetaV2
		v1 := xlMetaV1Object{Version: "1.0.1", Format: "xl", Stat: StatInfo{Size: 5, ModTime: mt, Name: "obj"},
			Erasure: ErasureInfo{Algorithm: "reedsolomon", DataBlocks: 2, ParityBlocks: 2, BlockSize: 10485760, Index: 1, Distribution: []int{1, 2, 3, 4},
				Checksums: []ChecksumInfo{{PartNumber: 1, Algorithm: HighwayHash256S, Hash: []byte{1, 2, 3}}}},
			Meta:  map[string]string{"etag": "abc"},
			Parts: []ObjectPartInfo{{ETag: "", Number: 1, Size: 5, ActualSize: 5, ModTime: mt}}, DataDir: "legacy"}
		if err := x.AddLegacy(&v1); err != nil {
			t.Fatal(err)
		}
		b, err := x.AppendTo(nil)
		put("xlmeta_legacy_single", b, err)
	}
	// DeleteVersion of a delete marker over an object
	{
		var x xlMetaV2
		_ = x.AddVersion(mkfi(vid1, dd1, 11, mt, []byte("hello world"), p1, map[string]string{"etag": "5eb63bbbe01eeed093cb22bb8f5acdc3"}))
		_ = x.AddVersion(del)
		if _, err := x.DeleteVersion(FileInfo{Volume: "bucket", Name: "obj", VersionID: vid1.String()}); err != nil {
			t.Fatal(err)
		}
		b, err := x.AppendTo(nil)
		put("xlmeta_after_delete_version", b, err)
	}

	// 10. formatErasureV3 json (format.json bytes)
	{
		f := newFormatErasureV3(1, 4)
		f.Erasure.Sets[0][0] = "00000000-0000-0000-0000-000000000001"
		f.Erasure.Sets[0][1] = "00000000-0000-0000-0000-000000000002"
		f.Erasure.Sets[0][2] = "00000000-0000-0000-0000-000000000003"
		f.Erasure.Sets[0][3] = "00000000-0000-0000-0000-000000000004"
		f.ID = "11111111-2222-3333-4444-555555555555"
		f.Erasure.This = f.Erasure.Sets[0][1]
		b, err := json.Marshal(f)
		put("format_erasure_json", b, err)
	}

	jb, _ := json.MarshalIndent(out, "", " ")
	if err := os.WriteFile(os.Getenv("ORACLE_VECTORS_OUT"), jb, 0o644); err != nil {
		t.Fatal(err)
	}
}
