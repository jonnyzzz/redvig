"""Subtypes of TYPE, direct or not, from the lines of Types.java and Kotlin.kt on the standard input.

Types are compared by their simple names. A name that several types have is printed, to be reviewed by hand; a
subtype named Factory leads no further. Usage: subtypes.py TYPE
"""
import collections
import sys

found, names = {}, {sys.argv[1]}
rows = [line.rstrip("\n").split("\t") for line in sys.stdin]
count = collections.Counter(r[1] for r in rows)
while True:
    new = [r for r in rows if r[2] != "ANONYMOUS" and names & set(r[3].split(",")) and (r[0], r[1]) not in found]
    if not new:
        break
    for r in new:
        found[r[0], r[1]] = r
        if r[1] != "Factory":
            names.add(r[1])
for (path, name), r in sorted(found.items()):
    print(f"{path}\t{name}\t{r[2]}\t{r[3]}")
    if count[name] > 1:
        print("several are named", name, count[name], file=sys.stderr)
