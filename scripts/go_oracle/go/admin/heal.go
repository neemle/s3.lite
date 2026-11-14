package main

import (
	"context"
	"fmt"
	"time"

	"github.com/minio/madmin-go/v3"
)

var healListItems bool

// heal runs a recursive deep heal over all buckets and prints the item results (dry run first, then a real one).
func heal(ctx context.Context, adm *madmin.AdminClient) {
	for _, dry := range []bool{true, false} {
		opts := madmin.HealOpts{Recursive: true, DryRun: dry, ScanMode: madmin.HealDeepScan}
		start, _, err := adm.Heal(ctx, "", "", opts, "", true, false)
		if err != nil {
			fmt.Printf("heal dry=%v start error: %v\n", dry, err)
			continue
		}
		items, withDetail := 0, 0
		for i := 0; i < 120; i++ {
			_, st, err := adm.Heal(ctx, "", "", opts, start.ClientToken, false, false)
			if err != nil {
				fmt.Printf("heal dry=%v poll error: %v\n", dry, err)
				break
			}
			items += len(st.Items)
			if healListItems {
				for _, it := range st.Items {
					fmt.Printf("  heal item: dry=%v %s %s/%s v=%q drives=%d detail=%q\n", dry, it.Type, it.Bucket, it.Object, it.VersionID, it.DiskCount, it.Detail)
				}
			}
			for _, it := range st.Items {
				if it.Detail != "" {
					withDetail++
					fmt.Printf("  heal item detail: %s/%s: %s\n", it.Bucket, it.Object, it.Detail)
				}
			}
			if st.Summary == "finished" || st.Summary == "stopped" {
				fmt.Printf("heal dry=%v summary=%s failure=%s\n", dry, st.Summary, st.FailureDetail)
				break
			}
			time.Sleep(time.Second)
		}
		fmt.Printf("heal dry=%v items=%d with-detail=%d\n", dry, items, withDetail)
	}
}
