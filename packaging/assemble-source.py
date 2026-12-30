#!/usr/bin/env python3
"""Compose a source release from pinned Git commits and explicit local inputs."""
from __future__ import annotations

import argparse
from collections import Counter
import gzip
import hashlib
import io
import json
from pathlib import Path, PurePosixPath
import re
import shutil
import stat
import subprocess
import tarfile
import tempfile
import tomllib


LICENSES = ("LICENSE", "LICENSE-NOTICE.md")
HISTORICAL_MIT = "LICENSES/MIT.txt"
PRESENTER_PATHS = (*LICENSES, "presenters/macos")
WAYLAND_PATHS = tuple(f"presenters/linux/{name}" for name in (
    "desktop_wayland.py", "wayland_session.py", "plasma_wallpaper.py",
    "gnome_wallpaper.py", "hyprland_wallpaper.py", "layer_wallpaper.py", "README.md",
))
COMMIT = re.compile(r"[0-9a-f]{40}")
SHA256 = re.compile(r"[0-9a-f]{64}")
VERSION = re.compile(r"[0-9]+\.[0-9]+\.[0-9]+")
PRIVATE_MARKERS = (
    b"private-test-only",
    b"private staged asset",
    b"private candidate",
    b"not clearance to distribute",
)


def sha(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def regular_files(root: Path) -> dict[str, Path]:
    if root.is_symlink() or not root.is_dir():
        raise ValueError(f"not a regular input directory: {root}")
    result = {}
    for path in sorted(root.rglob("*")):
        mode = path.lstat().st_mode
        name = path.relative_to(root).as_posix()
        if path.name in {".git", ".DS_Store"} or path.name.startswith("._"):
            raise ValueError(f"unwanted input file: {name}")
        if not stat.S_ISDIR(mode):
            if not stat.S_ISREG(mode):
                raise ValueError(f"not a regular input file: {name}")
            result[name] = path
    return result


def git(repo: Path, *args: str) -> bytes:
    return subprocess.check_output(["git", "-C", str(repo), *args])


def unpack(archive: tarfile.TarFile, destination: Path) -> None:
    # Extract only files/directories using our own paths. Do not preserve mode
    # bits other than executability or follow any links from an input.
    seen = set()
    for member in archive:
        name = PurePosixPath(member.name)
        if not name.parts and member.isdir():  # Some tar tools emit './'.
            continue
        if (not name.parts or name.is_absolute() or ".." in name.parts
                or "\\" in member.name or name in seen
                or any(p == ".git" or p == ".DS_Store" or p.startswith("._") for p in name.parts)):
            raise ValueError(f"unexpected archive member: {member.name}")
        seen.add(name)
        target = destination.joinpath(*name.parts)
        if member.isdir():
            target.mkdir(parents=True, exist_ok=True)
        elif member.isfile():
            target.parent.mkdir(parents=True, exist_ok=True)
            with archive.extractfile(member) as source, target.open("xb") as output:
                shutil.copyfileobj(source, output)
            target.chmod(0o755 if member.mode & 0o111 else 0o644)
        else:
            raise ValueError(f"links and special files are not allowed: {member.name}")


def export(repo: Path, commit: str, target: Path, *paths: str) -> str:
    if not COMMIT.fullmatch(commit):
        raise ValueError("Git pins must be exact, full commit IDs")
    if git(repo, "rev-parse", f"{commit}^{{commit}}").decode().strip() != commit:
        raise ValueError("Git pin does not identify an exact commit")
    with tarfile.open(fileobj=io.BytesIO(git(repo, "archive", commit, "--", *paths))) as tar:
        unpack(tar, target)
    return git(repo, "rev-parse", f"{commit}^{{tree}}").decode().strip()


def export_launcher(repo: Path, commit: str, target: Path, *, include_wayland: bool = False) -> str:
    # Older pins include a standalone MIT text. Newer pins preserve it within
    # LICENSE-NOTICE.md, which is always copied into the installed package.
    if not COMMIT.fullmatch(commit):
        raise ValueError("Git pins must be exact, full commit IDs")
    paths = (*PRESENTER_PATHS, *WAYLAND_PATHS) if include_wayland else PRESENTER_PATHS
    if git(repo, "ls-tree", commit, "--", HISTORICAL_MIT).strip():
        paths = (*paths, HISTORICAL_MIT)
    tree = export(repo, commit, target, *paths)
    required = (*LICENSES, "presenters/macos/build.sh")
    for name in (*required, *WAYLAND_PATHS) if include_wayland else required:
        if not (target / name).is_file():
            raise ValueError(f"pinned launcher missing {name}")
    if not (target / HISTORICAL_MIT).is_file():
        notice = (target / "LICENSE-NOTICE.md").read_bytes()
        if b"\nMIT License\n" not in notice or b"The above copyright notice and this permission notice" not in notice:
            raise ValueError("pinned launcher missing the retained historical MIT notice")
    return tree


def validate_stock(root: Path, status: str) -> None:
    files = regular_files(root)
    if not {"STOCK-SHA256SUMS", "ASSET-CREDITS.md", "default.scene.toml", "earth.scene.toml"} <= files.keys():
        raise ValueError("stock archive must contain the manifest, credits and the two base scenes at its root")
    expected = {}
    for line in files.pop("STOCK-SHA256SUMS").read_text().splitlines():
        digest, separator, name = line.partition("  ")
        if not separator or not SHA256.fullmatch(digest) or name in expected:
            raise ValueError(f"invalid stock checksum record: {line}")
        expected[name] = digest
    if set(expected) != set(files) or any(sha(path) != expected[name] for name, path in files.items()):
        raise ValueError("stock file list or checksum does not match STOCK-SHA256SUMS")
    if status in {"release_candidate", "release"}:
        for name, path in files.items():
            if path.suffix.lower() in {".md", ".txt", ".json"} and path.stat().st_size <= 1024 * 1024:
                if any(marker in path.read_bytes().lower() for marker in PRIVATE_MARKERS):
                    raise ValueError(f"stock asset still carries a private staging marker: {name}")


def vendor_package(source: Path, root: Path, lock_path: Path) -> tuple[str, str]:
    entries = tomllib.loads(lock_path.read_text())["package"]
    expected = {}
    for item in entries:
        if not item.get("source"):  # Path dependencies live in the renderer tree.
            continue
        if item["source"] != "registry+https://github.com/rust-lang/crates.io-index":
            raise ValueError(f"unsupported locked Cargo registry: {item['source']}")
        expected[item["name"], item["version"]] = item["checksum"]
    files = regular_files(source)
    stock = root / "vendor"
    inventory = []
    notices = root / "THIRD-PARTY-NOTICES"
    notices.mkdir()
    shutil.copyfile(root / "LICENSE", notices / "RENDERER-LICENSE")
    actual = {}
    versions = Counter(name for name, _ in expected)
    for crate in sorted(source.iterdir()):
        if not crate.is_dir():
            raise ValueError(f"unexpected top-level vendor path: {crate.name}")
        package = tomllib.loads((crate / "Cargo.toml").read_text())["package"]
        key = (package["name"], package["version"])
        name, version = key
        canonical = name if versions[name] == 1 else f"{name}-{version}"
        png_header = None
        if key in actual:
            raise ValueError(f"duplicate vendored crate: {key}")
        actual[key] = crate
        manifest = json.loads((crate / ".cargo-checksum.json").read_text())
        if key not in expected or manifest["package"] != expected[key]:
            raise ValueError(f"vendored package checksum does not match the lockfile: {key}")
        crate_files = {n.removeprefix(f"{crate.name}/"): p for n, p in files.items()
                       if n.startswith(f"{crate.name}/")}
        checksums = manifest["files"]
        extras = set(crate_files) - {".cargo-checksum.json"} - set(checksums)
        # The bundled Windows FreeType build expects this generated libpng
        # header at the include root. It is a byte-identical copy of the
        # vendor-verified prebuilt input, never an externally supplied patch.
        if key[0] == "freetype-sys" and "libpng/scripts/pnglibconf.h.prebuilt" in checksums:
            png_header = ("libpng/scripts/pnglibconf.h.prebuilt", "libpng/pnglibconf.h")
            if extras == {png_header[1]} and sha(crate_files[png_header[1]]) == checksums[png_header[0]]:
                extras.clear()
        if extras or set(checksums) - set(crate_files):
            raise ValueError(f"vendored file list does not match Cargo checksum manifest: {key}")
        if any(sha(crate_files[n]) != digest for n, digest in checksums.items()):
            raise ValueError(f"vendored file checksum mismatch: {key}")
        target = stock / canonical
        target.mkdir(parents=True)
        # Cargo's directory names and checksum JSON formatting are only
        # transport metadata. Keep the verified source bytes unchanged.
        for filename in sorted(checksums):
            item_path = crate_files[filename]
            dest = target / filename
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(item_path, dest)
            dest.chmod(0o755 if item_path.stat().st_mode & 0o111 else 0o644)
        (target / ".cargo-checksum.json").write_text(
            json.dumps({"files": checksums, "package": expected[key]}, sort_keys=True, separators=(",", ":")) + "\n"
        )
        if png_header is not None:
            shutil.copyfile(target / png_header[0], target / png_header[1])
            (target / png_header[1]).chmod(0o644)
        inventory.append(f"{key[0]}\t{key[1]}\t{package.get('license') or package.get('license-file', '')}")
        for name, item_path in crate_files.items():
            label = PurePosixPath(name).name.upper()
            if label.startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE")) or name == package.get("license-file"):
                dest = notices / "vendored-crates" / f"{key[0]}-{key[1]}" / name
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copyfile(item_path, dest)
    if set(actual) != set(expected):
        raise ValueError("vendored crates do not match all source packages in Cargo.lock")
    tzdb = [crate for (name, _), crate in actual.items() if name == "jiff-tzdb"]
    if len(tzdb) != 1:
        raise ValueError("the Windows package expects one locked jiff-tzdb crate")
    tzdb_release = re.search(r'(?m)^pub\(super\) static VERSION: &str = "([0-9]{4}[a-z]+)";$',
                             (tzdb[0] / "tzname.rs").read_text())
    if tzdb_release is None:
        raise ValueError("cannot identify the IANA version in the vendored jiff-tzdb crate")
    (notices / "crate-inventory.tsv").write_text(
        "crate\tversion\tupstream-license-expression\n" + "\n".join(sorted(inventory)) + "\n"
    )
    sums = "".join(f"{sha(path)}  {name}\n" for name, path in regular_files(notices).items())
    (notices / "SHA256SUMS").write_text(sums)
    tree = "".join(f"{sha(path)}  {int(bool(path.stat().st_mode & 0o111))}  {name}\n"
                   for name, path in regular_files(stock).items())
    return hashlib.sha256(tree.encode()).hexdigest(), tzdb_release[1]


def stage_freetype(source: Path, root: Path) -> str:
    digest, filename = (root / "packaging/freetype-source.sha256").read_text().split()
    if not SHA256.fullmatch(digest) or not re.fullmatch(r"freetype-[0-9.]+\.tar\.xz", filename):
        raise ValueError("invalid FreeType input pin")
    if sha(source) != digest:
        raise ValueError("FreeType source checksum mismatch")
    target = root / "native-source" / filename
    target.parent.mkdir()
    shutil.copyfile(source, target)
    if sha(target) != digest:
        raise ValueError("staged FreeType source checksum mismatch")
    notices = root / "THIRD-PARTY-NOTICES" / "freetype-engine"
    version_dir = filename.removesuffix(".tar.xz")
    notice_paths = ("LICENSE.TXT", "docs/FTL.TXT", "docs/GPLv2.TXT", "src/bdf/README", "src/pcf/README")
    with tarfile.open(target, mode="r:xz") as archive:
        for name in notice_paths:
            member = archive.getmember(f"{version_dir}/{name}")
            if not member.isfile() or member.size > 1024 * 1024:
                raise ValueError(f"not a regular FreeType notice: {name}")
            path = notices / name
            path.parent.mkdir(parents=True, exist_ok=True)
            with archive.extractfile(member) as inp, path.open("xb") as out:
                shutil.copyfileobj(inp, out)
    checksums = root / "THIRD-PARTY-NOTICES/SHA256SUMS"
    sums = "".join(f"{sha(path)}  {name}\n" for name, path in regular_files(checksums.parent).items()
                   if path != checksums)
    checksums.write_text(sums)
    return digest


def pack(root: Path, output: Path, mtime: int) -> None:
    def normalize(member: tarfile.TarInfo) -> tarfile.TarInfo:
        member.uid = member.gid = 0
        member.uname = member.gname = "root"
        member.mode = 0o755 if member.isdir() or member.mode & 0o111 else 0o644
        member.mtime = mtime
        member.pax_headers.clear()
        return member

    # Do not overwrite a prepared release. Write the whole archive in a staging
    # file before atomically creating the requested output name.
    regular_files(root)
    with tempfile.NamedTemporaryFile(dir=output.parent) as temporary:
        with gzip.GzipFile(fileobj=temporary, filename="", mode="wb", mtime=0, compresslevel=6) as compressed:
            with tarfile.open(fileobj=compressed, mode="w|", format=tarfile.PAX_FORMAT) as tar:
                tar.add(root, arcname=root.name, filter=normalize)
        temporary.flush()
        output.hardlink_to(temporary.name)


def assemble(args: argparse.Namespace) -> None:
    if not VERSION.fullmatch(args.version):
        raise ValueError("version must be a three-part release version")
    if not SHA256.fullmatch(args.stock_sha256) or sha(args.stock) != args.stock_sha256:
        raise ValueError("stock input checksum mismatch")
    if args.mtime < 0:
        raise ValueError("mtime must not be negative")
    expected_output = f"xplanet-{args.version}-source.tar.gz"
    if args.output.name != expected_output or args.output.exists() or args.output.is_symlink():
        raise ValueError(f"output must be a new file named {expected_output}")

    with tempfile.TemporaryDirectory(prefix="xplanet-source-") as scratch:
        root = Path(scratch) / f"xplanet-{args.version}"
        root.mkdir()
        renderer = export(args.renderer, args.renderer_commit, root)
        manifest = tomllib.loads((root / "Cargo.toml").read_text())["package"]
        if manifest["name"] != "xplanet-renderer" or manifest["version"] != args.version:
            raise ValueError("the pinned renderer version must match the requested version")
        launcher = export_launcher(
            args.launcher, args.launcher_commit, root / "launcher", include_wayland=args.include_wayland
        )
        with tarfile.open(args.stock, mode="r:gz") as stock:
            unpack(stock, root / "payload")
        validate_stock(root / "payload", args.status)
        lock_path = root / "Cargo.lock"
        vendor, tzdb_release = vendor_package(args.vendor, root, lock_path)
        freetype = stage_freetype(args.freetype_source, root)
        for name in ("build-package.sh", "build-with-cspice.sh", "package-features.sh",
                     "prepare-freetype.sh", "freetype-source.sha256",
                     "prepare-cspice.sh", "cspice-source.sha256"):
            # Take the recipes from the named public source, not the local checkout running the assembler.
            recipe = root / "packaging" / name
            if not recipe.is_file():
                raise ValueError(f"pinned renderer lacks the public recipe: {name}")
            shutil.copyfile(recipe, root / name)
            (root / name).chmod(0o755 if name.endswith(".sh") else 0o644)
        (root / ".cargo").mkdir(exist_ok=True)
        (root / ".cargo/config.toml").write_text('[source.crates-io]\nreplace-with = "vendored-sources"\n\n'
                                                '[source.vendored-sources]\ndirectory = "vendor"\n')
        features = subprocess.check_output(
            ["sh", str(root / "package-features.sh"), "arm64"], text=True
        ).strip()
        cspice_pins = {name: digest for digest, name in (
            line.split() for line in (root / "cspice-source.sha256").read_text().splitlines()
        )}
        pins = {
            "identity": args.version, "renderer_release_commit": args.renderer_commit,
            "renderer_release_tree": renderer, "launcher": args.launcher_commit, "launcher_tree": launcher,
            "cargo_lock_sha256": sha(lock_path), "features": features, "cspice_linkage": "static_external_toolkit_no_kernels",
            "cspice_linux_source_sha256": cspice_pins["cspice.tar.Z"],
            "cspice_windows_source_sha256": cspice_pins["cspice.zip"],
            "runtime_fma_resize": "x86_64_runtime_dispatch", "macos_target": "15.0",
            "windows_iana_tzdb": tzdb_release, "stock_archive_sha256": args.stock_sha256, "vendor_files_sha256": vendor,
            "freetype_source_sha256": freetype,
            "assembly_status": args.status, "archive_member_mtime": args.mtime,
        }
        if args.include_wayland:
            pins["linux_wallpaper"] = "wayland"
        (root / "PACKAGE-PINS").write_text("".join(f"{k}={v}\n" for k, v in pins.items()))
        pack(root, args.output, args.mtime)
    print(f"{sha(args.output)}  {args.output.name}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--renderer", type=Path, required=True)
    parser.add_argument("--renderer-commit", required=True)
    parser.add_argument("--launcher", type=Path, required=True)
    parser.add_argument("--launcher-commit", required=True)
    parser.add_argument("--include-wayland", "--include-plasma", dest="include_wayland",
                        action="store_true",
                        help="bundle the Wayland presenter from the pinned launcher (--include-plasma is a compatibility spelling)")
    parser.add_argument("--stock", type=Path, required=True)
    parser.add_argument("--stock-sha256", required=True)
    parser.add_argument("--vendor", type=Path, required=True)
    parser.add_argument("--freetype-source", type=Path, required=True)
    parser.add_argument("--version", required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--mtime", type=int, default=0)
    parser.add_argument("--status", choices=("local_verification", "release_candidate", "release"), default="local_verification")
    try:
        assemble(parser.parse_args())
    except (OSError, ValueError, KeyError, tarfile.TarError, subprocess.CalledProcessError) as exc:
        parser.exit(1, f"assemble-source: {exc}\n")


if __name__ == "__main__":
    main()
