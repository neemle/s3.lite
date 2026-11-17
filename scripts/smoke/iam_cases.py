"""Identity and access REST smoke (`/api/v1`, signed with the root credentials, plain JSON bodies): users, groups, policies and their
mappings, service accounts, access keys, the account, IAM export and import, and the identity provider calls on a server without
LDAP or OpenID. Env: EP, AK, SK."""
import hashlib, json, os
import requests
from botocore.auth import SigV4Auth
from botocore.awsrequest import AWSRequest
from botocore.credentials import Credentials

EP, AK, SK = os.environ["EP"], os.environ["AK"], os.environ["SK"]
P = F = 0
POLICY = {"Version": "2012-10-17", "Statement": [{"Effect": "Allow", "Action": ["s3:GetObject"], "Resource": ["arn:aws:s3:::smoke-iam/*"]}]}


def res(name, cond, why=""):
    global P, F
    if cond:
        P += 1
        print("PASS", name, flush=True)
    else:
        F += 1
        print("FAIL", name, "::", str(why)[:300].replace("\n", " "), flush=True)


def call(method, path, body=b"", creds=(AK, SK)):
    if not isinstance(body, bytes):
        body = json.dumps(body).encode()
    req = AWSRequest(method=method, url=EP + "/api/v1" + path, data=body, headers={"x-amz-content-sha256": hashlib.sha256(body).hexdigest()})
    SigV4Auth(Credentials(*creds), "s3", "us-east-1").add_auth(req)
    return requests.request(method, req.url, headers=dict(req.headers), data=body, timeout=60)


def js(r):
    try:
        return r.json()
    except ValueError:
        return None


def is_error(r, status):
    j = js(r)
    return r.status_code == status and isinstance(j, dict) and isinstance(j.get("error"), str)


def users():
    r = call("PUT", "/users/smoke-alice", {"secretKey": "smokealice-secret", "status": "enabled"})
    res("users/add", r.status_code == 200, (r.status_code, r.text))
    r = call("GET", "/users")
    res("users/list", r.status_code == 200 and "smoke-alice" in (js(r) or {}), (r.status_code, r.text))
    r = call("GET", "/users/smoke-alice")
    res("users/get", r.status_code == 200 and (js(r) or {}).get("status") == "enabled", (r.status_code, r.text))
    r = call("PUT", "/users/smoke-alice/status?status=disabled")
    res("users/disable", r.status_code == 200, (r.status_code, r.text))
    res("users/disabled", (js(call("GET", "/users/smoke-alice")) or {}).get("status") == "disabled")
    res("users/get-missing", is_error(call("GET", "/users/smoke-nobody"), 404), call("GET", "/users/smoke-nobody").text)
    res("users/add-bad-body", is_error(call("PUT", "/users/smoke-bob", b"not json"), 400))


def policies():
    res("users/enable", call("PUT", "/users/smoke-alice/status?status=enabled").status_code == 200)
    r = call("PUT", "/policies/smoke-read", POLICY)
    res("policies/add", r.status_code == 200, (r.status_code, r.text))
    r = call("GET", "/policies")
    res("policies/list", r.status_code == 200 and "smoke-read" in (js(r) or {}), (r.status_code, r.text))
    r = call("GET", "/policies/smoke-read")
    res("policies/get", r.status_code == 200 and (js(r) or {}).get("Version") == "2012-10-17", (r.status_code, r.text))
    r = call("POST", "/policy-mappings/attach", {"policies": ["smoke-read"], "user": "smoke-alice"})
    res("policy-mappings/attach", r.status_code == 200 and (js(r) or {}).get("policiesAttached") == ["smoke-read"], (r.status_code, r.text))
    r = call("GET", "/policy-mappings?user=smoke-alice")
    res("policy-mappings/list", r.status_code == 200 and isinstance(js(r), dict), (r.status_code, r.text))
    r = call("POST", "/policy-mappings/detach", {"policies": ["smoke-read"], "user": "smoke-alice"})
    res("policy-mappings/detach", r.status_code == 200 and (js(r) or {}).get("policiesDetached") == ["smoke-read"], (r.status_code, r.text))
    r = call("PUT", "/policy-mappings?policyName=smoke-read&userOrGroup=smoke-alice&isGroup=false")
    res("policy-mappings/set", r.status_code == 200, (r.status_code, r.text))
    res("policy-mappings/bad-operation", is_error(call("POST", "/policy-mappings/bogus", {"policies": ["smoke-read"], "user": "smoke-alice"}), 400))
    res("policies/get-missing", is_error(call("GET", "/policies/smoke-none"), 404))


def groups():
    r = call("PUT", "/groups/smoke-g1/members", {"members": ["smoke-alice"], "isRemove": False})
    res("groups/add-members", r.status_code == 200, (r.status_code, r.text))
    r = call("GET", "/groups")
    res("groups/list", r.status_code == 200 and "smoke-g1" in (js(r) or []), (r.status_code, r.text))
    r = call("GET", "/groups/smoke-g1")
    res("groups/get", r.status_code == 200 and (js(r) or {}).get("members") == ["smoke-alice"], (r.status_code, r.text))
    r = call("PUT", "/groups/smoke-g1/status?status=disabled")
    res("groups/disable", r.status_code == 200, (r.status_code, r.text))
    r = call("PUT", "/groups/smoke-g1/members", {"members": ["smoke-alice"], "isRemove": True})
    res("groups/remove-members", r.status_code == 200, (r.status_code, r.text))


def service_accounts():
    r = call("PUT", "/service-accounts", {"targetUser": "smoke-alice", "accessKey": "smokesvckey1", "secretKey": "smokesvc-secret1", "name": "smoke"})
    creds = (js(r) or {}).get("credentials", {})
    res("service-accounts/add", r.status_code == 200 and creds.get("accessKey") == "smokesvckey1", (r.status_code, r.text))
    r = call("GET", "/service-accounts?user=smoke-alice")
    res("service-accounts/list", r.status_code == 200 and "smokesvckey1" in r.text, (r.status_code, r.text))
    r = call("GET", "/service-accounts/smokesvckey1")
    res("service-accounts/get", r.status_code == 200 and (js(r) or {}).get("parentUser") == "smoke-alice", (r.status_code, r.text))
    r = call("POST", "/service-accounts/smokesvckey1", {"newName": "smoke2"})
    res("service-accounts/update", r.status_code == 200, (r.status_code, r.text))
    r = call("GET", "/access-keys?listType=svcacc-only&users=smoke-alice")
    res("access-keys/list", r.status_code == 200 and "smokesvckey1" in r.text, (r.status_code, r.text))
    r = call("GET", "/access-keys/smokesvckey1")
    res("access-keys/get", r.status_code == 200 and (js(r) or {}).get("AccessKey") == "smokesvckey1", (r.status_code, r.text))
    res("access-keys/list-bad-type", is_error(call("GET", "/access-keys?listType=bogus"), 400))
    r = call("GET", "/temporary-accounts/smokesvckey1")
    res("temporary-accounts/not-sts", r.status_code >= 400 and is_error(r, r.status_code), (r.status_code, r.text))
    r = call("GET", "/account", creds=("smokesvckey1", "smokesvc-secret1"))
    res("account/service-account", r.status_code == 200 and (js(r) or {}).get("AccountName") == "smoke-alice", (r.status_code, r.text))
    r = call("DELETE", "/service-accounts/smokesvckey1")
    res("service-accounts/delete", r.status_code == 200, (r.status_code, r.text))
    res("service-accounts/deleted", is_error(call("GET", "/service-accounts/smokesvckey1"), 404), call("GET", "/service-accounts/smokesvckey1").text)


def export_import():
    r = call("GET", "/iam/export")
    res("iam/export", r.status_code == 200 and r.content[:2] == b"PK", (r.status_code, r.content[:20]))
    r2 = call("PUT", "/iam/import", r.content)
    j = js(r2) or {}
    res("iam/import", r2.status_code == 200 and "smoke-alice" in json.dumps(j), (r2.status_code, r2.text))
    res("iam/import-bad-zip", is_error(call("PUT", "/iam/import", b"not a zip"), 400))


def providers():
    r = call("GET", "/account")
    res("account/root", r.status_code == 200 and (js(r) or {}).get("AccountName") == AK, (r.status_code, r.text))
    res("identity-providers/bad-type", is_error(call("GET", "/identity-providers/saml"), 400))
    r = call("GET", "/identity-providers/openid")
    res("identity-providers/list", r.status_code == 200 and isinstance(js(r), list), (r.status_code, r.text))
    r = call("GET", "/identity-providers/ldap/_")
    res("identity-providers/get", r.status_code in (200, 404) and js(r) is not None, (r.status_code, r.text))
    res("identity-providers/update-missing", is_error(call("POST", "/identity-providers/openid/smoke-dex", b"client_id=x"), 400))
    r = call("PUT", "/ldap/service-accounts", {"targetUser": "alice"})
    res("ldap/not-enabled", r.status_code in (400, 501) and is_error(r, r.status_code), (r.status_code, r.text))
    r = call("GET", "/openid/access-keys?listType=all")
    res("openid/access-keys", js(r) is not None and r.status_code != 404 and r.status_code != 405, (r.status_code, r.text))
    r = call("GET", "/ldap/policy-mappings")
    res("ldap/policy-mappings", js(r) is not None and r.status_code != 404 and r.status_code != 405, (r.status_code, r.text))
    r = call("GET", "/ldap/access-keys?userDN=smoke-nobody")
    res("ldap/access-keys", js(r) is not None and r.status_code != 404 and r.status_code != 405, (r.status_code, r.text))


def cleanup():
    res("users/delete", call("DELETE", "/users/smoke-alice").status_code == 200)
    res("policies/delete", call("DELETE", "/policies/smoke-read").status_code == 200)
    res("users/deleted", is_error(call("GET", "/users/smoke-alice"), 404))
    res("users/no-auth", requests.get(EP + "/api/v1/users", timeout=30).status_code in (401, 403))


for part in (users, policies, groups, service_accounts, export_import, providers, cleanup):
    try:
        part()
    except Exception as e:  # a crash is a failure of the part, the others still run
        res(part.__name__ + "/crash", False, repr(e))
print("SUMMARY pass=%d fail=%d" % (P, F))
