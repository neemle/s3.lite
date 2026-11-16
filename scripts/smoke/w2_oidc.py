"""Fake OIDC provider for AssumeRoleWithWebIdentity: discovery document, JWKS (one RSA key made at start) and GET /mint?sub=..&policy=..
(&exp=<sec>&aud=..) which answers an RS256 JWT. Listens on :8080, issuer http://$HOST:8080 (HOST = the container name)."""
import base64, json, os, time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse
import jwt
from cryptography.hazmat.primitives.asymmetric import rsa

HOST = os.environ.get("HOST", "localhost")
ISS = f"http://{HOST}:8080"
KEY = rsa.generate_private_key(public_exponent=65537, key_size=2048)
OTHER = rsa.generate_private_key(public_exponent=65537, key_size=2048)  # /mint?bad=1 signs with this one (kid unchanged)


def b64(n):
    return base64.urlsafe_b64encode(n.to_bytes((n.bit_length() + 7) // 8, "big")).rstrip(b"=").decode()


PUB = KEY.public_key().public_numbers()
JWKS = {"keys": [{"kty": "RSA", "kid": "k1", "use": "sig", "alg": "RS256", "n": b64(PUB.n), "e": b64(PUB.e)}]}
DISC = {"issuer": ISS, "jwks_uri": ISS + "/jwks", "authorization_endpoint": ISS + "/auth", "token_endpoint": ISS + "/token",
        "id_token_signing_alg_values_supported": ["RS256"], "subject_types_supported": ["public"], "response_types_supported": ["id_token"]}


class H(BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        u = urlparse(self.path); q = {k: v[0] for k, v in parse_qs(u.query).items()}
        if u.path == "/.well-known/openid-configuration":
            body = DISC
        elif u.path == "/jwks":
            body = JWKS
        elif u.path == "/mint":
            now = int(time.time())
            claims = {"iss": ISS, "sub": q.get("sub", "alice"), "aud": q.get("aud", "smoke-client"), "iat": now,
                      "exp": now + int(q.get("exp", "3600")), "policy": q.get("policy", "readonly")}
            tok = jwt.encode(claims, OTHER if q.get("bad") else KEY, algorithm="RS256", headers={"kid": "k1"})
            self.send_response(200); self.send_header("Content-Length", str(len(tok))); self.end_headers(); self.wfile.write(tok.encode())
            return
        else:
            self.send_response(404); self.send_header("Content-Length", "0"); self.end_headers(); return
        b = json.dumps(body).encode()
        self.send_response(200); self.send_header("Content-Type", "application/json"); self.send_header("Content-Length", str(len(b)))
        self.end_headers(); self.wfile.write(b)


ThreadingHTTPServer(("0.0.0.0", 8080), H).serve_forever()
