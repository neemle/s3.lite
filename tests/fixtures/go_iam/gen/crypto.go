package main

import (
	"bytes"
	"context"
	"crypto/aes"
	"crypto/cipher"
	"crypto/hmac"
	"crypto/sha256"
	"encoding/base64"
	"encoding/json"
	"fmt"
	"os"
	"path"
	"path/filepath"

	"github.com/minio/madmin-go/v3"
	"github.com/minio/minio/internal/config"
	"github.com/minio/minio/internal/crypto"
	"github.com/minio/minio/internal/kms"
	"github.com/pgsty/silo-pkg/v3/policy"
	"github.com/secure-io/sio-go"
	"github.com/secure-io/sio-go/sioutil"
	"golang.org/x/crypto/argon2"
	"golang.org/x/crypto/pbkdf2"
)

// Fixed, public test inputs shared with tests/golden_iam_crypto.rs.
const (
	rootCred   = "rootuser:rootsecret123"
	kmsSecret  = "iam-test-key:AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8=" // key bytes 0..31
	plainJSON  = `{"version":1,"credentials":{"accessKey":"alice","secretKey":"alicesecret123","status":"enabled"},"updatedAt":"2026-01-02T03:04:05.123456789Z"}`
	iamObjPath = "config/iam/users/alice/identity.json"
)

// Vectors is the JSON written by `crypto` and read by the Rust golden test.
type Vectors struct {
	RootCred string `json:"rootCred"`
	Plain    string `json:"plain"`
	KMSKey   string `json:"kmsSecretKey"`
	IAMPath  string `json:"iamObjPath"`

	MadminAES      []byte `json:"madminAES"`      // EncryptData, AES-256-GCM, argon2id
	MadminChaCha   []byte `json:"madminChaCha"`   // EncryptData, ChaCha20-Poly1305, argon2id
	MadminPBKDF2   []byte `json:"madminPBKDF2"`   // FIPS variant: PBKDF2 + AES-256-GCM
	MadminBig      []byte `json:"madminBig"`      // multi package (> 64 KiB) AES


	ConfigEnc       []byte `json:"configEnc"`       // config.EncryptBytes with ctx {".minio.sys": ".minio.sys/<path>"}
	ConfigEncLegacy []byte `json:"configEncLegacy"` // ... ctx {".minio.sys": "<path>"}

	DEKPlaintext  []byte `json:"dekPlaintext"`  // builtin KMS GenerateKey, ctx {"bucket":"bucket/object"}
	DEKCiphertext []byte `json:"dekCiphertext"` //
	DEKLegacyJSON []byte `json:"dekLegacyJSON"` // legacy JSON ciphertext format (AES-256-GCM-HMAC-SHA-256)
	DEKLegacyPlain []byte `json:"dekLegacyPlain"`

	// object key sealing (internal/crypto)
	ExtKey      []byte `json:"extKey"`
	SealIV      []byte `json:"sealIV"`
	ObjectKey   []byte `json:"objectKey"`
	SealedKey   []byte `json:"sealedKey"` // 64 bytes
	SealDomain  string `json:"sealDomain"`
	SealBucket  string `json:"sealBucket"`
	SealObject  string `json:"sealObject"`
	SealedETag  []byte `json:"sealedETag"`
	PlainETag   []byte `json:"plainETag"`
	PartKey1    []byte `json:"partKey1"`
	S3Meta      map[string]string `json:"s3Metadata"` // SSE-S3 metadata created with the builtin KMS
	S3MetaObjKey []byte `json:"s3MetadataObjectKey"`

	// built-in canned policies (silo-pkg policy.DefaultPolicies), in Go order
	DefaultPolicyNames []string                   `json:"defaultPolicyNames"`
	DefaultPolicies    map[string]json.RawMessage `json:"defaultPolicies"`
}

func rnd(n int) []byte { b, _ := sioutil.Random(n); return b }

// encryptWith replicates madmin.EncryptData for algorithms the host CPU would not pick.
func encryptWith(id byte, password string, data []byte) []byte {
	salt := rnd(32)
	var key []byte
	var stream *sio.Stream
	var err error
	switch id {
	case 0, 1:
		key = argon2.IDKey([]byte(password), salt, 1, 64*1024, 4, 32)
		if id == 0 {
			stream, err = sio.AES_256_GCM.Stream(key)
		} else {
			stream, err = sio.ChaCha20Poly1305.Stream(key)
		}
	case 2:
		key = pbkdf2.Key([]byte(password), salt, 8192, 32, sha256.New)
		stream, err = sio.AES_256_GCM.Stream(key)
	}
	die(err)
	nonce := rnd(stream.NonceSize())
	var out bytes.Buffer
	out.Write(salt)
	out.WriteByte(id)
	out.Write(nonce)
	w := stream.EncryptWriter(&out, nonce, nil)
	_, err = w.Write(data)
	die(err)
	die(w.Close())
	return out.Bytes()
}

func genCrypto(args []string) error {
	dir := args[0]
	v := Vectors{RootCred: rootCred, Plain: plainJSON, KMSKey: kmsSecret, IAMPath: iamObjPath}
	big := bytes.Repeat([]byte("0123456789abcdefghijklmnopqrstuvwxyz"), 1834) // 66024 bytes -> 2 DARE packages

	var err error
	v.MadminAES = encryptWith(0, rootCred, []byte(plainJSON))
	v.MadminChaCha = encryptWith(1, rootCred, []byte(plainJSON))
	v.MadminPBKDF2 = encryptWith(2, rootCred, []byte(plainJSON))
	v.MadminBig = encryptWith(0, rootCred, big)
	// The real function must produce something its own decrypt accepts; also exercised by checkcrypto.
	real, err := madmin.EncryptData(rootCred, []byte(plainJSON))
	die(err)
	if pt, err := madmin.DecryptData(rootCred, bytes.NewReader(real)); err != nil || string(pt) != plainJSON {
		return fmt.Errorf("madmin round trip: %v", err)
	}

	k, err := kms.ParseSecretKey(kmsSecret)
	die(err)
	v.ConfigEnc, err = config.EncryptBytes(k, []byte(plainJSON), kms.Context{".minio.sys": path.Join(".minio.sys", iamObjPath)})
	die(err)
	v.ConfigEncLegacy, err = config.EncryptBytes(k, []byte(plainJSON), kms.Context{".minio.sys": iamObjPath})
	die(err)

	dek, err := k.GenerateKey(context.Background(), &kms.GenerateKeyRequest{Name: "iam-test-key", AssociatedData: kms.Context{"bucket": "bucket/object"}})
	die(err)
	v.DEKPlaintext, v.DEKCiphertext = dek.Plaintext, dek.Ciphertext

	// legacy JSON ciphertext: {"aead":"AES-256-GCM-HMAC-SHA-256","id":..,"iv":..,"nonce":..,"bytes":..}
	{
		masterKey := make([]byte, 32)
		for i := range masterKey {
			masterKey[i] = byte(i)
		}
		iv, nonce := rnd(16), rnd(12)
		mac := hmac.New(sha256.New, masterKey)
		mac.Write(iv)
		blk, _ := aes.NewCipher(mac.Sum(nil))
		g, _ := cipher.NewGCM(blk)
		pt := rnd(32)
		ad, _ := kms.Context{"bucket": "bucket/object"}.MarshalText()
		ct := g.Seal(nil, nonce, pt, ad)
		j, _ := json.Marshal(map[string]any{"aead": "AES-256-GCM-HMAC-SHA-256", "id": "iam-test-key", "iv": iv, "nonce": nonce, "bytes": ct})
		v.DEKLegacyJSON = j
		v.DEKLegacyPlain = pt
	}

	// object key sealing
	v.ExtKey = rnd(32)
	v.SealIV = rnd(32)
	ok := crypto.GenerateKey(v.ExtKey, nil)
	v.ObjectKey = ok[:]
	var iv32 [32]byte
	copy(iv32[:], v.SealIV)
	v.SealDomain, v.SealBucket, v.SealObject = "SSE-S3", "bucket", "dir/object.bin"
	sealed := ok.Seal(v.ExtKey, iv32, v.SealDomain, v.SealBucket, v.SealObject)
	v.SealedKey = sealed.Key[:]
	v.PlainETag = rnd(16)
	v.SealedETag = ok.SealETag(v.PlainETag)
	pk := ok.DerivePartKey(1)
	v.PartKey1 = pk[:]

	// SSE-S3 metadata with the builtin KMS, exactly as the PUT path writes it
	{
		dek, err := k.GenerateKey(context.Background(), &kms.GenerateKeyRequest{Name: "iam-test-key", AssociatedData: kms.Context{"bucket": path.Join("bucket", "dir/object.bin")}})
		die(err)
		objKey := crypto.GenerateKey(dek.Plaintext, nil)
		sk := objKey.Seal(dek.Plaintext, crypto.GenerateIV(nil), crypto.S3.String(), "bucket", "dir/object.bin")
		v.S3Meta = crypto.S3.CreateMetadata(map[string]string{}, dek.KeyID, dek.Ciphertext, sk)
		v.S3MetaObjKey = objKey[:]
		// sanity: Go unseals it
		got, err := crypto.S3.UnsealObjectKey(k, v.S3Meta, "bucket", "dir/object.bin")
		die(err)
		if got != objKey {
			return fmt.Errorf("self check: unseal mismatch")
		}
	}

	v.DefaultPolicies = map[string]json.RawMessage{}
	for _, dp := range policy.DefaultPolicies {
		pb, err := json.Marshal(dp.Definition)
		die(err)
		v.DefaultPolicyNames = append(v.DefaultPolicyNames, dp.Name)
		v.DefaultPolicies[dp.Name] = pb
	}

	b, _ := json.MarshalIndent(v, "", " ")
	return os.WriteFile(filepath.Join(dir, "crypto_vectors.json"), b, 0o644)
}

// RustOut is what the Rust test writes for Go to verify.
type RustOut struct {
	MadminAES    []byte            `json:"madminAES"`
	MadminChaCha []byte            `json:"madminChaCha"`
	MadminBig    []byte            `json:"madminBig"`
	ConfigEnc    []byte            `json:"configEnc"`
	ConfigEncLegacy []byte         `json:"configEncLegacy"`
	DEKCiphertext []byte           `json:"dekCiphertext"` // for ctx {"bucket":"bucket/object"}; plaintext in DEKPlaintext
	DEKPlaintext []byte            `json:"dekPlaintext"`
	S3Meta       map[string]string `json:"s3Metadata"`
	S3MetaObjKey []byte            `json:"s3MetadataObjectKey"`
	SealedKey    []byte            `json:"sealedKey"`
	SealedETag   []byte            `json:"sealedETag"`
}

func checkCrypto(args []string) error {
	dir := args[0]
	raw, err := os.ReadFile(filepath.Join(dir, "crypto_vectors.json"))
	die(err)
	var v Vectors
	die(json.Unmarshal(raw, &v))
	raw, err = os.ReadFile(filepath.Join(dir, "rust_out.json"))
	die(err)
	var r RustOut
	die(json.Unmarshal(raw, &r))

	fails := 0
	check := func(name string, err error) {
		if err != nil {
			fails++
			fmt.Printf("FAIL %s: %v\n", name, err)
		} else {
			fmt.Printf("ok   %s\n", name)
		}
	}
	dec := func(name string, ct []byte, want []byte) {
		pt, err := madmin.DecryptData(v.RootCred, bytes.NewReader(ct))
		if err == nil && !bytes.Equal(pt, want) {
			err = fmt.Errorf("plaintext mismatch")
		}
		check(name, err)
	}
	dec("go decrypts rust madmin AES", r.MadminAES, []byte(v.Plain))
	dec("go decrypts rust madmin ChaCha", r.MadminChaCha, []byte(v.Plain))
	dec("go decrypts rust madmin big", r.MadminBig, bytes.Repeat([]byte("0123456789abcdefghijklmnopqrstuvwxyz"), 1834))
	check("rust madmin AES is recognised", func() error {
		if !madmin.IsEncrypted(r.MadminAES) {
			return fmt.Errorf("IsEncrypted false")
		}
		return nil
	}())

	k, err := kms.ParseSecretKey(v.KMSKey)
	die(err)
	cdec := func(name string, ct []byte, ad kms.Context) {
		pt, err := config.DecryptBytes(context.Background(), k, ct, ad)
		if err == nil && string(pt) != v.Plain {
			err = fmt.Errorf("plaintext mismatch")
		}
		check(name, err)
	}
	cdec("go decrypts rust config.EncryptBytes", r.ConfigEnc, kms.Context{".minio.sys": path.Join(".minio.sys", v.IAMPath)})
	cdec("go decrypts rust config.EncryptBytes (legacy ctx)", r.ConfigEncLegacy, kms.Context{".minio.sys": v.IAMPath})

	pt, err := k.Decrypt(context.Background(), &kms.DecryptRequest{Name: "iam-test-key", Ciphertext: r.DEKCiphertext, AssociatedData: kms.Context{"bucket": "bucket/object"}})
	if err == nil && !bytes.Equal(pt, r.DEKPlaintext) {
		err = fmt.Errorf("DEK plaintext mismatch")
	}
	check("go decrypts rust builtin-KMS DEK", err)

	got, err := crypto.S3.UnsealObjectKey(k, r.S3Meta, "bucket", "dir/object.bin")
	if err == nil && !bytes.Equal(got[:], r.S3MetaObjKey) {
		err = fmt.Errorf("object key mismatch")
	}
	check("go unseals rust SSE-S3 metadata", err)

	// sealed object key and etag using the Go ExtKey/IV/ObjectKey from vectors
	var ok crypto.ObjectKey
	var sk crypto.SealedKey
	copy(sk.Key[:], r.SealedKey)
	copy(sk.IV[:], v.SealIV)
	sk.Algorithm = crypto.SealAlgorithm
	err = ok.Unseal(v.ExtKey, sk, v.SealDomain, v.SealBucket, v.SealObject)
	if err == nil && !bytes.Equal(ok[:], v.ObjectKey) {
		err = fmt.Errorf("object key mismatch")
	}
	check("go unseals rust sealed key", err)
	var objKey crypto.ObjectKey
	copy(objKey[:], v.ObjectKey)
	et, err := objKey.UnsealETag(r.SealedETag)
	if err == nil && !bytes.Equal(et, v.PlainETag) {
		err = fmt.Errorf("etag mismatch")
	}
	check("go unseals rust sealed etag", err)

	_ = base64.StdEncoding
	if fails > 0 {
		return fmt.Errorf("%d checks failed", fails)
	}
	return nil
}
