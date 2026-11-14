"""Mock OpenID issuer for the features suite (needs pyjwt + cryptography: image s3lite-feat-oidc).
  oidc_mock.py <key.pem> [port]   serves /.well-known/openid-configuration, /jwks.json and GET /issue?sub=..&policy=..&groups=..&aud=..&ttl=..
The key is created on first start and reused afterwards so tokens/JWKS stay valid across runs.
OIDC_ALG (env, default RS256) selects the signing algorithm: RS256 | ES256 | ES384 | ES512 (EC key, JWKS kty EC)."""
import json
import os
import sys
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import jwt
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ec, rsa

keyf = sys.argv[1]
port = int(sys.argv[2]) if len(sys.argv) > 2 else 8080
ISS = "http://s3lite-feat-oidc:%d" % port
ALG = os.environ.get("OIDC_ALG", "RS256")
CURVES = {"ES256": (ec.SECP256R1(), "P-256", 32), "ES384": (ec.SECP384R1(), "P-384", 48), "ES512": (ec.SECP521R1(), "P-521", 66)}
if os.path.exists(keyf):
    key = serialization.load_pem_private_key(open(keyf, "rb").read(), None)
else:
    key = rsa.generate_private_key(65537, 2048) if ALG == "RS256" else ec.generate_private_key(CURVES[ALG][0])
    open(keyf, "wb").write(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
pub = key.public_key().public_numbers()


def b64(n):
    import base64
    b = n.to_bytes((n.bit_length() + 7) // 8, "big")
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


if ALG == "RS256":
    JWKS = {"keys": [{"kty": "RSA", "use": "sig", "alg": "RS256", "kid": "feat-1", "n": b64(pub.n), "e": b64(pub.e)}]}
else:
    _c = CURVES[ALG]
    _pad = lambda n: n.to_bytes(_c[2], "big")
    import base64 as _b
    _e = lambda b: _b.urlsafe_b64encode(b).rstrip(b"=").decode()
    JWKS = {"keys": [{"kty": "EC", "use": "sig", "alg": ALG, "kid": "feat-1", "crv": _c[1], "x": _e(_pad(pub.x)), "y": _e(_pad(pub.y))}]}


class H(BaseHTTPRequestHandler):
    def reply(self, obj, code=200):
        b = json.dumps(obj).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(b)))
        self.end_headers()
        self.wfile.write(b)

    def do_GET(self):
        u = urllib.parse.urlparse(self.path)
        q = {k: v[0] for k, v in urllib.parse.parse_qs(u.query).items()}
        if u.path == "/.well-known/openid-configuration":
            self.reply({"issuer": ISS, "jwks_uri": ISS + "/jwks.json", "authorization_endpoint": ISS + "/auth", "token_endpoint": ISS + "/token",
                        "id_token_signing_alg_values_supported": [ALG], "response_types_supported": ["id_token"], "subject_types_supported": ["public"],
                        "userinfo_endpoint": ISS + "/userinfo"})
        elif u.path == "/jwks.json":
            self.reply(JWKS)
        elif u.path == "/issue":
            now = int(time.time())
            claims = {"iss": ISS, "sub": q.get("sub", "alice"), "aud": q.get("aud", "feat-client"), "iat": now, "exp": now + int(q.get("ttl", "3600")),
                      "email": q.get("sub", "alice") + "@example.org"}
            if "policy" in q:
                claims["policy"] = q["policy"].split(",") if "," in q["policy"] else q["policy"]
            if "groups" in q:
                claims["groups"] = q["groups"].split(",")
            self.reply({"token": jwt.encode(claims, key, algorithm=ALG, headers={"kid": "feat-1"})})
        else:
            self.reply({"error": "not found"}, 404)

    def log_message(self, *a):
        pass


ThreadingHTTPServer(("0.0.0.0", port), H).serve_forever()
