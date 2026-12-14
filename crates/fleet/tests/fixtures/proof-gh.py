#!/usr/bin/env python3
"""Offline Git data and PR fixture. Every file lives in this test's tempdir."""
import base64
import hashlib
import json
import sys
from pathlib import Path

root = Path(__file__).parent
repo = "Acme/App"
pull = json.loads((root / "pull").read_text())
call, path = sys.argv[1:3]
body = json.load(sys.stdin) if "--input" in sys.argv else {}
with (root / "calls").open("a") as calls:
    print(*sys.argv[1:3], file=calls)

def send(data):
    print(json.dumps(data, ensure_ascii=False))
    sys.exit(0)

if call == "pr":
    if path == "view" and (root / "follow").exists():
        send(pull)
    send([pull] if pull["headRefName"] in sys.argv else [])
assert call == "api"
if path == "graphql":
    if (root/"large").exists() and "query Personal(" in body["query"]:
        size = 60000
        if "--jq" in sys.argv and "[:751]" in sys.argv[sys.argv.index("--jq")+1]:
            size = 751
        assert "originalLine" in body["query"]
        def comments(count, flag):
            return {"nodes": [{"body": "😀" * size} for _ in range(count)], "pageInfo": {flag: False}}
        pull["reviewThreads"] = {
            "nodes": [{"path": "app.rs", "line": None, "originalLine": 42, "isOutdated": True,
                       "comments": comments(5, "hasNextPage")} for _ in range(20)],
            "pageInfo": {"hasNextPage": False},
        }
        pull["comments"] = comments(20, "hasPreviousPage")
    if (root/"barrier1").exists():
        (root/"barrier1").rename(root/"barrier2")
    elif (root/"barrier2").exists():
        (root/"barrier2").rename(root/"readwait")
        import time
        for i in range(800):
            if (root/"release").exists(): break
            time.sleep(.01)
        assert (root/"release").exists()
    assert body["variables"] == {"owner": "acme", "name": "app", "number": 7}
    if (root / "offline").exists():
        sys.exit(1)
    send({"data": {"viewer": {"login": "other" if (root / "viewer").exists() else "owner"}, "repository": {
        "id": "repo-1", "visibility": "PUBLIC" if (root / "visibility").exists() else "PRIVATE", "nameWithOwner": repo, "pullRequest": pull}}})
assert path.startswith("repos/acme/app/")
path = path[len("repos/acme/app/"):]
if path in ("issues/7/comments","pulls/7/comments/3100000000/replies"):
    assert sys.argv[4] == "POST"
    author = {"login":"owner","__typename":"User"}
    with (root / "responses").open("a") as out:
        print(json.dumps(body),file=out)
    notes = pull["comments"]["nodes"]
    note = dict(id="Reply" + str(len(notes)), author=author, body=body["body"])
    notes.append(note)
    (root / "pull").write_text(json.dumps(pull))
    if (root / "loseReply").exists():
        sys.exit(1)
    send(dict(user=author,node_id=note["id"],body=note["body"]))
if path == "pulls/7/files?per_page=20&page=1":
    assert sys.argv[4] == "GET"
    if (root / "push").exists():
        pull["headRefOid"] = "e" * 40
        (root / "pull").write_text(json.dumps(pull))
    if (root/"large").exists() and "--jq" not in sys.argv:
        send([dict(filename="menu.tsx", status="modified", patch="é"*250000)])
    send([dict(filename="menu.tsx", status="modified", patch="é" * 4001),
          dict(filename="icon.png", status="added")])
if path == "pulls/7":
    assert sys.argv[4] == "PATCH"
    if (root / "reject").exists():
        sys.exit(1)
    pull["body"] = body["body"]
    (root / "pull").write_text(json.dumps(pull))
    if (root / "lose").exists():
        (root / "offline").touch()
        sys.exit(1)
    send(pull)
if path in ("git/blobs", "git/trees", "git/commits"):
    if (root / "interrupt").exists():
        sys.exit(1)
    data = json.dumps(body)
    sha = hashlib.sha1(data.encode()).hexdigest()
    (root / sha).write_text(data)
    send({"sha": sha})
if path.startswith("git/matching-refs/"):
    name = "refs/" + path[len("git/matching-refs/"):]
    send([{"ref": name}] if (root / name).exists() else [])
if path == "git/refs":
    ref = root / body["ref"]
    ref.parent.mkdir(parents=True, exist_ok=True)
    with ref.open("x") as f:
        f.write(body["sha"])
    if (root / "lose").exists():
        (root / "offline").touch()
        sys.exit(1)
    send(body)
if path.startswith("git/ref/"):
    if (root / "offline").exists():
        sys.exit(1)
    name = "refs/" + path[len("git/ref/"):]
    send({"ref": name, "object": {"sha": (root / name).read_text()}})
if path.startswith("contents/"):
    name, commit = path[len("contents/"):].split("?ref=")
    tree = json.loads((root / commit).read_text())["tree"]
    entries = json.loads((root / tree).read_text())["tree"]
    blob = next(e["sha"] for e in entries if e["path"] == name)
    value = json.loads((root / blob).read_text())["content"]
    if (root / "corrupt").exists():
        value = "YQ=="
    send({"type": "file", "encoding": "base64",
          "content": base64.encodebytes(base64.b64decode(value)).decode()})
raise ValueError(path)
