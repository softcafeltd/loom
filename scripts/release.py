import argparse
import ctypes
import json
import os
import pathlib
import re
import shlex
import subprocess
import sys

import licences

ROOT = licences.ROOT
CARGO_HOME = pathlib.Path(os.environ.get("CARGO_HOME") or pathlib.Path.home() / ".cargo")
VERSION = re.compile(r"\d+\.\d+\.\d+([-+][0-9A-Za-z.-]+)?")
C_LIBRARY_VERSIONS = {
    "aws-lc-sys": ("AWS-LC", "aws-lc/include/openssl/base.h", r'AWSLC_VERSION_NUMBER_STRING "([^"]+)"'),
    "libdbus-sys": ("D-Bus", "vendor/dbus/NEWS", r"^dbus ([\d.]+)"),
    "libgit2-sys": ("libgit2", "libgit2/include/git2/version.h", r'LIBGIT2_VERSION\s+"([^"]+)"'),
    "libsqlite3-sys": ("SQLite", "sqlite3/sqlite3.h", r'SQLITE_VERSION\s+"([^"]+)"'),
    "libz-sys": ("zlib", "src/zlib/zlib.h", r'ZLIB_VERSION "([^"]+)"'),
    "zstd-sys": ("Zstandard", "zstd/lib/zstd.h", None),
}


def replace_once(path, pattern, replacement):
    text = path.read_text(encoding="utf-8")
    changed, count = re.subn(pattern, replacement, text, count=1, flags=re.MULTILINE)
    if count != 1:
        sys.exit(f"{path.name} has no version to replace")
    path.write_text(changed, encoding="utf-8", newline="\n")


def set_version(version):
    if not VERSION.fullmatch(version):
        sys.exit(f"{version!r} is not a version")
    replace_once(ROOT / "Cargo.toml", r'^version = "[^"]*"', f'version = "{version}"')
    lock = ROOT / "Cargo.lock"
    text = lock.read_text(encoding="utf-8")
    names = "|".join(re.escape(name) for name in members())
    own_packages = rf'^(name = "(?:{names})"\nversion = )"[^"]*"'
    text = re.sub(own_packages, rf'\g<1>"{version}"', text, flags=re.MULTILINE)
    lock.write_text(text, encoding="utf-8", newline="\n")


def members():
    manifests = [ROOT / "Cargo.toml", *sorted(ROOT.glob("crates/*/Cargo.toml"))]
    return [
        re.search(r'^name = "([^"]+)"', path.read_text(encoding="utf-8"), re.MULTILINE).group(1)
        for path in manifests
    ]


def host():
    shown = subprocess.run(["rustc", "-vV"], stdout=subprocess.PIPE, check=True, encoding="utf-8")
    return re.search(r"^host: (.+)$", shown.stdout, re.MULTILINE).group(1)


def sysroot():
    shown = subprocess.run(
        ["rustc", "--print", "sysroot"], stdout=subprocess.PIPE, check=True, encoding="utf-8"
    )
    return pathlib.Path(shown.stdout.strip())


def spellings(path):
    names = [str(path), path.as_posix()]
    if os.name == "nt":
        short = ctypes.create_unicode_buffer(32768)
        if ctypes.windll.kernel32.GetShortPathNameW(str(path), short, len(short)):
            names += [short.value, short.value.replace("\\", "/")]
    return list(dict.fromkeys(names))


def build(target):
    is_msvc = (target or host()).endswith("-msvc")
    folder = pathlib.Path(os.environ.get("CARGO_TARGET_DIR") or ROOT / "target")
    folder.mkdir(parents=True, exist_ok=True)
    folders = [(ROOT, "/loom"), (folder, "/build"), (CARGO_HOME, "/cargo"), (sysroot(), "/rust")]
    shown_as = {spelling: name for path, name in folders for spelling in spellings(path)}
    rust_flags = [f"--remap-path-prefix={path}={name}" for path, name in shown_as.items()]
    if is_msvc:
        rust_flags.append("-Ccontrol-flow-guard")
        c_flags = [f"/d1trimfile:{path}\\" for path in shown_as if "/" not in path]
    else:
        c_flags = [f"-ffile-prefix-map={path}={name}" for path, name in shown_as.items()]
    environment = dict(
        os.environ,
        CARGO_ENCODED_RUSTFLAGS="\x1f".join(rust_flags),
        CC_SHELL_ESCAPED_FLAGS="1",
        CFLAGS=shlex.join(c_flags),
        CXXFLAGS=shlex.join(c_flags),
    )
    command = ["cargo", "build", "--release", "--locked"]
    for program in licences.PROGRAMS:
        command += ["--package", program]
    if target:
        command += ["--target", target]
    subprocess.run(command, cwd=ROOT, env=environment, check=True)
    suffix = ".exe" if is_msvc else ""
    for program in licences.PROGRAMS:
        refuse_builder_paths(folder / (target or "") / "release" / f"{program}{suffix}")


def refuse_builder_paths(program):
    content = program.read_bytes().lower()
    for path in (ROOT, CARGO_HOME, pathlib.Path.home()):
        for shown in spellings(path):
            for encoding in ("utf-8", "utf-16-le"):
                at = content.find(shown.lower().encode(encoding))
                if at >= 0:
                    sys.exit(f"{program} contains a path of this computer: {content[at:at + 160]!r}")
    print(f"{program}: no path of this computer")


def components(output):
    data = licences.metadata()
    checksums = {
        (name, version): checksum
        for name, version, checksum in re.findall(
            r'^name = "([^"]+)"\nversion = "([^"]+)"\nsource = "[^"]+"\nchecksum = "([0-9a-f]{64})"',
            (ROOT / "Cargo.lock").read_text(encoding="utf-8"),
            re.MULTILINE,
        )
    }
    listed = []
    for package in licences.shipped(data):
        name, version = package["name"], package["version"]
        address = f"pkg:cargo/{name}@{version}"
        listed.append(
            {
                "type": "library",
                "bom-ref": address,
                "name": name,
                "version": version,
                "purl": address,
                "licenses": [{"expression": package["license"].replace("/", " OR ")}],
                "hashes": [{"alg": "SHA-256", "content": checksums[name, version]}],
            }
        )
        if name in C_LIBRARY_VERSIONS:
            listed.append(c_library(package, address))
    version = next(p["version"] for p in data["packages"] if p["name"] == "loom" and not p["source"])
    document = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {
            "component": {
                "type": "application",
                "bom-ref": "loom",
                "name": "Loom",
                "version": version,
                "supplier": {"name": "SoftCafe IT Solution Ltd."},
                "licenses": [{"expression": "GPL-3.0-or-later"}],
            }
        },
        "components": listed,
    }
    output.write_text(json.dumps(document, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(f"{output}: {len(listed)} components")


def c_library(package, address):
    name, file, pattern = C_LIBRARY_VERSIONS[package["name"]]
    text = (licences.folder_of(package) / file).read_text(encoding="utf-8", errors="replace")
    if pattern:
        version = re.search(pattern, text, re.MULTILINE).group(1)
    else:
        parts = ("MAJOR", "MINOR", "RELEASE")
        version = ".".join(
            re.search(rf"ZSTD_VERSION_{part}\s+(\d+)", text).group(1) for part in parts
        )
    return {
        "type": "library",
        "bom-ref": f"{address}#{name}",
        "name": name,
        "version": version,
        "description": f"C source compiled into {package['name']}",
    }


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("version").add_argument("version")
    commands.add_parser("build").add_argument("--target")
    commands.add_parser("components").add_argument("output", type=pathlib.Path)
    given = parser.parse_args()
    if given.command == "version":
        set_version(given.version)
    elif given.command == "build":
        build(given.target)
    else:
        components(given.output)


if __name__ == "__main__":
    main()
