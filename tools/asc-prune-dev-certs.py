#!/usr/bin/env python3
"""Revoke Apple Development certificates left by earlier CI runs.

Each CI build signs on a fresh Mac, so Xcode creates a new development certificate
every run until the account hits Apple's limit and signing fails. Distribution
certificates are never touched.
Env: ASC_KEY_ID, ASC_ISSUER_ID, ASC_KEY_PATH.
"""
import json, os, time, urllib.request
import jwt  # PyJWT


def token():
    key = open(os.environ["ASC_KEY_PATH"]).read()
    now = int(time.time())
    return jwt.encode(
        {"iss": os.environ["ASC_ISSUER_ID"], "iat": now, "exp": now + 600, "aud": "appstoreconnect-v1"},
        key, algorithm="ES256", headers={"kid": os.environ["ASC_KEY_ID"]},
    )


def call(method, url, tok):
    req = urllib.request.Request(url, method=method, headers={"Authorization": f"Bearer {tok}"})
    with urllib.request.urlopen(req) as r:
        body = r.read()
        return json.loads(body) if body else None


tok = token()
url = "https://api.appstoreconnect.apple.com/v1/certificates?limit=200&filter[certificateType]=DEVELOPMENT,IOS_DEVELOPMENT"
certs = call("GET", url, tok)["data"]
n = 0
for c in certs:
    try:
        call("DELETE", f"https://api.appstoreconnect.apple.com/v1/certificates/{c['id']}", tok)
        n += 1
    except Exception as e:
        print(f"could not revoke {c['id']}: {e}")
print(f"revoked {n} of {len(certs)} development certificates")
