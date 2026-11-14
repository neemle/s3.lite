package policy

import "sort"

// DumpInternals exposes the unexported tables for the differential test (overlay file, never part of silo-pkg).
func DumpInternals() map[string]any {
	keys := func(m map[Action]struct{}) []string {
		out := []string{}
		for k := range m {
			out = append(out, string(k))
		}
		sort.Strings(out)
		return out
	}
	kms := []string{}
	for k := range supportedKMSActions {
		kms = append(kms, string(k))
	}
	sort.Strings(kms)
	sts := []string{}
	for k := range supportedSTSActions {
		sts = append(sts, string(k))
	}
	sort.Strings(sts)
	implicit := map[string][]string{}
	for k, v := range implicitActions {
		implicit[string(k)] = keys(v)
	}
	sens := map[Action]struct{}{}
	for k := range sensitiveBucketMutationActions {
		sens[k] = struct{}{}
	}
	tbl := map[string][]string{}
	for a, s := range tableActionConditionKeyMap {
		l := []string{}
		for k := range s {
			l = append(l, k.String())
		}
		sort.Strings(l)
		tbl[string(a)] = l
	}
	adm := map[string][]string{}
	for a, s := range adminActionConditionKeyMap {
		l := []string{}
		for k := range s {
			l = append(l, k.String())
		}
		sort.Strings(l)
		adm[string(a)] = l
	}
	stsm := map[string][]string{}
	for a, s := range stsActionConditionKeyMap {
		l := []string{}
		for k := range s {
			l = append(l, k.String())
		}
		sort.Strings(l)
		stsm[string(a)] = l
	}
	return map[string]any{
		"kmsActions":       kms,
		"stsActions":       sts,
		"implicitActions":  implicit,
		"sensitiveBucket":  keys(sens),
		"tableKeyMap":      tbl,
		"adminKeyMap":      adm,
		"stsKeyMap":        stsm,
	}
}
