// Go reference for the DOS-83 session token layout (tests/jwt_claims_order.rs).
//
// The real internal/auth.JWTSignWithAccessKey signs jwtgo.MapClaims(m) with HS512: encoding/json writes the keys of a
// map[string]interface{} sorted, at every nesting level, so the same claims always give the same token bytes. HMAC is
// deterministic, so the fixture holds complete tokens. Regenerate with scripts/gen_go_jwtclaims.sh.
package main

import (
	"encoding/json"
	"os"

	"github.com/minio/minio/internal/auth"
)

type tok struct {
	AccessKey string         `json:"accessKey"`
	Secret    string         `json:"secret"`
	Claims    map[string]any `json:"claims"`
	Token     string         `json:"token"`
}

func main() {
	cases := []map[string]any{
		{"exp": 1893456000, "parent": "root", "sa-policy": "inherited-policy"},
		{"zeta": "z", "alpha": "a", "mid": map[string]any{"y": 1, "b": []any{map[string]any{"q": 1, "c": 2}}, "a": true}, "exp": 4102444800},
		{"ldapUser": "uid=u,dc=x", "ldapUsername": "u", "exp": 1700000000, "ldap:cn": "U User", "ldapGroups": []any{"g2", "g1"}},
		{"policy": "eyJWZXJzaW9uIjoiMjAxMi0xMC0xNyJ9", "exp": 1800000000, "iss": "https://idp/", "sub": "s", "aud": "minio", "nested": map[string]any{"B": 1.5, "A": nil, "C": "<&>"}},
	}
	var out []tok
	for i, c := range cases {
		cp := map[string]any{}
		for k, v := range c {
			cp[k] = v
		}
		ak := []string{"AKTEST0001", "AKTEST0002", "AKTEST0003", "AKTEST0004"}[i]
		secret := "super-secret-key-" + ak
		token, err := auth.JWTSignWithAccessKey(ak, cp, secret)
		if err != nil {
			panic(err)
		}
		out = append(out, tok{AccessKey: ak, Secret: secret, Claims: c, Token: token})
	}
	enc := json.NewEncoder(os.Stdout)
	enc.SetEscapeHTML(false)
	enc.SetIndent("", " ")
	if err := enc.Encode(out); err != nil {
		panic(err)
	}
}
