#!/usr/bin/env python3
"""quik and fastrs are gone, and an install that had them ends up on Clovi.

The checks run copies of the real scripts in a scratch checkout, with a cargo that only
writes the program it was asked for. The Windows files are only read here.

    python3 tests/test_moved.py
"""
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
FAILS = []


def check(name, cond, detail=""):
    print(("ok   " if cond else "FAIL ") + name + (f"  -> {detail}" if not cond and detail else ""))
    if not cond: FAILS.append(name)


def writes(path, text):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text)
    path.chmod(path.stat().st_mode | stat.S_IXUSR)


if os.name != "nt":
    base = Path(tempfile.mkdtemp(prefix="cuacode-moved-"))
    try:
        for name in ("run.sh", "build.sh"): shutil.copy2(ROOT / name, base / name)
        for crate in ("", "clovi", "app", "term"):
            (base / "rust" / crate / "src").mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / "rust" / crate / "Cargo.toml", base / "rust" / crate / "Cargo.toml")
        (base / "requirements.txt").write_text("")
        writes(base / "bin/.deps-ok", "")
        writes(base / "native/mac/build.sh", "#!/bin/sh\n")
        # Every crate has one program, so its manifest says what to write.
        writes(base / "fake/cargo", """#!/bin/sh
name=$(awk '/^\\[\\[bin\\]\\]/{f=1;next} f && /^name/{gsub(/"/,"",$3);print $3;exit}' Cargo.toml)
mkdir -p "$CARGO_TARGET_DIR/release"
printf '#!/bin/sh\\necho "%s moved=$CUACODE_MOVED_FROM args=$*"\\n' "$name" > "$CARGO_TARGET_DIR/release/$name"
chmod +x "$CARGO_TARGET_DIR/release/$name"
""")
        release = base / "rust/target/release"
        env = {k: v for k, v in os.environ.items() if not k.startswith("CUACODE_")}
        env.update(PATH=f"{base / 'fake'}{os.pathsep}{env['PATH']}", CUACODE_HOME=str(base / "home"))
        run = lambda *a: subprocess.run([str(base / a[0]), *a[1:]], cwd=base, env=env, capture_output=True, text=True, timeout=30)

        # A `git pull` and nothing else: what the old screens left behind is still there.
        for old in ("quik", "fastrs"): writes(release / old, "#!/bin/sh\necho old\n")
        for old in ("quik", "fastrs"):
            got = run("run.sh", old, "--resume", "abc")
            check(f"{old} starts Clovi, with the same arguments", got.stdout.strip() == f"clovi moved={old} args=--resume abc", (got.stdout, got.stderr))
        check("Clovi itself was not moved", run("run.sh").stdout.strip() == "clovi moved= args=")
        said = run("run.sh", "--list").stdout
        check("the old names are not offered", "clovi" in said and "quik" not in said and "fastrs" not in said, said)

        # An old doctor's --upgrade runs the build.sh that it has just fetched.
        got = run("build.sh")
        check("the build works without them", got.returncode == 0 and (release / "clovi").exists(), got.stderr)
        check("and removes the programs they left", not (release / "quik").exists() and not (release / "fastrs").exists())
    finally:
        shutil.rmtree(base, ignore_errors=True)

# cmd.exe goes on from where it was in the old cuacode.cmd once an upgrade has replaced it. The
# earliest place is after the doctor in the first version, at 1311 bytes. Past the end it stops.
stub = (ROOT / "bin/cuacode.cmd").read_bytes().replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
check("the new cuacode.cmd ends before any old one goes on", len(stub) < 1311, len(stub))

lines = (ROOT / "run.cmd").read_text().splitlines()
starts = [line for line in lines if re.match(r'"%(RELEASE|DOCTOR)%', line)]
check("each line of run.cmd that starts a program also leaves, and says how it went", len(starts) == 3 and all("exit /b 0" in line and "exit /b 1" in line for line in starts), starts)
labels = {line[1:].lower() for line in lines if line.startswith(":")}
goes = {m.lower() for line in lines for m in re.findall(r"\bgoto (\w+)", line) if not line.startswith("rem")}
check("run.cmd only goes to places it has", goes <= labels, goes - labels)
doctor = (ROOT / "rust/src/doctor.rs").read_text()
crates = re.findall(r'^\[package\]\nname = "([^"]+)"', "\n".join(f.read_text() for f in [ROOT / "rust/Cargo.toml", *ROOT.glob("rust/*/Cargo.toml")]), re.M)
asked = re.findall(r'"-p", "([^"]+)"', doctor)
check("the doctor on Windows builds only what there is", asked and set(asked) <= set(crates), asked)

if FAILS:
    print(f"\n{len(FAILS)} check(s) failed: " + ", ".join(FAILS))
    sys.exit(1)
print("\nall ok")
