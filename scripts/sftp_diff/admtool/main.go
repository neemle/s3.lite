// admtool: tiny admin client used by the SFTP differential tests.
//   admtool <endpoint> <root-ak> <root-sk> adduser <ak> <sk> [policy]
//   admtool ... svcacct <parent-ak> <svc-ak> <svc-sk>
//   admtool ... mkbucket <bucket>
//   admtool ... ldappolicy <user-dn> <policy>
//   admtool ... dump | get <bucket> <key>
package main

import (
	"context"
	"crypto/sha256"
	"fmt"
	"io"
	"os"
	"sort"

	"github.com/minio/madmin-go/v3"
	"github.com/minio/minio-go/v7"
	"github.com/minio/minio-go/v7/pkg/credentials"
)

func must(err error) {
	if err != nil {
		fmt.Fprintln(os.Stderr, "error:", err)
		os.Exit(1)
	}
}

func main() {
	a := os.Args
	ep, ak, sk, cmd := a[1], a[2], a[3], a[4]
	ctx := context.Background()
	adm, err := madmin.NewWithOptions(ep, &madmin.Options{Creds: credentials.NewStaticV4(ak, sk, "")})
	must(err)
	switch cmd {
	case "adduser":
		must(adm.AddUser(ctx, a[5], a[6]))
		if len(a) > 7 {
			_, err = adm.AttachPolicy(ctx, madmin.PolicyAssociationReq{Policies: []string{a[7]}, User: a[5]})
			must(err)
		}
	case "svcacct":
		_, err = adm.AddServiceAccount(ctx, madmin.AddServiceAccountReq{TargetUser: a[5], AccessKey: a[6], SecretKey: a[7]})
		must(err)
	case "ldappolicy":
		_, err = adm.AttachPolicyLDAP(ctx, madmin.PolicyAssociationReq{Policies: []string{a[6]}, User: a[5]})
		must(err)
	case "mkbucket":
		c, err := minio.New(ep, &minio.Options{Creds: credentials.NewStaticV4(ak, sk, "")})
		must(err)
		must(c.MakeBucket(ctx, a[5], minio.MakeBucketOptions{}))
	case "dump":
		c, err := minio.New(ep, &minio.Options{Creds: credentials.NewStaticV4(ak, sk, "")})
		must(err)
		dump(ctx, c, a[5:])
	case "get":
		c, err := minio.New(ep, &minio.Options{Creds: credentials.NewStaticV4(ak, sk, "")})
		must(err)
		o, err := c.GetObject(ctx, a[5], a[6], minio.GetObjectOptions{})
		must(err)
		h := sha256.New()
		n, err := io.Copy(h, o)
		must(err)
		fmt.Println(n, fmt.Sprintf("%x", h.Sum(nil)))
		return
	default:
		must(fmt.Errorf("unknown command %s", cmd))
	}
	fmt.Println("ok")
}

// dump prints every bucket and object (key, size, content type, etag kind, sha256 of the content).
func dump(ctx context.Context, c *minio.Client, only []string) {
	bs, err := c.ListBuckets(ctx)
	must(err)
	var names []string
	for _, b := range bs {
		names = append(names, b.Name)
	}
	sort.Strings(names)
	for _, b := range names {
		fmt.Println("bucket", b)
		for o := range c.ListObjects(ctx, b, minio.ListObjectsOptions{Recursive: true}) {
			must(o.Err)
			st, err := c.StatObject(ctx, b, o.Key, minio.StatObjectOptions{Checksum: true})
			must(err)
			etag := "single"
			if len(st.ETag) > 0 && containsDash(st.ETag) {
				etag = "multipart"
			}
			h := sha256.New()
			if st.Size > 0 && st.Size < 64<<20 {
				g, err := c.GetObject(ctx, b, o.Key, minio.GetObjectOptions{})
				must(err)
				io.Copy(h, g)
			}
			fmt.Println(fmt.Sprintf("  %s size=%d type=%q etag=%s crc32c=%v sha256=%x", o.Key, st.Size, st.ContentType, etag, st.ChecksumCRC32C != "", h.Sum(nil)[:6]))
		}
	}
}

func containsDash(s string) bool {
	for _, r := range s {
		if r == '-' {
			return true
		}
	}
	return false
}
