#!/usr/bin/env python3
"""Universal programs with their libraries in one folder (ADR 0074).

  bundle.py <output folder> <folder with prefix-arm64 and prefix-x86_64> <program...>

Copies the programs and every library of the prefixes they need, makes them
find each other in the folder they are in (@loader_path), joins the two
architectures and signs the result ad hoc, without which Apple silicon runs
nothing. Fails when something outside the folder and macOS itself is needed,
or when a file needs a newer macOS than the app.
"""
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

ARCHS = ["arm64", "x86_64"]
SYSTEM = ("/usr/lib/", "/System/Library/")


def run(*args) -> str:
    done = subprocess.run([str(a) for a in args], capture_output=True, text=True)
    if done.returncode != 0:
        sys.exit(f"{' '.join(map(str, args))}: {done.stderr or done.stdout}")
    return done.stdout


def needs(file: Path) -> list[str]:
    """Install names the file links to, without its own."""
    names = [line.strip().split(" (")[0] for line in run("otool", "-L", file).splitlines()[1:]]
    own = run("otool", "-D", file).splitlines()[1:]
    return [n for n in names if n not in own]


def stage(prefix: Path, programs: list[str], out: Path) -> None:
    """The files of one architecture, flat, with relative install names."""
    out.mkdir(parents=True)
    todo = [(prefix / "bin" / p, p) for p in programs]
    done = set()
    while todo:
        source, name = todo.pop()
        if name in done:
            continue
        done.add(name)
        target = out / name
        shutil.copyfile(source.resolve(strict=True), target)
        target.chmod(0o755)
        changes = []
        for need in needs(target):
            if need.startswith(SYSTEM):
                continue
            base = os.path.basename(need)
            library = prefix / "lib" / base
            if not library.exists() or not (need.startswith("@") or need.startswith(str(prefix))):
                sys.exit(f"{name} needs {need}, which is neither ours nor part of macOS")
            changes += ["-change", need, f"@loader_path/{base}"]
            todo.append((library, base))
        run("strip", "-x", target)
        if name not in programs:
            changes += ["-id", f"@loader_path/{name}"]
        if changes:
            run("install_name_tool", *changes, target)


def main() -> None:
    out, work, programs = Path(sys.argv[1]), Path(sys.argv[2]), sys.argv[3:]
    staged = work / "staged"
    shutil.rmtree(staged, ignore_errors=True)
    for arch in ARCHS:
        stage(work / f"prefix-{arch}", programs, staged / arch)
    files = {arch: sorted(p.name for p in (staged / arch).iterdir()) for arch in ARCHS}
    if files["arm64"] != files["x86_64"]:
        sys.exit(f"the architectures differ: {files}")
    shutil.rmtree(out, ignore_errors=True)
    out.mkdir()
    limit = tuple(map(int, os.environ["MACOSX_DEPLOYMENT_TARGET"].split(".")))
    for name in files["arm64"]:
        run("lipo", "-create", *(staged / a / name for a in ARCHS), "-output", out / name)
        archs = run("lipo", "-archs", out / name).split()
        if sorted(archs) != ARCHS:
            sys.exit(f"{name} is for {archs}")
        for arch in ARCHS:
            # "minos" only: "version" there is the one of the linker.
            oldest = re.findall(r"\bminos (\d+)\.(\d+)", run("vtool", "-show-build", staged / arch / name))
            if len(oldest) != 1 or tuple(map(int, oldest[0])) > limit:
                sys.exit(f"{name} ({arch}) needs macOS {oldest}, the app runs on {limit}")
        run("codesign", "--force", "--sign", "-", out / name)
        run("codesign", "--verify", "--strict", out / name)
        print(name, archs, [n for n in needs(staged / "arm64" / name) if not n.startswith(SYSTEM)])


main()
