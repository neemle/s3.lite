// jwtgen: emits JSON fixtures of tokens signed with every algorithm the Go server verifies for OpenID
// (RS256/384/512, ES256/384/512, RS3256/3384/3512, ES3256/3384/3512, EdDSA) together with the JWKS that
// verifies them and the verdict of the real Go code path (internal/config/identity/openid JWKS decoding,
// jwt/v4 parser with the Validate() ValidMethods list) for good and damaged tokens.
// Built through the overlay as ./cmd/jwtgen of the Go tree (see scripts/go_oracle/go/overlay.json).
package main

import (
	"crypto"
	"crypto/ecdsa"
	"crypto/ed25519"
	"crypto/elliptic"
	"crypto/rand"
	"crypto/rsa"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"math/big"
	"os"
	"strings"

	jwtgo "github.com/golang-jwt/jwt/v4"
	"github.com/minio/minio/internal/config/identity/openid"
)

var enc = base64.RawURLEncoding

type Case struct {
	Name    string `json:"name"`
	Token   string `json:"token"`
	GoOK    bool   `json:"go_ok"`
	GoError string `json:"go_error"`
	// verdict of the jwt/v4 parser without a ValidMethods list (library level; EdDSA verifies here)
	GoLibOK    bool   `json:"go_lib_ok"`
	GoLibError string `json:"go_lib_error"`
}

type Entry struct {
	Alg   string          `json:"alg"`
	Kid   string          `json:"kid"`
	JWKS  json.RawMessage `json:"jwks"` // {"keys":[...]} as served by an IdP (public part only)
	Cases []Case          `json:"cases"`
}

var validMethods = []string{
	"RS256", "RS384", "RS512",
	"ES256", "ES384", "ES512",
	"RS3256", "RS3384", "RS3512",
	"ES3256", "ES3384", "ES3512",
}

func pad(b []byte, n int) []byte {
	if len(b) >= n {
		return b
	}
	return append(make([]byte, n-len(b)), b...)
}

func jwkRSA(pub *rsa.PublicKey, kid, alg string) map[string]string {
	return map[string]string{"kty": "RSA", "use": "sig", "kid": kid, "alg": alg,
		"n": enc.EncodeToString(pub.N.Bytes()), "e": enc.EncodeToString(big.NewInt(int64(pub.E)).Bytes())}
}

func jwkEC(pub *ecdsa.PublicKey, kid, alg, crv string, size int) map[string]string {
	return map[string]string{"kty": "EC", "use": "sig", "kid": kid, "alg": alg, "crv": crv,
		"x": enc.EncodeToString(pad(pub.X.Bytes(), size)), "y": enc.EncodeToString(pad(pub.Y.Bytes(), size))}
}

func tamper(tok string) string {
	p := strings.Split(tok, ".")
	raw, _ := enc.DecodeString(p[1])
	var m map[string]any
	_ = json.Unmarshal(raw, &m)
	m["sub"] = "mallory"
	nb, _ := json.Marshal(m)
	p[1] = enc.EncodeToString(nb)
	return strings.Join(p, ".")
}

func flipSig(tok string) string {
	p := strings.Split(tok, ".")
	sig, _ := enc.DecodeString(p[2])
	sig[len(sig)/2] ^= 0x01
	p[2] = enc.EncodeToString(sig)
	return strings.Join(p, ".")
}

func truncSig(tok string) string {
	p := strings.Split(tok, ".")
	sig, _ := enc.DecodeString(p[2])
	p[2] = enc.EncodeToString(sig[:len(sig)-1])
	return strings.Join(p, ".")
}

type keyFn func(kid string) (any, error)

// newKeyFn decodes a JWKS document with the server's own openid.JWKS.DecodePublicKey (keys by kid).
func newKeyFn(doc []byte) keyFn {
	var j openid.JWKS
	if err := json.Unmarshal(doc, &j); err != nil {
		panic(err)
	}
	m := map[string]any{}
	for _, k := range j.Keys {
		pk, err := k.DecodePublicKey()
		if err != nil {
			panic(err)
		}
		m[k.Kid] = pk
	}
	return func(kid string) (any, error) {
		if pk, ok := m[kid]; ok {
			return pk, nil
		}
		return nil, fmt.Errorf("No public key found for kid %s", kid)
	}
}

func verify(tok string, pub keyFn, methods []string) (bool, string) {
	jp := new(jwtgo.Parser)
	jp.ValidMethods = methods
	claims := jwtgo.MapClaims{}
	t, err := jp.ParseWithClaims(tok, &claims, func(t *jwtgo.Token) (any, error) {
		kid, ok := t.Header["kid"].(string)
		if !ok {
			return nil, fmt.Errorf("Invalid kid value %v", t.Header["kid"])
		}
		return pub(kid)
	})
	if err != nil {
		return false, err.Error()
	}
	return t.Valid, ""
}

func main() {
	out := []Entry{}
	rsaKey, _ := rsa.GenerateKey(rand.Reader, 2048)
	rsaOther, _ := rsa.GenerateKey(rand.Reader, 2048)
	edPub, edPriv, _ := ed25519.GenerateKey(rand.Reader)
	_, edOther, _ := ed25519.GenerateKey(rand.Reader)

	type spec struct {
		alg   string
		sm    jwtgo.SigningMethod
		curve elliptic.Curve
		crv   string
		size  int
	}
	specs := []spec{
		{"RS256", jwtgo.SigningMethodRS256, nil, "", 0}, {"RS384", jwtgo.SigningMethodRS384, nil, "", 0}, {"RS512", jwtgo.SigningMethodRS512, nil, "", 0},
		{"RS3256", openidRSA("RS3256"), nil, "", 0}, {"RS3384", openidRSA("RS3384"), nil, "", 0}, {"RS3512", openidRSA("RS3512"), nil, "", 0},
		{"ES256", jwtgo.SigningMethodES256, elliptic.P256(), "P-256", 32}, {"ES384", jwtgo.SigningMethodES384, elliptic.P384(), "P-384", 48}, {"ES512", jwtgo.SigningMethodES512, elliptic.P521(), "P-521", 66},
		{"ES3256", jwtgo.GetSigningMethod("ES3256"), elliptic.P256(), "P-256", 32}, {"ES3384", jwtgo.GetSigningMethod("ES3384"), elliptic.P384(), "P-384", 48}, {"ES3512", jwtgo.GetSigningMethod("ES3512"), elliptic.P521(), "P-521", 66},
		{"EdDSA", jwtgo.SigningMethodEdDSA, nil, "Ed25519", 32},
	}
	claims := func(sub string, exp int64) jwtgo.MapClaims {
		return jwtgo.MapClaims{"iss": "https://idp.example", "aud": "silo-client", "sub": sub, "policy": "readwrite", "exp": exp, "iat": 1700000000}
	}
	for _, sp := range specs {
		kid := "kid-" + sp.alg
		var signKey, otherKey any
		var jwk map[string]string
		var dec keyFn
		switch {
		case strings.HasPrefix(sp.alg, "RS"):
			signKey, otherKey = rsaKey, rsaOther
			jwk = jwkRSA(&rsaKey.PublicKey, kid, sp.alg)
		case sp.alg == "EdDSA":
			signKey, otherKey = edPriv, edOther
			jwk = map[string]string{"kty": "OKP", "use": "sig", "kid": kid, "alg": "EdDSA", "crv": "Ed25519", "x": enc.EncodeToString(edPub)}
		default:
			k, _ := ecdsa.GenerateKey(sp.curve, rand.Reader)
			o, _ := ecdsa.GenerateKey(sp.curve, rand.Reader)
			signKey, otherKey = k, o
			jwk = jwkEC(&k.PublicKey, kid, sp.alg, sp.crv, sp.size)
		}
		jwksDoc, _ := json.Marshal(map[string]any{"keys": []any{jwk}})
		dec = newKeyFn(jwksDoc)

		sign := func(c jwtgo.MapClaims, key any) string {
			t := jwtgo.NewWithClaims(sp.sm, c)
			t.Header["kid"] = kid
			s, err := t.SignedString(key)
			if err != nil {
				fmt.Fprintln(os.Stderr, sp.alg, err)
				os.Exit(1)
			}
			return s
		}
		good := sign(claims("alice", 4102444800), signKey)
		e := Entry{Alg: sp.alg, Kid: kid, JWKS: jwksDoc}
		add := func(name, tok string) {
			ok, msg := verify(tok, dec, validMethods)
			lok, lmsg := verify(tok, dec, nil)
			e.Cases = append(e.Cases, Case{name, tok, ok, msg, lok, lmsg})
		}
		add("good", good)
		add("tampered_payload", tamper(good))
		add("flipped_signature", flipSig(good))
		add("truncated_signature", truncSig(good))
		add("wrong_key", sign(claims("alice", 4102444800), otherKey))
		add("expired", sign(claims("alice", 1700000100), signKey))
		out = append(out, e)
	}
	_ = crypto.SHA256
	b, _ := json.MarshalIndent(out, "", " ")
	fmt.Println(string(b))
}

func openidRSA(name string) jwtgo.SigningMethod {
	return jwtgo.GetSigningMethod(name)
}
