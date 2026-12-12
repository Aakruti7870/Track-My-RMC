"""Operator-run durable outbound queue for normalized pilot events. No device control."""
import argparse
import json
import os
import pathlib
import sqlite3
import ssl
import sys
import urllib.error
import urllib.parse
import urllib.request
import uuid


class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def connection(path):
    # Operator must use a private directory; refuse symlinks and shared files.
    path = pathlib.Path(path).expanduser()
    if path.parent.is_symlink() or path.is_symlink() or not path.parent.is_dir():
        raise ValueError("Queue requires an existing private directory")
    if os.name == "posix" and path.parent.stat().st_mode & 0o077:
        raise ValueError("Queue directory permissions must be 0700")
    fd = os.open(path, os.O_CREAT | os.O_WRONLY | getattr(os, "O_NOFOLLOW", 0), 0o600)
    os.close(fd)
    if os.name == "posix" and path.stat().st_mode & 0o077:
        raise ValueError("Queue file permissions must be 0600")
    db = sqlite3.connect(path, timeout=10)
    db.execute("CREATE TABLE IF NOT EXISTS pending (event_id TEXT PRIMARY KEY, body TEXT NOT NULL)")
    db.execute("CREATE TABLE IF NOT EXISTS delivered (event_id TEXT PRIMARY KEY, body TEXT NOT NULL)")
    db.commit()
    return db


def enqueue(db, body):
    event = json.loads(body)
    key = str(uuid.UUID(event["event_id"]))
    if not isinstance(event, dict) or set(event) != {"event_id", "observed_at", "payload"}:
        raise ValueError("Invalid event envelope")
    canonical = json.dumps(event, sort_keys=True, separators=(",", ":"), allow_nan=False)
    if len(canonical.encode()) > 16 * 1024:
        raise ValueError("Event exceeds 16 KiB")
    with db:
        existing = db.execute(
            "SELECT body FROM pending WHERE event_id=? UNION ALL SELECT body FROM delivered WHERE event_id=?",
            (key, key),
        ).fetchone()
        if existing:
            if existing[0] != canonical:
                raise ValueError("Event identity already used")
            return False
        db.execute("INSERT INTO pending VALUES (?,?)", (key, canonical))
    return True


def endpoint(base, device):
    url = urllib.parse.urlsplit(base)
    if (url.scheme != "https" or not url.hostname or url.username or url.password
            or url.path not in ("", "/") or url.query or url.fragment):
        raise ValueError("Expected an approved HTTPS API origin")
    return base.rstrip("/") + "/api/integrations/v1/devices/" + str(uuid.UUID(device)) + "/events"


def flush(db, base, device, credential):
    if len(credential) != 64 or any(c not in "0123456789abcdef" for c in credential):
        raise ValueError("Invalid device credential")
    url = endpoint(base, device)
    # Ignore environment proxies; never redirect a credential to another origin.
    client = urllib.request.build_opener(
        urllib.request.ProxyHandler({}), NoRedirect(),
        urllib.request.HTTPSHandler(context=ssl.create_default_context()),
    )
    rows = db.execute("SELECT event_id,body FROM pending ORDER BY rowid LIMIT 50").fetchall()
    sent = 0
    for key, body in rows:
        req = urllib.request.Request(url, data=body.encode(), method="POST",
            headers={"Content-Type": "application/json", "Authorization": "Bearer " + credential})
        try:
            with client.open(req, timeout=15) as response:
                result = json.loads(response.read(4096))
                if response.status != 200 or result.get("accepted") is not True:
                    raise ValueError("Unexpected gateway acknowledgement")
        except (urllib.error.URLError, TimeoutError, ValueError, OSError):
            # Leave the event queued. Do not print response bodies, URLs or credentials.
            print("Delivery stopped; pending events retained for operator review.", file=sys.stderr)
            break
        with db:
            db.execute("INSERT OR IGNORE INTO delivered VALUES (?,?)", (key, body))
            db.execute("DELETE FROM pending WHERE event_id=?", (key,))
        sent += 1
    return sent


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--queue", required=True)
    sub = parser.add_subparsers(dest="command", required=True)
    add = sub.add_parser("enqueue")
    add.add_argument("event_file")
    send = sub.add_parser("flush")
    send.add_argument("--origin", required=True)
    send.add_argument("--device", required=True)
    args = parser.parse_args()
    db = connection(args.queue)
    try:
        if args.command == "enqueue":
            with open(args.event_file, "rb") as stream:
                body = stream.read(16385)
            if len(body) > 16384:
                raise ValueError("Event too large")
            print("Queued" if enqueue(db, body) else "Already recorded")
        else:
            credential = os.environ.get("INDUSTRIAL_DEVICE_CREDENTIAL", "")
            print("Acknowledged events:", flush(db, args.origin, args.device, credential))
    finally:
        db.close()


if __name__ == "__main__":
    try:
        main()
    except (ValueError, OSError, sqlite3.Error, KeyError, TypeError):
        print("Queue operation failed; inspect local configuration and event format.", file=sys.stderr)
        sys.exit(1)
