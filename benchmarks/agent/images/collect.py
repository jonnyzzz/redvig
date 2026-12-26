"""Runs inside of the container after a run: the transcript of all sessions, and what changed in the repository."""
import glob
import json
import sqlite3
import subprocess

with open("/out/transcript.jsonl", "w") as out:
    for name in glob.glob("/root/.local/share/kilo/*.db"):
        db = sqlite3.connect(name)
        sessions = {i: (p, t) for i, p, t in db.execute("select id, parent_id, title from session")}
        messages = {i: json.loads(d) for i, d in db.execute("select id, data from message")}
        rows = db.execute("select session_id, message_id, time_created, data from part order by time_created, id")
        for session, message, time, data in rows:
            parent, title = sessions.get(session, (None, None))
            out.write(json.dumps({"session": session, "parent": parent, "title": title, "time": time,
                                  "role": messages.get(message, {}).get("role"), "part": json.loads(data)}) + "\n")
subprocess.run(["git", "add", "-A", "-N", "."], check=True)
with open("/out/patch", "wb") as out:
    subprocess.run(["git", "diff", "--binary", "HEAD"], stdout=out, check=True)
