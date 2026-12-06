#!/usr/bin/env python3
"""Build pinned upstream Sparkle plus the reviewed application-relaunch patch.

UUIDs survive the release pipeline's removal/replacement of code signatures.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
from owl_bundle import artifact_sha256, unreadable_by_others
import stat
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent.parent
REVISION = "41847a58cdef7506b257591fcca6f9495df591d4"
SOURCE_SHA256 = "7c4af8fb8ba319d2b55c90af8b29ddc530d03cccac28b6b60638b032a61e5b8d"
PATCH = ROOT / "patches/sparkle/application-relaunch.patch"
RECEIPT = Path("Versions/B/Resources/OwltypeSparkleBuild.json")
UPDATER = Path("Versions/B/Updater.app/Contents/MacOS/Updater")


def prepare_registrations(root):
    override = os.environ.get("CLEANUP_APP_REGISTRATIONS", "").strip()
    candidates = [
        override,
        shutil.which("cleanup-app-registrations") or "",
        str(Path.home() / ".local/bin/cleanup-app-registrations"),
    ]
    cmd = next((c for c in candidates if c and os.access(c, os.X_OK)), None)
    if cmd is None:
        raise RuntimeError("cleanup-app-registrations not found on PATH or ~/.local/bin")
    result = subprocess.run([cmd, str(root)], capture_output=True, text=True, check=False)
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip() or f"exit {result.returncode}"
        raise RuntimeError(detail)


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def uuids(binary):
    output = subprocess.check_output(["xcrun", "dwarfdump", "--uuid", str(binary)], text=True)
    result = dict((arch, uuid) for uuid, arch in re.findall(r"UUID: ([0-9A-F-]+) \(([^)]+)\)", output))
    if set(result) != {"arm64"}:
        raise ValueError("Sparkle Updater must contain only arm64")
    return result


def identity():
    return {"upstreamRevision": REVISION, "patchSHA256": hashlib.sha256(PATCH.read_bytes()).hexdigest(),
            "builderSHA256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest()}


def verify(framework):
    # A build made under a private umask is not current: the App ships it to other users.
    unreadable = unreadable_by_others(framework)
    if unreadable:
        raise ValueError("Sparkle build has entries other users cannot read (make clean-sparkle "
                         f"if a rebuild keeps them): {', '.join(unreadable[:10])}")
    receipt = json.loads((framework / RECEIPT).read_text())
    expected = {**identity(), "updaterUUIDs": uuids(framework / UPDATER)}
    if receipt != expected:
        raise ValueError("Sparkle build receipt differs from the reviewed patch or Updater binary")
    if b"openApplicationAtURL:configuration:completionHandler:" not in (framework / UPDATER).read_bytes():
        raise ValueError("Sparkle Updater lacks the application launch API")


def verify_cached(framework, stamp):
    if stamp.read_text().strip() != artifact_sha256(framework):
        raise ValueError("cached Sparkle framework payload differs from its build")
    verify(framework)


def verify_source_digest(source):
    entries = []
    for path in sorted(source.rglob("*")):
        relative = path.relative_to(source).as_posix()
        permissions = path.lstat().st_mode
        if stat.S_ISLNK(permissions):
            entries.append([relative, "symlink", str(path.readlink())])
        elif stat.S_ISREG(permissions):
            mode = "executable" if permissions & 0o111 else "file"
            entries.append([relative, mode, hashlib.sha256(path.read_bytes()).hexdigest()])
        elif not stat.S_ISDIR(permissions):
            raise ValueError(f"unexpected Sparkle source entry: {relative}")
    digest = hashlib.sha256(json.dumps(entries, separators=(",", ":"), ensure_ascii=True).encode()).hexdigest()
    if digest != SOURCE_SHA256:
        raise ValueError("Sparkle source differs from the pinned upstream tree")


def verify_upstream(upstream):
    if not stat.S_ISDIR(upstream.lstat().st_mode):
        raise ValueError("Sparkle source must be a directory")
    if (upstream / ".git").exists():
        revision = run("git", "--no-replace-objects", "-C", str(upstream),
                       "rev-parse", "--verify", "HEAD^{commit}",
                       capture_output=True, text=True).stdout.strip()
        if revision != REVISION:
            raise ValueError("unexpected Sparkle submodule revision")
    else:
        verify_source_digest(upstream)
    root = upstream.parent
    if (root / ".git").exists():
        git = ("git", "--no-replace-objects", "-C", str(root))
        committed = run(*git, "ls-tree", "-z", "HEAD", "--", upstream.name, capture_output=True).stdout
        staged = run(*git, "ls-files", "--stage", "-z", "--", upstream.name, capture_output=True).stdout
        path = os.fsencode(upstream.name)
        if (committed != f"160000 commit {REVISION}\t".encode() + path + b"\0"
                or staged != f"160000 {REVISION} 0\t".encode() + path + b"\0"):
            raise ValueError("unexpected Sparkle gitlink in the parent repository")


def prepare_source(upstream, source):
    """Materialize the pinned tree before applying the reviewed patch."""
    if (upstream / ".git").exists():
        archive = source / "upstream.tar"
        run("git", "--no-replace-objects", "-C", str(upstream),
            "archive", "--format=tar", "-o", str(archive), REVISION)
        run("tar", "-xf", str(archive), "-C", str(source))
        archive.unlink()
    else:
        shutil.copytree(upstream, source, dirs_exist_ok=True, symlinks=True)
    verify_source_digest(source)
    run("git", "apply", "--check", str(PATCH), cwd=source)
    run("git", "apply", str(PATCH), cwd=source)


def build():
    os.umask(0o022)
    upstream = ROOT / "Sparkle"
    verify_upstream(upstream)
    destination = ROOT / "Frameworks/Sparkle.framework"
    stamp = destination.with_name(".sparkle-framework.sha256")
    try:
        verify_cached(destination, stamp)
        print("Sparkle patched build is current")
        return
    except (OSError, ValueError, subprocess.CalledProcessError):
        pass
    work = ROOT / "build/sparkle-patched"
    work.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="source-", dir=work) as temporary:
        source = Path(temporary)
        prepare_source(upstream, source)
        prefix_map = f"-ffile-prefix-map={source}=Sparkle"
        run("xcodebuild", "-quiet", "-project", str(source / "Sparkle.xcodeproj"),
            "-scheme", "Sparkle", "-configuration", "Release", "-derivedDataPath", str(work / "derived"),
            "ARCHS=arm64", "ONLY_ACTIVE_ARCH=NO", "MACOSX_DEPLOYMENT_TARGET=14.0", "CODE_SIGNING_ALLOWED=NO",
            "CODE_SIGNING_REQUIRED=NO", "CODE_SIGN_IDENTITY=", "DEBUG_INFORMATION_FORMAT=dwarf-with-dsym",
            "OTHER_CFLAGS=$(inherited) " + prefix_map,
            "OTHER_CPLUSPLUSFLAGS=$(inherited) " + prefix_map, "build")
        built = work / "derived/Build/Products/Release/Sparkle.framework"
        receipt = {**identity(), "updaterUUIDs": uuids(built / UPDATER)}
        (built / RECEIPT).write_text(json.dumps(receipt, indent=2, sort_keys=True) + "\n")
        verify(built)
        destination.parent.mkdir(exist_ok=True)
        # Publish only the validated build, preserving the previous framework on build failure.
        staged = destination.with_name("Sparkle.framework.new")
        if staged.exists():
            prepare_registrations(staged)
            shutil.rmtree(staged)
            prepare_registrations(staged)
        shutil.copytree(built, staged, symlinks=True)
        digest = artifact_sha256(staged)
        if destination.exists():
            prepare_registrations(destination)
            shutil.rmtree(destination)
            prepare_registrations(destination)
        prepare_registrations(staged)
        staged.rename(destination)
        prepare_registrations(staged)
        stamp.write_text(digest + "\n")
        print("Built official Sparkle pin with application-relaunch patch")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", type=Path)
    args = parser.parse_args()
    if args.check:
        verify(args.check)
        print("Sparkle application-relaunch build verified")
    else:
        build()


if __name__ == "__main__":
    main()
