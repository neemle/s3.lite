"""Server processes of the bed: certificates, environment, start, readiness, clean stop."""
import datetime
import ipaddress
import os
import shutil
import signal
import subprocess
import time

import s3util

CERTS = "/tmp/bed-certs"
KMS_KEY = "bed-key:MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY="
ROOT_USER, ROOT_PASSWORD = "bedroot", "bedrootsecret1"


def make_certs():
    """one self-signed end-entity certificate for 127.0.0.1, trusted by every server (replication and tier targets)"""
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec
    from cryptography.x509.oid import NameOID

    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "bed")])
    now = datetime.datetime.now(datetime.timezone.utc)
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name).public_key(key.public_key())
            .serial_number(x509.random_serial_number()).not_valid_before(now - datetime.timedelta(days=1))
            .not_valid_after(now + datetime.timedelta(days=30))
            .add_extension(x509.SubjectAlternativeName([x509.IPAddress(ipaddress.ip_address("127.0.0.1")), x509.DNSName("localhost")]), False)
            .add_extension(x509.BasicConstraints(ca=False, path_length=None), True)  # a CA:TRUE leaf is refused by rustls
            .sign(key, hashes.SHA256()))
    shutil.rmtree(CERTS, ignore_errors=True)
    os.makedirs(CERTS + "/CAs")
    pem = cert.public_bytes(serialization.Encoding.PEM)
    for path in (CERTS + "/public.crt", CERTS + "/CAs/bed.crt"):
        open(path, "wb").write(pem)
    open(CERTS + "/private.key", "wb").write(key.private_bytes(
        serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))


def profile_name():
    """the compatibility profile name: line 1 of tests/fixtures/vendor_compat.txt (the one place it is written)"""
    return open("/profile.txt", encoding="ascii").readline().strip()


def ours_env():
    if "OURS_ENV" in os.environ:
        return dict(kv.split("=", 1) for kv in os.environ["OURS_ENV"].split())
    return {"VENDOR_COMPAT": profile_name()}


class Kind:
    """one of the two servers: its binary, its own environment and the admin API it speaks"""

    def __init__(self, name, binary, extra_env, admin):
        self.name, self.binary, self.extra_env, self.admin = name, binary, extra_env, admin


class Server:
    live = []

    def __init__(self, kind, drives, logfile, port=9000, kms=True, env=None):
        self.kind, self.port, self.logfile = kind, port, logfile
        self.endpoint = "https://127.0.0.1:%d" % port
        spec = drives[0] if len(drives) == 1 else os.path.dirname(drives[0]) + "/d{1...%d}" % len(drives)
        base = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"), "HOME": "/tmp/home-%s-%d" % (kind.name, port),
            "MINIO_ROOT_USER": ROOT_USER, "MINIO_ROOT_PASSWORD": ROOT_PASSWORD, "MINIO_CI_CD": "1",
            "MINIO_BROWSER": "off", "MINIO_UPDATE": "off", "MINIO_CALLHOME_ENABLE": "off",
            "MINIO_COMPRESSION_ENABLE": "on", "MINIO_COMPRESSION_EXTENSIONS": ".txt,.log", "MINIO_COMPRESSION_MIME_TYPES": "text/csv",
            "MINIO_NOTIFY_WEBHOOK_ENABLE_BED": "on", "MINIO_NOTIFY_WEBHOOK_ENDPOINT_BED": "http://127.0.0.1:9/",
        }
        if kms:
            base["MINIO_KMS_SECRET_KEY"] = KMS_KEY
            base["MINIO_COMPRESSION_ALLOW_ENCRYPTION"] = "on"
        base.update(env or {})
        if kind.name == "ours":  # this server reads its own names only: it does not take the original's variables
            base = {("S3LITE_" + k[6:] if k.startswith("MINIO_") else k): v for k, v in base.items()}
        base.update(kind.extra_env)
        os.makedirs(base["HOME"], exist_ok=True)
        os.makedirs(os.path.dirname(logfile), exist_ok=True)
        self.log = open(logfile, "ab")
        self.log.write(b"==== start %s\n" % kind.name.encode())
        self.log.flush()
        self.proc = subprocess.Popen([kind.binary, "server", spec, "--address", "127.0.0.1:%d" % port, "--certs-dir", CERTS],
                                     env=base, stdout=self.log, stderr=subprocess.STDOUT)
        Server.live.append(self)

    def wait_ready(self, seconds=180):
        client = s3util.client(self.endpoint)
        last = None
        for _ in range(seconds * 2):
            if self.proc.poll() is not None:
                raise RuntimeError("%s server exited with %s during start, see %s" % (self.kind.name, self.proc.returncode, self.logfile))
            try:
                client.list_buckets()
                time.sleep(2)  # IAM and bucket settings load right after the first answers
                return self
            except Exception as e:  # noqa: BLE001
                last = e
                time.sleep(0.5)
        self.stop()
        raise RuntimeError("%s server not ready: %s, see %s" % (self.kind.name, last, self.logfile))

    def stop(self):
        """SIGTERM and wait; returns the exit code, or 'killed' when it had to be killed"""
        code = self.proc.poll()
        if code is None:
            self.proc.send_signal(signal.SIGTERM)
            try:
                code = self.proc.wait(90)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()
                code = "killed"
        self.log.close()
        Server.live.remove(self)
        return code


def stop_leftovers():
    for s in list(Server.live):
        s.proc.kill()
        s.proc.wait()
        Server.live.remove(s)


def scan_log(path):
    """panics and the distinct error lines of a server log"""
    panics, errors = 0, {}
    for line in open(path, "rb").read().decode("utf-8", "replace").splitlines():
        low = line.lower()
        if "panicked" in low or line.startswith("panic:") or "thread '" in low and "panic" in low:
            panics += 1
        if low.startswith(("error", "fatal")) or low.startswith("api: ") and "://" not in low or " error:" in low or '"level":"error"' in low:
            key = line[:200]
            errors[key] = errors.get(key, 0) + 1
    return panics, errors
