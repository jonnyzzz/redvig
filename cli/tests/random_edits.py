#!/usr/bin/env python3
"""Random edits of a small repository: after each, the answers with the change journal of macOS must be those of a full
comparison with the disk. Files with a second name (hard links) are among them. Run by hand, on macOS:

    random_edits.py REDVIG [SEED] [SECONDS]

It prints each difference with the last edits, and ends with exit code 1 when there was one.
"""
import os, random, shutil, subprocess, sys, tempfile, time

REDVIG = os.path.abspath(sys.argv[1])
SEED = int(sys.argv[2]) if len(sys.argv) > 2 else random.randrange(10**6)
SECONDS = int(sys.argv[3]) if len(sys.argv) > 3 else 40
QUERIES = (["rg", "-n", "--sort", "path", "."], ["rg", "--files", "--sort", "path"], ["refs", "shared_name"], ["find", "."])

random.seed(SEED)
base = os.path.realpath(tempfile.mkdtemp(prefix="redvig-edits-"))
repo, outside = base + "/repo", base + "/outside"
number = 0


def text():
    global number
    number += 1
    return f"int f{number}(void) {{ return shared_name({number}); }}\n" * random.randint(1, 4)


def write(path):
    with open(path, "w") as f:
        f.write(text())


def walk():
    return [(at, dirs, files) for at, dirs, files in os.walk(repo) if "/.git" not in at]


def a_file():
    return random.choice([os.path.join(at, f) for at, _, files in walk() for f in files])


def a_dir(root=True):
    dirs = [os.path.join(at, d) for at, dirs, _ in walk() for d in dirs if d != ".git"]
    return random.choice(dirs + [repo] * root)


def new_file():
    write(f"{a_dir()}/n{number}.c")


def replace():
    write(outside)
    os.rename(outside, a_file())


def second_name():
    """Another name outside of the repository, a change through it, and often no such name any more."""
    os.link(a_file(), outside)
    write(outside)
    if random.random() < 0.7:
        os.unlink(outside)


def same_size_and_time():
    path = a_file()
    before = os.stat(path)
    with open(path) as f:
        old = f.read()
    with open(path, "w") as f:
        f.write(old.swapcase())
    os.utime(path, ns=(before.st_atime_ns, before.st_mtime_ns))


def move_dir():
    os.rename(a_dir(False), f"{a_dir()}/m{number}-{random.randrange(10**6)}")


def ignore():
    with open(a_dir() + "/.gitignore", "w") as f:
        f.write(random.choice(["f1*.c\n", "d3/\n", "*.h\n", ""]))


EDITS = [new_file, lambda: write(a_file()), lambda: os.unlink(a_file()), lambda: os.unlink(a_file()), replace, second_name,
         second_name, same_size_and_time, move_dir, ignore, lambda: shutil.rmtree(a_dir(False))]
NAMES = "new write delete delete replace second-name second-name same-size-and-time move-dir ignore delete-dir".split()


def ask(home, journal, query):
    env = {**os.environ, "HOME": f"{base}/{home}", "REDVIG_JOURNAL": journal, "REDVIG_ANALYTICS": "0", "REDVIG_NO_UPDATE": "1"}
    return subprocess.run([REDVIG, *query], cwd=repo, env=env, capture_output=True).stdout


def main():
    for home in "ab":
        os.makedirs(f"{base}/{home}/.redvig")
    subprocess.run(["git", "init", "-q", repo], check=True)
    edits, compared, bad = [], 0, 0
    end = time.time() + SECONDS
    while time.time() < end:
        while sum(len(files) for _, _, files in walk()) < 60:
            path = os.path.join(repo, *(f"d{random.randrange(5)}" for _ in range(random.randrange(4))))
            os.makedirs(path, exist_ok=True)
            write(f"{path}/f{number}.c")
        for _ in range(random.choice([1, 1, 1, 2, 5])):
            i = random.randrange(len(EDITS))
            try:
                EDITS[i]()
                edits.append(NAMES[i])
            except (OSError, IndexError):  # such as a directory that would move into itself
                pass
            if os.path.exists(outside) and random.random() < 0.5:
                os.unlink(outside)
        for query in QUERIES:
            journal, full = ask("a", "always", query), ask("b", "0", query)
            compared += 1
            if journal != full:
                bad += 1
                a, b = set(journal.splitlines()), set(full.splitlines())
                print(f"{query} after {edits[-6:]}\n  only with the journal: {sorted(a - b)[:3]}\n  only without: {sorted(b - a)[:3]}")
    print(f"seed {SEED}: {compared} answers compared, {bad} different")
    return bad > 0


try:
    sys.exit(main())
finally:
    shutil.rmtree(base)
