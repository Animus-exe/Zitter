#!/usr/bin/env python3
"""Export a standalone Rust workspace for review without private local files."""

import argparse
import hashlib
import re
import shutil
import subprocess
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "dist" / "Zitter-source.zip"
FOLDER = ROOT / "open-source"
STAMP = OUT.parent / ".open-source.sha256"
CRATES = ("desktop", "unofficial-api")
FILES = (
    "Cargo.toml", "Cargo.lock", "LICENSE", "README.md", ".gitignore",
    "CONTRIBUTING.md", "unofficial-api/README.md",
    ".github/workflows/ci.yml", "scripts/export-source.py",
    "scripts/package-mac.sh", "scripts/Info.plist", "scripts/measure-mac.py",
    "docs/artwork.md", "docs/connecting-x.md", "docs/access.png", "docs/home.png", "docs/dark.png",
    "docs/analytics.png", "docs/prompt.png", "docs/post.png", "docs/notifications.png", "docs/profile.png",
    "docs/conversation.png", "docs/engineering.md",
    "docs/brand/z.svg", "docs/brand/wordmark.svg",
    "docs/brand/macos.svg", "docs/brand/windows.svg",
    "docs/brand/linux-x64.svg", "docs/brand/linux-arm64.svg",
    "docs/live-post.jpg", "docs/live-home.jpg", "docs/live-focus.jpg",
    "docs/live-commands.jpg",
    "unofficial-api/docs/public-reads.md", "unofficial-api/docs/snapshots.md",
    "unofficial-api/docs/account-integration.md", "unofficial-api/docs/publishing.md",
    "scripts/guide/package.json", "scripts/guide/package-lock.json",
    "scripts/guide/build.mjs", "scripts/guide/guide.css", "scripts/guide/guide.js",
)


def inputs():
    for path in FILES:
        yield ROOT / path
    for crate in CRATES:
        yield ROOT / crate / "Cargo.toml"
        for folder, kinds in (("src", {".rs", ".js"}), ("examples", {".rs"})):
            base = ROOT / crate / folder
            for path in base.rglob("*"):
                if path.suffix in kinds and all(
                    not name.startswith(".") for name in path.relative_to(base).parts
                ):
                    yield path
    for asset in ("Inter-LICENSE.txt", "Lucide-LICENSE.txt", "Inter-Regular.ttf",
                  "Inter-SemiBold.ttf", *(f"avatar-{i}.jpg" for i in range(9)),
                  "dusk.jpg", "walk.jpg", "icon.png"):
        yield ROOT / "desktop/assets" / asset


def fingerprint(folder):
    """Account for edits, executable bits and added files, including hidden ones."""
    digest = hashlib.sha256()
    for path in sorted(folder.rglob("*")):
        if path.is_symlink() or not (path.is_dir() or path.is_file()):
            raise ValueError(f"Unexpected filesystem entry at {path}")
        digest.update(path.relative_to(folder).as_posix().encode() + b"\0")
        digest.update(str(path.stat().st_mode).encode() + b"\0")
        if path.is_file():
            digest.update(hashlib.sha256(path.read_bytes()).digest())
    return digest.hexdigest()


def install_folder(stage):
    # Keep the previous fingerprint outside the publishable tree. In particular,
    # don't replace a folder that someone has turned into a Git checkout.
    checksum = fingerprint(stage)
    if FOLDER.is_symlink() or STAMP.is_symlink():
        raise ValueError("Refusing to update a linked export or fingerprint")
    if FOLDER.exists():
        if (not FOLDER.is_dir() or not STAMP.is_file()
                or fingerprint(FOLDER) != STAMP.read_text().strip()):
            raise ValueError(f"Move {FOLDER} aside before exporting. It has local "
                             "changes or its previous fingerprint is missing.")
    previous = stage.parent / "previous"
    if FOLDER.exists():
        FOLDER.rename(previous)
    try:
        stage.rename(FOLDER)
    except OSError:
        if previous.exists():
            previous.rename(FOLDER)
        raise
    STAMP.write_text(checksum + "\n")


def export(folder=False):
    if OUT.parent.is_symlink():
        raise ValueError("Refusing to export through a linked dist directory")
    OUT.parent.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=OUT.parent) as directory:
        stage = Path(directory) / "Zitter"
        for src in sorted(inputs()):
            if not src.is_file() or src.resolve() != src:
                raise ValueError(f"Missing source file or unexpected symlink at {src}")
            dest = stage / src.relative_to(ROOT)
            dest.parent.mkdir(parents=True, exist_ok=True)
            # Exclude local file metadata such as Finder tags and extended attributes.
            shutil.copyfile(src, dest)
            dest.chmod(0o755 if dest.name == "package-mac.sh" else 0o644)
        manifest = stage / "Cargo.toml"
        members = 'members = [' + ', '.join(f'"{name}"' for name in CRATES) + ']'
        contents, n = re.subn(r'^members\s*=\s*\[.*?\]', members,
                              manifest.read_text(), flags=re.MULTILINE | re.DOTALL)
        if n != 1:
            raise ValueError("Expected a single workspace members list")
        manifest.write_text(contents)
        # Prune unrelated workspace dependencies while retaining locked versions.
        host = subprocess.check_output(["rustc", "-vV"], text=True)
        host = next(line.split()[1] for line in host.splitlines() if line.startswith("host:"))
        subprocess.run(["cargo", "metadata", "--offline", "--format-version", "1",
                        "--filter-platform", host], cwd=stage, check=True,
                       stdout=subprocess.DEVNULL)
        lock = (stage / "Cargo.lock").read_text()
        if re.search(r'^name = "xt-(core|cli)"$', lock, flags=re.MULTILINE):
            raise ValueError("Unexpected legacy workspace dependency")
        archive = stage.with_suffix(".zip")
        with zipfile.ZipFile(archive, "w", compression=zipfile.ZIP_DEFLATED) as output:
            for path in sorted(stage.rglob("*")):
                if path.is_file():
                    # Fixed timestamps also make independent exports byte-identical.
                    info = zipfile.ZipInfo(path.relative_to(stage.parent).as_posix())
                    info.create_system = 3
                    mode = 0o100755 if path.name == "package-mac.sh" else 0o100644
                    info.external_attr = mode << 16
                    output.writestr(info, path.read_bytes(), compress_type=zipfile.ZIP_DEFLATED)
        with zipfile.ZipFile(archive) as data:
            if data.testzip():
                raise ValueError("Archive failed verification")
        if folder:
            install_folder(stage)
            print(f"Staged {FOLDER}")
        archive.replace(OUT)
    print(f"Built {OUT}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--folder", action="store_true",
                        help="also stage the workspace in open-source/ for review")
    try:
        export(folder=parser.parse_args().folder)
    except (OSError, ValueError) as error:
        parser.exit(1, f"Export failed. {error}\n")
