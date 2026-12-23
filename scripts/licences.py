import json
import pathlib
import re
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "RUST_LICENCES.md"
PROGRAMS = ("loom", "loom-cli")
PLATFORMS = (
    "x86_64-pc-windows-msvc",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
)
COMPILED_IN_BY_BUILD_SCRIPT = ("openssl-src",)
BUNDLED_C_LIBRARIES = {
    "libdbus-sys": ["vendor/dbus/COPYING"],
    "libgit2-sys": [
        "libgit2/COPYING",
        "libgit2/deps/llhttp/LICENSE-MIT",
        "libgit2/deps/pcre/LICENCE",
    ],
    "libz-sys": ["src/zlib/LICENSE"],
    "openssl-src": ["openssl/LICENSE.txt"],
    "zstd-sys": ["zstd/LICENSE"],
}
SAME_AUTHOR_SAME_LICENCE = {"alloc-stdlib": "alloc-no-stdlib", "clipboard-win": "error-code"}
NOTICE_NAME = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.IGNORECASE)
SOURCE_SUFFIXES = {".rs", ".toml", ".json", ".html", ".py", ".hbs"}
OTHER_CHOICE = re.compile(r"apache|unlicense|zlib|boost|lgpl|gpl|0bsd|cc0", re.IGNORECASE)
MIT = """MIT License

Copyright (c) {holders}

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE."""
INTRODUCTION = """# Licences of the Rust libraries in Loom

The Loom app and `loom-cli` for Windows, macOS and Linux contain the libraries below. Where a library offers a choice of licences that includes MIT, Loom uses it under MIT, and otherwise under Apache-2.0 where that is offered. The source code of each library is at `https://crates.io/crates/<name>/<version>`.

`scripts/licences.py` writes this file.
"""


def metadata():
    command = ["cargo", "metadata", "--format-version", "1", "--locked"]
    for platform in PLATFORMS:
        command += ["--filter-platform", platform]
    done = subprocess.run(command, cwd=ROOT, stdout=subprocess.PIPE, check=True)
    return json.loads(done.stdout)


def shipped(data):
    packages = {package["id"]: package for package in data["packages"]}
    nodes = {node["id"]: node for node in data["resolve"]["nodes"]}
    waiting = [
        package["id"]
        for package in data["packages"]
        if package["source"] is None and package["name"] in PROGRAMS
    ]
    seen = set()
    while waiting:
        current = waiting.pop()
        if current in seen or is_macro(packages[current]):
            continue
        seen.add(current)
        for dependency in nodes[current]["deps"]:
            is_linked = any(kind["kind"] is None for kind in dependency["dep_kinds"])
            name = packages[dependency["pkg"]]["name"]
            if is_linked or name in COMPILED_IN_BY_BUILD_SCRIPT:
                waiting.append(dependency["pkg"])
    found = [packages[package] for package in seen if packages[package]["source"]]
    return sorted(found, key=lambda package: (package["name"], package["version"]))


def is_macro(package):
    return any("proc-macro" in target["kind"] for target in package["targets"])


def folder_of(package):
    return pathlib.Path(package["manifest_path"]).parent


def notice_files(package):
    folder = folder_of(package)
    files = []
    for path in sorted(folder.iterdir()):
        if not NOTICE_NAME.match(path.name) or path.suffix in SOURCE_SUFFIXES:
            continue
        files += sorted(inner for inner in path.iterdir() if inner.is_file()) if path.is_dir() else [path]
    if not files and package["license_file"]:
        files = [folder / package["license_file"]]
    is_under_mit = " OR " in package["license"].replace("/", " OR ") and any(
        "mit" in path.name.lower() for path in files
    )
    if is_under_mit:
        files = [path for path in files if not OTHER_CHOICE.search(path.name)]
    return files + [folder / name for name in BUNDLED_C_LIBRARIES.get(package["name"], [])]


def texts_of(package, by_name):
    texts = [read(path) for path in notice_files(package)]
    if texts:
        return texts
    relative = by_name.get(SAME_AUTHOR_SAME_LICENCE.get(package["name"]))
    if relative:
        return texts_of(relative, by_name)
    choices = re.split(r"\s+OR\s+|/", package["license"])
    if "MIT" in choices:
        holders = ", ".join(re.sub(r"\s*<.*?>", "", author) for author in package["authors"])
        return [MIT.format(holders=holders or f"the {package['name']} contributors")]
    if "Apache-2.0" in choices:
        return [read(next(folder_of(by_name["windows"]).glob("license-apache*")))]
    if "CC0-1.0" in choices:
        return ["Dedicated to the public domain by its author under CC0 1.0."]
    sys.exit(f"No licence text for {package['name']} {package['version']} ({package['license']})")


def read(path):
    text = path.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n")
    return "\n".join(line.rstrip() for line in text.split("\n")).strip("\n")


def document(packages):
    by_name = {package["name"]: package for package in packages}
    groups = {}
    for package in packages:
        for text in texts_of(package, by_name):
            words = " ".join(re.findall(r"\w+", text.lower()))
            users = groups.setdefault(words, (text, []))[1]
            name = f"{package['name']} {package['version']}"
            if name not in users:
                users.append(name)
    parts = [INTRODUCTION]
    for text, users in sorted(groups.values(), key=lambda group: (-len(group[1]), group[1])):
        fence = "```"
        while fence in text:
            fence += "`"
        parts.append(f"## {', '.join(users)}\n\n{fence}text\n{text}\n{fence}\n")
    return "\n".join(parts)


def main():
    wanted = document(shipped(metadata()))
    if "--check" in sys.argv[1:]:
        kept = OUTPUT.read_text(encoding="utf-8") if OUTPUT.exists() else ""
        if kept != wanted:
            sys.exit(f"{OUTPUT.name} is out of date. Run: python scripts/licences.py")
        return
    OUTPUT.write_text(wanted, encoding="utf-8", newline="\n")
    print(f"{OUTPUT.name}: {len(wanted.encode())} bytes")


if __name__ == "__main__":
    main()
