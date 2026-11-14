"""Mock OpenID issuer for the features suite (needs pyjwt + cryptography: image silo-feat-oidc).
  oidc_mock.py <key.pem> [port]   serves /.well-known/openid-configuration, /jwks.json and GET /issue?sub=..&policy=..&groups=..&aud=..&ttl=..
The RSA key is created on first start and reused afterwards so tokens/JWKS stay valid across runs."""
import json
import os
import sys
import time
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import jwt
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import rsa

keyf = sys.argv[1]
port = int(sys.argv[2]) if len(sys.argv) > 2 else 8080
ISS = "http://silo-feat-oidc:%d" % port
if os.path.exists(keyf):
    key = serialization.load_pem_private_key(open(keyf, "rb").read(), None)
else:
    key = rsa.generate_private_key(65537, 2048)
    open(keyf, "wb").write(key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
pub = key.public_key().public_numbers()


def b64(n):
    import base64
    b = n.to_bytes((n.bit_length() + 7) // 8, "big")
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


JWKS = {"keys": [{"kty": "RSA", "use": "sig", "alg": "RS256", "kid": "feat-1", "n": b64(pub.n), "e": b64(pub.e)}]}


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
                        "id_token_signing_alg_values_supported": ["RS256"], "response_types_supported": ["id_token"], "subject_types_supported": ["public"],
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
            self.reply({"token": jwt.encode(claims, key, algorithm="RS256", headers={"kid": "feat-1"})})
        else:
            self.reply({"error": "not found"}, 404)

    def log_message(self, *a):
        pass


ThreadingHTTPServer(("0.0.0.0", port), H).serve_forever()
