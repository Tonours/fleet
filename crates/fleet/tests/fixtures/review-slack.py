#!/usr/bin/env python3
"""Local Slack stand-in for outgoing reviews. No network or real users."""
import json
import sys
import time
from pathlib import Path
from urllib.parse import parse_qsl

root = Path(sys.argv[0]).parent
values = {}
for line in sys.stdin:
    key, value = line.strip().split(" = ", 1)
    if key != "header":
        values[key] = json.loads(value)
method = values["url"].split("/")[-1]
payload = values["data-binary"]
read = method in ("users.info", "conversations.info", "conversations.history","conversations.replies")
params = dict(parse_qsl(payload)) if read else json.loads(payload)
assert sys.argv[sys.argv.index("--max-time") + 1] == ("15" if method == "chat.postMessage" else "8")
with (root / "slack-calls").open("a") as out:
    print(method, file=out)
mode = (root / "mode").read_text() if (root / "mode").exists() else ""

def reply(**fields):
    print(json.dumps({"ok": True, **fields}))
    print("200 0", end="")
    sys.exit(0)

def barrier():
    (root / "waiting").touch()
    for _ in range(500):
        if (root / "continue").exists():
            return
        time.sleep(0.01)
    raise RuntimeError("barrier expired")

if method == "auth.test":
    reply(team_id="T1" if mode != "move" else "T2", team="Local", user_id="UBOT", bot_id="BAPP")
if method == "users.info":
    assert params["user"] == "ULEA"
    reply(user=dict(id="ULEA", real_name="Léo" if mode == "rename" else "Léa",
                    team_id="T2" if mode == "team" else "T1", is_bot=mode == "bot",
                    is_stranger=mode == "stranger", is_app_user=mode == "app", deleted=mode == "deleted"))
if method == "conversations.info":
    if mode == "hold-route":
        barrier()
    if params["channel"] == "DTEST":
        reply(channel=dict(id="DTEST", user="UOTHER" if mode == "other-dm" else "ULEA", is_im=True))
    assert params["channel"] == "CTEST"
    reply(channel=dict(id="CTEST", name="livraison", is_member=True, is_private=True,
                       is_channel=True, is_archived=False, is_shared=mode=="shared"))
if method == "conversations.open":
    assert params == {"users":"ULEA", "return_im":True}
    if mode == "hold-open":
        barrier()
    reply(channel=dict(id="DTEST", is_im=True, user="UOTHER" if mode=="wrong" else "ULEA"))
if method == "chat.postMessage":
    assert not any(params[k] for k in ("link_names", "unfurl_links", "unfurl_media", "mrkdwn"))
    dest = params["channel"]
    with (root / "posts").open("a") as out:
        print(json.dumps(params), file=out)
    if mode in ("invalid_auth", "missing_scope", "restricted_action", "access_denied",
                "request_timeout", "ratelimited", "internal_error", "fatal_error"):
        reply(ok=False, error=mode)
    if mode == "refused":
        reply(ok=False, error="not_in_channel")
    if mode == "malformed":
        reply(ok=False)
    if mode == "hold-post":
        barrier()
    if mode == "lost":
        sys.exit(1)
    reply(ts="123.000456", channel=dest)
if method == "conversations.replies":
    post = json.loads((root / "posts").read_text().splitlines()[-1])
    assert params["channel"] == post["channel"] and params["ts"] == post["thread_ts"]
    reply(messages=[] if mode=="absent" else [dict(post,bot_id="BAPP",user="UBOT",ts="123.000457")])
if method == "conversations.history":
    assert params["include_all_metadata"] == "true"
    assert "oldest" in params and "latest" in params
    post = json.loads((root / "posts").read_text().splitlines()[-1])
    assert params["channel"] == post["channel"]
    if mode == "absent" or (mode=="exact" and params["oldest"]!="123.000456"):
        reply(messages=[])
    if mode == "marker":
        post["metadata"]["event_payload"]["request"] = "unrelated"
    reply(has_more=mode=="exact", messages=[dict(post, bot_id="BAPP" if mode!="other" else "BOTHER", user="UBOT", ts="123.000456")])
raise RuntimeError(method)
