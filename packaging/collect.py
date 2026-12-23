#!/usr/bin/env python3
"""Licences and component list of a media tool package (ADR 0073, 0074).

  collect.py <folder with source archives> <package folder>

Copies the licence files of every shipped component from its source archive
to <package>/licences/<component>/ and writes <package>/components.json
(name, version, licence, SHA-256 of the source) for scripts/notices.mjs.
Removes the archives of build tools and of LLVM (only its C++ runtime is
shipped, under a licence that asks for no source) from the sources.
Fails for a source archive it does not know and for a component without a
licence file, so that nothing is shipped unnoticed.
"""
import hashlib
import json
import re
import sys
import tarfile
from pathlib import Path

# Source archive (lower case) -> component and licence.
SHIPPED = [
    (r"aom-", "aom", "BSD-2-Clause"),
    (r"dav1d-", "dav1d", "BSD-2-Clause"),
    (r"expat-", "Expat", "MIT"),
    (r"ffmpeg-", "FFmpeg", "LGPL-2.1-or-later"),
    (r"glib-", "GLib", "LGPL-2.1-or-later"),
    (r"highway-", "Highway", "Apache-2.0 OR BSD-3-Clause"),
    (r"lcms2?-", "Little CMS", "MIT"),
    (r"libaom-", "aom", "BSD-2-Clause"),
    (r"libexif-", "libexif", "LGPL-2.1-or-later"),
    (r"libffi-", "libffi", "MIT"),
    (r"libheif-", "libheif", "LGPL-3.0-or-later"),
    (r"libpng-", "libpng", "libpng-2.0"),
    (r"libraw-", "LibRaw", "LGPL-2.1-only OR CDDL-1.0"),
    (r"(lib)?tiff-", "LibTIFF", "libtiff"),
    (r"(lib)?(ultrahdr|uhdr)-|google-libultrahdr-", "libultrahdr", "Apache-2.0"),
    (r"libvpx-", "libvpx", "BSD-3-Clause"),
    (r"libwebp-", "libwebp", "BSD-3-Clause"),
    (r"(mingw-w64|gendef)-", "MinGW-w64 runtime", "ZPL-2.1 AND MIT"),
    (r"llvm-project-", "LLVM runtimes", "Apache-2.0 WITH LLVM-exception"),
    (r"mozjpeg-|mozilla-mozjpeg-", "MozJPEG", "IJG AND BSD-3-Clause AND Zlib"),
    (r"opus-", "Opus", "BSD-3-Clause"),
    (r"proxy-libintl-", "proxy-libintl", "LGPL-2.0-or-later"),
    (r"svt-av1-", "SVT-AV1", "BSD-3-Clause-Clear"),
    (r"vips-", "libvips", "LGPL-2.1-or-later"),
    (r"zlib-ng-", "zlib-ng", "Zlib"),
]
# Tools of the build, of which nothing is shipped.
BUILD_ONLY = re.compile(r"(ccache|cmake|libtool|llvm-mingw|meson|nasm|ninja|pkgconf)-")
LICENCE = re.compile(r"(licen[cs]e|copying|copyright|notice|patents)[^/]*$", re.I)
CODE = re.compile(r"\.(c|h|py|sh|in|cmake|cpp|m4|js)$", re.I)


def content(tar: tarfile.TarFile, member: tarfile.TarInfo) -> bytes:
    file = tar.extractfile(member)
    if file is None:
        sys.exit(f"{member.name} is not a readable file")
    return file.read()


def licences(archive: Path) -> dict[str, bytes]:
    """Licence files at the top of the archive, or one folder below; a link
    (GLib's COPYING) counts as the file it names."""
    found: dict[int, dict[str, bytes]] = {}
    with tarfile.open(archive) as tar:
        for member in tar:
            parts = Path(member.name.removeprefix("./")).parts
            depth = len(parts)
            if not (member.isfile() or member.issym()) or not 1 < depth <= 3:
                continue
            if LICENCE.match(parts[-1]) and not CODE.search(parts[-1]):
                found.setdefault(depth, {})["-".join(parts[1:])] = content(tar, member)
    return found.get(2) or found.get(3) or {}


def main() -> None:
    sources, package = map(Path, sys.argv[1:3])
    archives = sorted(p for p in sources.iterdir() if re.search(r"\.(tar\.\w+|tgz)$", p.name))
    components, problems = [], []
    for archive in archives:
        if BUILD_ONLY.match(archive.name.lower()):
            archive.unlink()
            continue
        known = next((k for k in SHIPPED if re.match(k[0], archive.name.lower())), None)
        if known is None:
            problems.append(f"unknown source archive: {archive.name}")
            continue
        _, name, licence = known
        files = licences(archive)
        if not files:
            problems.append(f"no licence file in {archive.name}")
        target = package / "licences" / name.replace(" ", "-")
        target.mkdir(parents=True, exist_ok=True)
        for file, text in files.items():
            (target / file).write_bytes(text)
        version = re.sub(r"\.(tar\.\w+|tgz)$", "", archive.name).rsplit("-", 1)[-1].removesuffix(".src").removeprefix("v")
        digest = hashlib.sha256(archive.read_bytes()).hexdigest()
        components.append({"name": name, "version": version, "license": licence, "sha256": digest})
        if name == "LLVM runtimes":
            archive.unlink()
    windows = "windows" in package.name
    if windows and not any(c["name"] == "MinGW-w64 runtime" for c in components):
        # FFmpeg for Windows is built with the distribution's compiler.
        target = package / "licences" / "MinGW-w64-runtime"
        target.mkdir(parents=True, exist_ok=True)
        (target / "copyright").write_bytes(Path("/usr/share/doc/mingw-w64-common/copyright").read_bytes())
        components.append({"name": "MinGW-w64 runtime", "version": "", "license": "ZPL-2.1 AND MIT"})
    (package / "components.json").write_text(json.dumps(components, indent=2) + "\n")
    print(json.dumps(components, indent=2))
    if problems:
        sys.exit("\n".join(problems))


main()
