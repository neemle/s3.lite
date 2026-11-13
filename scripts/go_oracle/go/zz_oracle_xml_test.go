package cmd

// Scratch test (NOT part of go-src): dumps the XML / JSON bytes Go's encoding/xml writes for the bucket-config types stored in
// .minio.sys and for the S3 response types, so tests/golden_xml.rs can compare the Rust writer byte for byte. Run with:
//   go test -overlay overlay.json -run TestOracleDumpXML ./cmd/
// Output: ORACLE_XML_OUT (JSON object name -> {"in": input document or "", "out": bytes Go wrote}).

import (
	"bytes"
	"encoding/hex"
	"encoding/json"
	"encoding/xml"
	"mime"
	"os"
	"strings"
	"testing"
	"time"

	"github.com/minio/minio-go/v7/pkg/tags"
	"github.com/minio/minio/internal/auth"
	sse "github.com/minio/minio/internal/bucket/encryption"
	"github.com/minio/minio/internal/bucket/lifecycle"
	objectlock "github.com/minio/minio/internal/bucket/object/lock"
	"github.com/minio/minio/internal/bucket/replication"
	"github.com/minio/minio/internal/bucket/versioning"
	"github.com/minio/minio/internal/event"
	"github.com/pgsty/silo-pkg/v3/policy"
)

type xmlCase struct {
	In  string `json:"in"`
	Out string `json:"out"`
}

func TestOracleDumpXML(t *testing.T) {
	out := map[string]xmlCase{}
	put := func(name, in string, b []byte, err error) {
		if err != nil {
			t.Fatalf("%s: %v", name, err)
		}
		out[name] = xmlCase{In: in, Out: string(b)}
	}
	// resp: what encodeResponse writes (header + namespace as declared by XMLName)
	resp := func(name string, v any) {
		put(name, "", encodeResponse(v), nil)
	}
	// respList: what the list handlers write (minio xxml encoder)
	respList := func(name string, v any) {
		put(name, "", encodeResponseList(v), nil)
	}

	// ---- bucket configs stored in .metadata.bin (parse the client body, marshal what the handler stores) ----
	versioningInputs := map[string]string{
		"versioning_enabled":   `<VersioningConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>Enabled</Status></VersioningConfiguration>`,
		"versioning_suspended": `<VersioningConfiguration><Status>Suspended</Status></VersioningConfiguration>`,
		"versioning_excluded":  `<VersioningConfiguration><Status>Enabled</Status><ExcludedPrefixes><Prefix>tmp/</Prefix></ExcludedPrefixes><ExcludedPrefixes><Prefix>a&amp;b/</Prefix></ExcludedPrefixes><ExcludeFolders>true</ExcludeFolders></VersioningConfiguration>`,
	}
	for n, in := range versioningInputs {
		v, err := versioning.ParseConfig(strings.NewReader(in))
		if err != nil {
			t.Fatalf("%s: %v", n, err)
		}
		b, err := xml.Marshal(v)
		put(n, in, b, err)
	}
	{
		// GetBucketVersioning of a bucket without versioning: Versioning{XMLNS: ns}
		b, err := xml.Marshal(&versioning.Versioning{XMLNS: "http://s3.amazonaws.com/doc/2006-03-01/"})
		put("versioning_none", "", b, err)
		b, err = xml.Marshal(&versioning.Versioning{})
		put("versioning_zero", "", b, err)
	}

	sseInputs := map[string]string{
		"sse_aes256": `<ServerSideEncryptionConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>AES256</SSEAlgorithm></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>`,
		"sse_kms":    `<ServerSideEncryptionConfiguration><Rule><ApplyServerSideEncryptionByDefault><SSEAlgorithm>aws:kms</SSEAlgorithm><KMSMasterKeyID>my-key&amp;1</KMSMasterKeyID></ApplyServerSideEncryptionByDefault></Rule></ServerSideEncryptionConfiguration>`,
	}
	for n, in := range sseInputs {
		c, err := sse.ParseBucketSSEConfig(strings.NewReader(in))
		if err != nil {
			t.Fatalf("%s: %v", n, err)
		}
		b, err := xml.Marshal(c)
		put(n, in, b, err)
	}

	lockInputs := map[string]string{
		"lock_days":   `<ObjectLockConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>GOVERNANCE</Mode><Days>30</Days></DefaultRetention></Rule></ObjectLockConfiguration>`,
		"lock_years":  `<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled><Rule><DefaultRetention><Mode>COMPLIANCE</Mode><Years>2</Years></DefaultRetention></Rule></ObjectLockConfiguration>`,
		"lock_norule": `<ObjectLockConfiguration><ObjectLockEnabled>Enabled</ObjectLockEnabled></ObjectLockConfiguration>`,
	}
	for n, in := range lockInputs {
		c, err := objectlock.ParseObjectLockConfig(strings.NewReader(in))
		if err != nil {
			t.Fatalf("%s: %v", n, err)
		}
		b, err := xml.Marshal(c)
		put(n, in, b, err)
	}
	{
		in := `<Retention xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Mode>GOVERNANCE</Mode><RetainUntilDate>2099-01-02T03:04:05.000Z</RetainUntilDate></Retention>`
		r, err := objectlock.ParseObjectRetention(strings.NewReader(in))
		if err != nil {
			t.Fatal(err)
		}
		put("retention", in, encodeResponse(r), nil)
		in = `<LegalHold xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Status>ON</Status></LegalHold>`
		h, err := objectlock.ParseObjectLegalHold(strings.NewReader(in))
		if err != nil {
			t.Fatal(err)
		}
		put("legalhold", in, encodeResponse(h), nil)
		in = `<LegalHold><Status>OFF</Status></LegalHold>`
		h, err = objectlock.ParseObjectLegalHold(strings.NewReader(in))
		if err != nil {
			t.Fatal(err)
		}
		put("legalhold_off_nons", in, encodeResponse(h), nil)
	}

	lcInputs := map[string]string{
		"lc_prefix_days":      `<LifecycleConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Rule><ID>expire-logs</ID><Status>Enabled</Status><Filter><Prefix>logs/</Prefix></Filter><Expiration><Days>365</Days></Expiration><NoncurrentVersionExpiration><NoncurrentDays>30</NoncurrentDays></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>`,
		"lc_and_date":         `<LifecycleConfiguration><Rule><ID>and-rule</ID><Status>Enabled</Status><Filter><And><Prefix>p/</Prefix><Tag><Key>k1</Key><Value>v1</Value></Tag><Tag><Key>k2</Key><Value>v&amp;2</Value></Tag><ObjectSizeGreaterThan>10</ObjectSizeGreaterThan><ObjectSizeLessThan>100</ObjectSizeLessThan></And></Filter><Expiration><Date>2030-01-01T00:00:00.000Z</Date></Expiration><NoncurrentVersionExpiration><NoncurrentDays>5</NoncurrentDays><NewerNoncurrentVersions>3</NewerNoncurrentVersions></NoncurrentVersionExpiration></Rule></LifecycleConfiguration>`,
		"lc_tag_transition":   `<LifecycleConfiguration><Rule><ID>t</ID><Status>Disabled</Status><Filter><Tag><Key>tier</Key><Value>cold</Value></Tag></Filter><Transition><Days>30</Days><StorageClass>WARM</StorageClass></Transition><NoncurrentVersionTransition><NoncurrentDays>7</NoncurrentDays><StorageClass>WARM</StorageClass></NoncurrentVersionTransition></Rule></LifecycleConfiguration>`,
		"lc_legacy_prefix_dm": `<LifecycleConfiguration><Rule><ID>dm</ID><Status>Enabled</Status><Prefix>old/</Prefix><Expiration><ExpiredObjectDeleteMarker>true</ExpiredObjectDeleteMarker></Expiration></Rule></LifecycleConfiguration>`,
		"lc_delmarker_all":    `<LifecycleConfiguration><Rule><ID>dme</ID><Status>Enabled</Status><Filter><Prefix></Prefix></Filter><DelMarkerExpiration><Days>2</Days></DelMarkerExpiration></Rule><Rule><ID>second</ID><Status>Enabled</Status><Filter><Prefix>x</Prefix></Filter><Expiration><Days>1</Days><ExpiredObjectAllVersions>true</ExpiredObjectAllVersions></Expiration></Rule></LifecycleConfiguration>`,
		"lc_special_chars":    "<LifecycleConfiguration><Rule><ID>sp&amp;ec\"ial'&lt;&gt;</ID><Status>Enabled</Status><Filter><Prefix>a&amp;b\"c'd&lt;e&gt;f&#x9;g</Prefix></Filter><Expiration><Days>1</Days></Expiration></Rule></LifecycleConfiguration>",
		"lc_empty_filter":     `<LifecycleConfiguration><Rule><ID>ef</ID><Status>Enabled</Status><Filter></Filter><Expiration><Days>3</Days></Expiration></Rule></LifecycleConfiguration>`,
		"lc_size_only":        `<LifecycleConfiguration><Rule><ID>sz</ID><Status>Enabled</Status><Filter><ObjectSizeGreaterThan>1024</ObjectSizeGreaterThan></Filter><Expiration><Days>3</Days></Expiration></Rule></LifecycleConfiguration>`,
	}
	for n, in := range lcInputs {
		c, err := lifecycle.ParseLifecycleConfigWithID(strings.NewReader(in))
		if err != nil {
			t.Fatalf("%s: %v", n, err)
		}
		b, err := xml.Marshal(c)
		put(n, in, b, err)
	}

	replInputs := map[string]string{
		"repl_basic":    `<ReplicationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><Role>arn:aws:iam::123456789012:role/test</Role><Rule><ID>r1</ID><Status>Enabled</Status><Priority>1</Priority><DeleteMarkerReplication><Status>Enabled</Status></DeleteMarkerReplication><DeleteReplication><Status>Disabled</Status></DeleteReplication><Filter><Prefix>pre/</Prefix></Filter><Destination><Bucket>arn:aws:s3:::dest-bucket</Bucket><StorageClass>STANDARD</StorageClass></Destination><SourceSelectionCriteria><ReplicaModifications><Status>Enabled</Status></ReplicaModifications></SourceSelectionCriteria><ExistingObjectReplication><Status>Enabled</Status></ExistingObjectReplication></Rule></ReplicationConfiguration>`,
		"repl_and_tags": `<ReplicationConfiguration><Role>arn:aws:iam::123456789012:role/test</Role><Rule><Status>Enabled</Status><Priority>2</Priority><DeleteMarkerReplication><Status>Disabled</Status></DeleteMarkerReplication><Filter><And><Prefix>x/</Prefix><Tag><Key>a</Key><Value>b&amp;c</Value></Tag></And></Filter><Destination><Bucket>arn:aws:s3:::dest-bucket</Bucket></Destination></Rule></ReplicationConfiguration>`,
	}
	for n, in := range replInputs {
		c, err := replication.ParseConfig(strings.NewReader(in))
		if err != nil {
			t.Logf("%s: %v (skipped)", n, err)
			continue
		}
		b, err := xml.Marshal(c)
		put(n, in, b, err)
	}

	{
		in := `<NotificationConfiguration xmlns="http://s3.amazonaws.com/doc/2006-03-01/"><QueueConfiguration><Id>q1</Id><Queue>arn:minio:sqs::1:webhook</Queue><Event>s3:ObjectCreated:*</Event><Event>s3:ObjectRemoved:Delete</Event><Filter><S3Key><FilterRule><Name>prefix</Name><Value>images/</Value></FilterRule><FilterRule><Name>suffix</Name><Value>.jpg</Value></FilterRule></S3Key></Filter></QueueConfiguration></NotificationConfiguration>`
		var c event.Config
		if err := xml.Unmarshal([]byte(in), &c); err != nil {
			t.Fatal(err)
		}
		c.SetRegion("")
		b, err := xml.Marshal(&c)
		put("notification_queue", in, b, err)

		in = `<NotificationConfiguration><QueueConfiguration><Id>q2</Id><Queue>arn:minio:sqs:us-east-1:2:amqp</Queue><Event>s3:ObjectAccessed:Get</Event></QueueConfiguration></NotificationConfiguration>`
		c = event.Config{}
		if err := xml.Unmarshal([]byte(in), &c); err != nil {
			t.Fatal(err)
		}
		c.SetRegion("us-east-1")
		c.XMLNS = "http://s3.amazonaws.com/doc/2006-03-01/"
		b, err = xml.Marshal(&c)
		put("notification_nofilter", in, b, err)

		// bucket without notification configuration: GetBucketNotification marshals the empty config
		c = event.Config{}
		b, err = xml.Marshal(&c)
		put("notification_empty", "", b, err)
		c = event.Config{XMLNS: "http://s3.amazonaws.com/doc/2006-03-01/"}
		b, err = xml.Marshal(&c)
		put("notification_empty_ns", "", b, err)
	}

	{
		in := `<Tagging><TagSet><Tag><Key>k e/y:1</Key><Value>v+a=l@u.e</Value></Tag></TagSet></Tagging>`
		tg, err := tags.ParseBucketXML(strings.NewReader(in))
		if err != nil {
			t.Fatal(err)
		}
		b, err := xml.Marshal(tg)
		put("tagging_bucket", in, b, err)
		tg, err = tags.ParseObjectXML(strings.NewReader(in))
		if err != nil {
			t.Fatal(err)
		}
		b, err = xml.Marshal(tg)
		put("tagging_object", in, b, err)
		in = `<Tagging><TagSet></TagSet></Tagging>`
		tg, err = tags.ParseObjectXML(strings.NewReader(in))
		if err != nil {
			t.Fatal(err)
		}
		b, err = xml.Marshal(tg)
		put("tagging_empty", in, b, err)
		otg := objectTagging{TagSet: &ObjectTagSet{Tags: []tags.Tag{{Key: "a", Value: "b"}}}}
		resp("object_tagging_resp", otg)
	}

	// policy documents (JSON stored in .metadata.bin). Action / Resource sets are Go maps whose marshalled order is random, so
	// every set in the test document has one element (Rust writes them sorted).
	{
		in := `{"Version":"2012-10-17","Statement":[{"Sid":"s1","Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:ListBucket"],"Resource":["arn:aws:s3:::bkt"],"Condition":{"StringEquals":{"s3:prefix":["a"]}}},{"Effect":"Allow","Principal":{"AWS":["*"]},"Action":["s3:GetObject"],"Resource":["arn:aws:s3:::bkt/*"]},{"Effect":"Deny","Principal":"*","Action":"s3:DeleteObject","Resource":"arn:aws:s3:::bkt/*"}]}`
		p, err := policy.ParseBucketPolicyConfig(strings.NewReader(in), "bkt")
		if err != nil {
			t.Fatal(err)
		}
		b, err := json.Marshal(p)
		put("policy_bucket", in, b, err)
	}

	// ---- S3 responses ----
	resp("location_empty", LocationResponse{})
	resp("location_region", LocationResponse{Location: "eu-west-1"})
	resp("policy_status", PolicyStatus{IsPublic: "FALSE"})
	resp("list_buckets", ListBucketsResponse{
		Owner: Owner{ID: "02d6176db174dc93cb1b899f7c6078f08654445fe8cf1b6ce98d8855f66bdbf4", DisplayName: "minio"},
		Buckets: struct {
			Buckets []Bucket `xml:"Bucket"`
		}{Buckets: []Bucket{{Name: "a", CreationDate: "2020-01-02T03:04:05.000Z"}, {Name: "b&c", CreationDate: "2021-01-02T03:04:05.000Z"}}},
	})
	resp("list_buckets_empty", ListBucketsResponse{Owner: Owner{ID: "id", DisplayName: "minio"}})

	obj := func(k string) Object {
		return Object{Key: k, LastModified: "2020-01-02T03:04:05.000Z", ETag: "\"d41d8cd98f00b204e9800998ecf8427e\"", Size: 12, StorageClass: "STANDARD"}
	}
	withOwner := obj("owned")
	withOwner.Owner = &Owner{ID: "oid", DisplayName: "odn"}
	withOwner.UserTags = "a=b&c=d"
	withOwner.UserMetadata = &Metadata{}
	withOwner.UserMetadata.Set("X-Amz-Meta-Foo", "bar<baz")
	withOwner.UserMetadata.Set("content-type", "text/plain")
	withOwner.Internal = &ObjectInternalInfo{K: 2, M: 2}
	respList("list_objects_v1", ListObjectsResponse{
		Name: "bkt", Prefix: "p&q", Marker: "m", NextMarker: "nm", MaxKeys: 1000, Delimiter: "/", IsTruncated: true,
		Contents:       []Object{obj("a\"b'c"), withOwner, obj("tab\there\nnl")},
		CommonPrefixes: []CommonPrefix{{Prefix: "dir/"}}, EncodingType: "url",
	})
	respList("list_objects_v1_empty", ListObjectsResponse{Name: "bkt", MaxKeys: 1000})
	respList("list_objects_v2", ListObjectsV2Response{
		Name: "bkt", Prefix: "", StartAfter: "sa", ContinuationToken: "ct", NextContinuationToken: "nct", KeyCount: 3, MaxKeys: 1000, Delimiter: "/", IsTruncated: true,
		Contents: []Object{obj("a"), withOwner}, CommonPrefixes: []CommonPrefix{{Prefix: "d1/"}, {Prefix: "d2/"}},
	})
	respList("list_objects_v2_empty", ListObjectsV2Response{Name: "bkt", MaxKeys: 1000})
	{
		ctl := obj("ctl\x01\x02\x03\x04\x05\x06\x07\x08\x0b\x0c\x0e\x1f end")
		respList("list_objects_v2_ctrl", ListObjectsV2Response{Name: "bkt", MaxKeys: 1000, KeyCount: 1, Contents: []Object{ctl, obj("q\"'&<>\t\n\r")}})
		respList("list_objects_v1_xxml", ListObjectsResponse{Name: "bkt", MaxKeys: 1000, Contents: []Object{withOwner}})
	}
	ov := ObjectVersion{Object: obj("ver"), IsLatest: true, VersionID: "11111111-2222-3333-4444-555555555555"}
	dm := ObjectVersion{Object: Object{Key: "gone", LastModified: "2020-01-02T03:04:05.000Z", Owner: &Owner{ID: "oid", DisplayName: "odn"}}, IsLatest: false, VersionID: "null", isDeleteMarker: true}
	respList("list_versions", ListVersionsResponse{
		Name: "bkt", Prefix: "p", KeyMarker: "km", NextKeyMarker: "nkm", NextVersionIDMarker: "nv", VersionIDMarker: "vm", MaxKeys: 1000, Delimiter: "/", IsTruncated: true,
		CommonPrefixes: []CommonPrefix{{Prefix: "c/"}}, Versions: []ObjectVersion{ov, dm}, EncodingType: "url",
	})
	respList("list_versions_empty", ListVersionsResponse{Name: "bkt", MaxKeys: 1000})
	resp("list_parts", ListPartsResponse{
		Bucket: "bkt", Key: "obj", UploadID: "uid", Initiator: Initiator{ID: "i", DisplayName: "d"}, Owner: Owner{ID: "o", DisplayName: "d"},
		StorageClass: "STANDARD", PartNumberMarker: 1, NextPartNumberMarker: 3, MaxParts: 1000, IsTruncated: true, ChecksumAlgorithm: "CRC32C", ChecksumType: "COMPOSITE",
		Parts: []Part{{PartNumber: 1, LastModified: "2020-01-02T03:04:05.000Z", ETag: "\"e1\"", Size: 5242880, ChecksumCRC32C: "abcd"}, {PartNumber: 2, LastModified: "2020-01-02T03:04:05.000Z", ETag: "\"e2\"", Size: 1}},
	})
	resp("list_parts_empty", ListPartsResponse{Bucket: "bkt", Key: "obj", UploadID: "uid", MaxParts: 1000})
	resp("list_uploads", ListMultipartUploadsResponse{
		Bucket: "bkt", KeyMarker: "km", UploadIDMarker: "um", NextKeyMarker: "nk", NextUploadIDMarker: "nu", Delimiter: "/", Prefix: "pre", EncodingType: "url", MaxUploads: 1000, IsTruncated: true,
		Uploads:        []Upload{{Key: "k", UploadID: "u", Initiator: Initiator{ID: "i", DisplayName: "d"}, Owner: Owner{ID: "o", DisplayName: "d"}, StorageClass: "STANDARD", Initiated: "2020-01-02T03:04:05.000Z"}},
		CommonPrefixes: []CommonPrefix{{Prefix: "cp/"}},
	})
	resp("list_uploads_empty", ListMultipartUploadsResponse{Bucket: "bkt", MaxUploads: 1000})
	resp("copy_object", CopyObjectResponse{LastModified: "2020-01-02T03:04:05.000Z", ETag: "\"etag\"", ChecksumSHA256: "sha", ChecksumType: "FULL_OBJECT"})
	resp("copy_object_plain", CopyObjectResponse{LastModified: "2020-01-02T03:04:05.000Z", ETag: "\"etag\""})
	resp("copy_part", CopyObjectPartResponse{LastModified: "2020-01-02T03:04:05.000Z", ETag: "\"etag\"", ChecksumCRC32: "crc"})
	resp("initiate_mpu", InitiateMultipartUploadResponse{Bucket: "bkt", Key: "a&b", UploadID: "uid"})
	resp("complete_mpu", CompleteMultipartUploadResponse{Location: "http://localhost:9000/bkt/obj", Bucket: "bkt", Key: "obj", ETag: "\"etag-3\"", ChecksumType: "COMPOSITE", ChecksumCRC32: "c"})
	resp("complete_mpu_plain", CompleteMultipartUploadResponse{Location: "l", Bucket: "bkt", Key: "obj", ETag: "\"etag-3\""})
	resp("delete_result", DeleteObjectsResponse{
		DeletedObjects: []DeletedObject{{ObjectName: "a", VersionID: "v1"}, {ObjectName: "b", DeleteMarker: true, DeleteMarkerVersionID: "dmv"}, {ObjectName: "c"}},
		Errors:         []DeleteError{{Code: "AccessDenied", Message: "Access Denied.", Key: "d", VersionID: "v2"}},
	})
	resp("delete_result_empty", DeleteObjectsResponse{})
	resp("delete_result_errors_only", DeleteObjectsResponse{Errors: []DeleteError{{Code: "InternalError", Message: "m", Key: "k"}}})
	resp("error_response", APIErrorResponse{Code: "NoSuchKey", Message: "The specified key does not exist.", Key: "k&1", BucketName: "bkt", Resource: "/bkt/k", Region: "us-east-1", RequestID: "REQ", HostID: "HOST", ActualObjectSize: "5", RangeRequested: "bytes=0-1"})
	resp("error_response_min", APIErrorResponse{Code: "AccessDenied", Message: "Access Denied.", Resource: "/", RequestID: "REQ", HostID: "HOST"})
	resp("post_response", PostResponse{Bucket: "bkt", Key: "k", ETag: "\"e\"", Location: "http://h/bkt/k"})
	{
		acl := accessControlPolicy{}
		acl.Owner.ID = "02d6176db174dc93cb1b899f7c6078f08654445fe8cf1b6ce98d8855f66bdbf4"
		acl.Owner.DisplayName = "minio"
		acl.AccessControlList.Grants = append(acl.AccessControlList.Grants, grant{
			Grantee: grantee{XMLNS: "http://www.w3.org/2001/XMLSchema-instance", XMLXSI: "CanonicalUser", Type: "CanonicalUser", ID: "02d6176db174dc93cb1b899f7c6078f08654445fe8cf1b6ce98d8855f66bdbf4", DisplayName: "minio"},
			Permission: "FULL_CONTROL",
		})
		var buf bytes.Buffer
		if err := xml.NewEncoder(&buf).Encode(acl); err != nil {
			t.Fatal(err)
		}
		put("acl", "", buf.Bytes(), nil)
	}
	put("object_attributes", "", encodeResponse(getObjectAttributesResponse{ETag: "etag", StorageClass: "STANDARD", ObjectSize: 5,
		Checksum:    &objectAttributesChecksum{ChecksumCRC32: "c"},
		ObjectParts: &objectAttributesParts{IsTruncated: false, MaxParts: 1000, PartsCount: 1, Parts: []*objectAttributesPart{{PartNumber: 1, Size: 5, ChecksumCRC32: "c"}}}}), nil)
	{
		// STS
		ar := AssumeRoleResponse{}
		ar.Result.Credentials = auth.Credentials{AccessKey: "AK", SecretKey: "SK", SessionToken: "ST", Expiration: time.Date(2030, 1, 2, 3, 4, 5, 0, time.UTC)}
		ar.Result.AssumedRoleUser = AssumedRoleUser{AssumedRoleID: "arid", Arn: "arn"}
		ar.ResponseMetadata.RequestID = "RID"
		resp("sts_assume_role", ar)
		ev := STSErrorResponse{}
		ev.Error.Type = "Sender"
		ev.Error.Code = "InvalidParameterValue"
		ev.Error.Message = "bad"
		ev.RequestID = "RID"
		resp("sts_error", ev)
	}

	// RFC 2047 encoded words as written for x-amz-meta-* response headers (api-headers.go): input given as hex because it may
	// hold bytes that are not UTF-8
	mimeIn := [][]byte{
		{0xff, 0xfe, 0xe9, 0x80, 'a', 'b'},
		[]byte("héllo wörld"),
		[]byte(strings.Repeat("ä", 80) + strings.Repeat("ascii ", 20)),
		[]byte(strings.Repeat("abc.def ", 12) + "é tail"),
		append(append([]byte(strings.Repeat("x€", 30)), 0xe2, 0x82), []byte(strings.Repeat("y", 70))...),
		[]byte("plain ascii stays"),
		[]byte("tab\there é"),
		{0xc3, 0x28, 0xa0, 0xa1, 0xf0, 0x28, 0x8c, 0xbc},
	}
	for i, in := range mimeIn {
		put("mime_q_"+string(rune('a'+i)), hex.EncodeToString(in), []byte(mime.QEncoding.Encode("UTF-8", string(in))), nil)
		put("mime_b_"+string(rune('a'+i)), hex.EncodeToString(in), []byte(mime.BEncoding.Encode("UTF-8", string(in))), nil)
	}

	buf, err := json.MarshalIndent(out, "", " ")
	if err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(os.Getenv("ORACLE_XML_OUT"), buf, 0o644); err != nil {
		t.Fatal(err)
	}
}
