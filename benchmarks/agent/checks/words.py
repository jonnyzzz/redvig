"""Checks a rename of a whole word in all files: words.py OLD NEW, in the changed working tree.

Every file that has OLD in the commit must have NEW in its place, and nothing else may differ, apart from white
space. Prints one JSON line: missed is the number of places that still have the old name or are gone, extra the
number of files with any other change.
"""
import json
import re
import subprocess
import sys

old, new = sys.argv[1].encode(), sys.argv[2].encode()
word = re.compile(rb"(?<![A-Za-z0-9_])" + re.escape(old) + rb"(?![A-Za-z0-9_])")
new_word = re.compile(rb"(?<![A-Za-z0-9_])" + re.escape(new) + rb"(?![A-Za-z0-9_])")


def git(*args):
    return subprocess.run(["git", *args], capture_output=True).stdout


def bare(text):
    return re.sub(rb"\s+", b"", text)


have = git("grep", "-lw", "--no-color", "-z", old.decode(), "HEAD").split(b"\0")[:-1]
have = {name.split(b":", 1)[1].decode() for name in have}
changed = set(git("diff", "--name-only", "-z", "HEAD").decode().split("\0")[:-1])
missed, extra, detail = 0, 0, []
for name in sorted(have | changed):
    before = git("show", "HEAD:" + name)
    try:
        now = open(name, "rb").read()
    except OSError:
        now = b""
    expected = word.sub(new, before)
    left = max(0, len(word.findall(before)) - (len(new_word.findall(now)) - len(new_word.findall(before))))
    missed += left
    if left:
        detail.append(f"missed {left} in {name}")
    if bare(word.sub(new, now)) != bare(expected):
        extra += 1
        detail.append("another change in " + name)
print(json.dumps({"missed": missed, "extra": extra, "detail": detail}))
