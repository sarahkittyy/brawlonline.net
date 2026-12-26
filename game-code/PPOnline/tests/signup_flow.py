"""End-to-end account lifecycle against the temporary local accounts server only."""
import json
import re
import secrets
import urllib.error
import urllib.request

def request(path,body=None,token=None,expect=200):
    headers={"Content-Type":"application/json"}
    if token:
        headers["Authorization"]="Bearer "+token
    req=urllib.request.Request("http://127.0.0.1:18184/v1/"+path,
        data=json.dumps(body).encode() if body is not None else None, headers=headers)
    try:
        with urllib.request.urlopen(req,timeout=15) as res:
            status=res.status
            data=res.read()
    except urllib.error.HTTPError as e:
        status=e.code
        data=e.read()
    if status!=expect:
        raise AssertionError(f"{path} returned {status}, expected {expect}")
    return json.loads(data) if data else {}

def register(mail,name,prefix):
    offset=mail.stat().st_size if mail.exists() else 0
    auth={"email":"cardtest-"+secrets.token_hex(5)+"@example.com",
          "password":secrets.token_urlsafe(18)+"7aA!"}
    session=request("auth/signup",dict(auth,displayName=name),expect=201)
    token=session["sessionToken"]
    request("me/netplay",{"codeStart":"CARD"},token,403)
    contents=mail.read_bytes()[offset:].decode("utf8")
    result=re.search(r"verify-email[^ \n<>]*?token=([a-zA-Z0-9_-]+)",contents)
    if not result:
        raise AssertionError("No verification link in isolated file mailer")
    proof={"token":result[1]}
    assert request("auth/verify-email",proof)["verified"]
    request("auth/verify-email",proof,expect=400)
    record=request("me/netplay",{"codeStart":prefix},token)
    assert record["connectCode"].startswith(prefix+"#")
    return auth,token

def test_signup(mail):
    auth,token=register(mail,"CardTest","CARD")
    request("auth/login",dict(auth,password=secrets.token_hex(20)),expect=401)
    other=request("auth/login",auth)["sessionToken"]
    assert token!=other
    mine=request("me/user-json",token=token)
    assert mine["playKey"] and mine==request("me/user-json",token=other)
    assert request("me/matches",token=token)==request("me/matches",token=other)
    request("auth/logout",{},other,204)
    request("me",token=other,expect=401)
    assert mine==request("me/user-json",token=token)
    print("PASS signup, email gating, single-use verification, connect code, login, separate logout and history")
