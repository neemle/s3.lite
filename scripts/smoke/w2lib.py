"""Shared helpers of the wave 2 smoke cases (python clients): PASS/FAIL accounting, boto3 clients, signed admin REST calls,
the mc binary (mounted at /mcbin/mc) and polling. Env: EP, AK, SK (root credentials), optional MCBIN."""
import hashlib, os, subprocess, sys, time, traceback
import boto3, requests
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.config import Config
from botocore.credentials import Credentials

EP, AK, SK = os.environ["EP"], os.environ["AK"], os.environ["SK"]
MC = os.environ.get("MCBIN", "/mcbin/mc")
R = {"pass": 0, "fail": 0}
CASES = set(a.replace("-", "_") for a in sys.argv[1:] if not a.startswith("-"))
os.environ.setdefault("MC_CONFIG_DIR", "/tmp/mc")


def res(name, cond, why=""):
    R["pass" if cond else "fail"] += 1
    print("PASS" if cond else "FAIL", name, *([] if cond else ["::", str(why)[:400].replace("\n", " ")]), flush=True)
    return bool(cond)


def case(fn):
    """decorator: run the case now (when selected by argv), a crash is a FAIL line"""
    if CASES and fn.__name__ not in CASES:
        return fn
    print("-- case", fn.__name__, flush=True)
    try:
        fn()
    except Exception as e:  # noqa: BLE001
        res(fn.__name__ + "-crash", False, f"{type(e).__name__}: {e} {traceback.format_exc().splitlines()[-3:]}")
    return fn


def finish():
    print(f"SUMMARY pass={R['pass']} fail={R['fail']}")
    sys.exit(1 if R["fail"] else 0)


def s3client(ep=None, ak=None, sk=None, token=None, attempts=1):
    cfg = Config(signature_version="s3v4", retries={"max_attempts": attempts}, s3={"addressing_style": "path"},
                 request_checksum_calculation="when_required", response_checksum_validation="when_required")
    return boto3.client("s3", endpoint_url=ep or EP, aws_access_key_id=ak or AK, aws_secret_access_key=sk or SK,
                        aws_session_token=token, region_name="us-east-1", config=cfg)


def code_of(e):
    r = getattr(e, "response", {}) or {}
    return (r.get("Error", {}).get("Code"), r.get("ResponseMetadata", {}).get("HTTPStatusCode"))


def fails(fn, *codes):
    """run fn; True when it raised a ClientError whose code or http status is in codes (any error when no codes)"""
    try:
        fn()
    except Exception as e:  # noqa: BLE001
        c = code_of(e)
        return (not codes) or c[0] in codes or c[1] in codes, c
    return False, "no error"


def admin(method, path, body=b"", creds=None, ep=None, token=None):
    ep = ep or EP
    ak, sk = creds or (AK, SK)
    h = {"x-amz-content-sha256": hashlib.sha256(body).hexdigest()}
    if token:
        h["x-amz-security-token"] = token
    req = AWSRequest(method=method, url=ep + path, data=body, headers=h)
    SigV4Auth(Credentials(ak, sk, token), "s3", "us-east-1").add_auth(req)
    return requests.request(method, ep + path, headers=dict(req.headers), data=body, timeout=60)


def mc(*args, ok_rc=0, timeout=120):
    """run the mc binary; returns (rc, combined output)"""
    p = subprocess.run([MC, "--no-color", "--disable-pager", *args], capture_output=True, text=True, timeout=timeout)
    return p.returncode, (p.stdout + p.stderr).strip()


def mc_alias(name, ep=None, ak=None, sk=None):
    return mc("alias", "set", name, ep or EP, ak or AK, sk or SK)


def wait_for(fn, timeout=120, every=2):
    """poll fn() until it returns a truthy value; returns that value or None"""
    end = time.time() + timeout
    while time.time() < end:
        try:
            v = fn()
            if v:
                return v
        except Exception:  # noqa: BLE001
            pass
        time.sleep(every)
    return None


def sha(b):
    return hashlib.sha256(b).hexdigest()
