#!/usr/bin/env python3
"""Publish one verified Owltype release cohort through responsay.com."""

from __future__ import annotations

import argparse
import hashlib
import json
import mimetypes
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from dataclasses import dataclass
from pathlib import Path
from typing import Protocol, Sequence
from urllib.parse import quote

import owl_bundle


PUBLIC_ORIGIN = "https://downloads.responsay.com"
LEGACY_CLIENT_FEED_URL = "https://responsay.com/owltype/appcast.xml"
SUCCESSOR_CLIENT_FEED_URL = "https://downloads.responsay.com/owltype/v2/appcast.xml"
DOWNLOADS_REPOSITORY = "semantic-craft/downloads"
_BINARY_SUFFIXES = (".dmg", ".pkg", ".tar.gz")
OBJECT_PREFIX = "owltype"
IMMUTABLE_CACHE_CONTROL = "public, max-age=31536000, immutable"
STABLE_CACHE_CONTROL = "public, max-age=0, must-revalidate"
_VERSION_PATTERN = re.compile(r"[0-9]+(?:\.[0-9]+)*")
_HEX_CHARS = frozenset("0123456789abcdef")
_WEBSITE_ALIAS_NAMES = ("Owltype.pkg", "Owltype-update.pkg", "Owltype.dmg", "source.tar.gz")


class DistributionError(RuntimeError):
    pass


@dataclass(frozen=True)
class Upload:
    source: Path
    key: str
    url: str
    sha256: str
    content_type: str
    cache_control: str
    immutable: bool


@dataclass(frozen=True)
class SourceTag:
    name: str
    revision: str
    cohort_id: str


@dataclass(frozen=True)
class VerifiedCohort:
    assets: list[Path]
    version: str
    build_version: str
    feed_mode: str
    revision: str
    cohort_id: str


@dataclass(frozen=True)
class RollbackPlan:
    version: str
    build_version: str
    feed_key: str
    cohort_bytes: bytes
    appcast_bytes: bytes
    website_aliases: tuple[tuple[str, str], ...]


class ObjectStore(Protocol):
    def read(self, key: str) -> bytes | None: ...

    def put(
        self,
        source: Path,
        key: str,
        *,
        content_type: str,
        cache_control: str,
    ) -> None: ...

    def commit(self, message: str) -> None: ...


class PublicVerifier(Protocol):
    def verify(self, url: str, sha256: str) -> None: ...


class SourceTagger(Protocol):
    def inspect(self, tag: SourceTag, *, check_remote: bool = True) -> str: ...

    def publish(self, tag: SourceTag) -> str: ...


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def versioned_asset_url(build_version: str, filename: str) -> str:
    _validate_version(build_version, "build version")
    if Path(filename).name != filename or "/" in filename or "\\" in filename:
        raise DistributionError(f"invalid asset filename: {filename!r}")
    return (
        f"{PUBLIC_ORIGIN}/{OBJECT_PREFIX}/releases/"
        f"{quote(build_version, safe='.')}/{quote(filename, safe='.-')}"
    )


def _validate_version(value: str, label: str) -> None:
    if not _VERSION_PATTERN.fullmatch(value):
        raise DistributionError(f"invalid {label}: {value!r}")


def _validate_hex(value: str, length: int, label: str) -> None:
    if len(value) != length or any(ch not in _HEX_CHARS for ch in value):
        raise DistributionError(f"invalid {label}: {value!r}")


def _require_sha256(record: object, label: str) -> str:
    if not isinstance(record, dict) or not isinstance(record.get("sha256"), str):
        raise DistributionError(f"target release cohort is missing {label} sha256 binding")
    digest = record["sha256"]
    _validate_hex(digest, 64, f"{label} sha256")
    return digest


def sparkle_feed_key(version: str) -> str:
    """2.0.10 starts a new trust domain after loss of the v2 private key."""
    _validate_version(version, "marketing version")
    return "owltype/v3/appcast.xml" if tuple(map(int, version.split("."))) >= (2, 0, 10) else "owltype/v2/appcast.xml"


def _content_type(path: Path) -> str:
    explicit = {
        ".dmg": "application/x-apple-diskimage",
        ".gz": "application/gzip",
        ".json": "application/json",
        ".pkg": "application/octet-stream",
        ".sha256": "text/plain; charset=utf-8",
        ".txt": "text/plain; charset=utf-8",
        ".xml": "application/xml; charset=utf-8",
    }
    return explicit.get(path.suffix, mimetypes.guess_type(path.name)[0] or "application/octet-stream")


def _upload(source: Path, key: str, *, immutable: bool) -> Upload:
    return Upload(
        source=source,
        key=key,
        url=f"{PUBLIC_ORIGIN}/{quote(key, safe='/.-')}",
        sha256=sha256_file(source),
        content_type=_content_type(source),
        cache_control=(IMMUTABLE_CACHE_CONTROL if immutable else STABLE_CACHE_CONTROL),
        immutable=immutable,
    )


def build_publish_plan(
    asset_paths: Sequence[Path],
    *,
    version: str,
    build_version: str,
    feed_mode: str,
) -> list[Upload]:
    _validate_version(version, "marketing version")
    _validate_version(build_version, "build version")
    if feed_mode not in {"bridge", "successor"}:
        raise DistributionError(f"invalid Sparkle feed mode: {feed_mode!r}")
    feed_key = sparkle_feed_key(version)
    if feed_mode == "bridge" and feed_key == "owltype/v3/appcast.xml":
        raise DistributionError("v3 trust recovery requires manual installation, not a legacy bridge")
    paths = [Path(path).resolve() for path in asset_paths]
    if any(not path.is_file() or path.stat().st_size == 0 for path in paths):
        raise DistributionError("publishing contract contains a missing or empty asset")

    by_name = {path.name: path for path in paths}
    if len(by_name) != len(paths):
        raise DistributionError("publishing contract contains duplicate asset names")
    expected_names = {
        "Owltype.pkg",
        "Owltype-update.pkg",
        f"Owltype-{version}.dmg",
        "appcast.xml",
        f"Owltype-macOS-{version}-source.tar.gz",
        f"Owltype-macOS-{version}-source.tar.gz.sha256",
        "OWLTYPE-FILE-MANIFEST.sha256",
        "OWLTYPE-SBOM.spdx.json",
        "OWLTYPE-APP-PROVENANCE.txt",
        "OWLTYPE-RELEASE-COHORT.json",
    }
    if set(by_name) != expected_names:
        missing = sorted(expected_names - set(by_name))
        unexpected = sorted(set(by_name) - expected_names)
        raise DistributionError(
            f"publishing contract mismatch; missing={missing}, unexpected={unexpected}"
        )

    version_prefix = f"{OBJECT_PREFIX}/releases/{build_version}"
    plan = [
        _upload(path, f"{version_prefix}/{path.name}", immutable=True)
        for path in paths
    ]

    # The verified cohort record is also the single mutable pointer used by the website's manual
    # download redirects. Replacing one JSON object switches installer, DMG, and source together.
    plan.append(
        _upload(
            by_name["OWLTYPE-RELEASE-COHORT.json"],
            f"{OBJECT_PREFIX}/latest.json",
            immutable=False,
        )
    )

    # Current releases write only v3; v2 remains frozen for clients with the lost key.
    # The historical 2.0.1 bridge writes v2 first,
    # then commits the legacy feed last so 2.0.0 clients can cross once. Later releases never
    # touch the legacy feed, which remains pinned to the bridge forever.
    plan.append(
        _upload(by_name["appcast.xml"], feed_key, immutable=False)
    )
    if feed_mode == "bridge":
        plan.append(
            _upload(by_name["appcast.xml"], f"{OBJECT_PREFIX}/appcast.xml", immutable=False)
        )
    return plan


def publish(
    plan: Sequence[Upload],
    store: ObjectStore,
    verifier: PublicVerifier,
    *,
    source_tag: SourceTag | None = None,
    tagger: SourceTagger | None = None,
) -> list[str]:
    if (source_tag is None) != (tagger is None):
        raise DistributionError("source_tag and tagger must be provided together")
    keys = [item.key for item in plan]
    bridge = keys[-3:] == [
        f"{OBJECT_PREFIX}/latest.json",
        f"{OBJECT_PREFIX}/v2/appcast.xml",
        f"{OBJECT_PREFIX}/appcast.xml",
    ]
    feed_key = keys[-1] if keys and keys[-1] == "owltype/v3/appcast.xml" else "owltype/v2/appcast.xml"
    successor = keys[-2:] == [
        f"{OBJECT_PREFIX}/latest.json", feed_key,
    ] and f"{OBJECT_PREFIX}/appcast.xml" not in keys
    if feed_key == "owltype/v3/appcast.xml" and any(
        key in {"owltype/appcast.xml", "owltype/v2/appcast.xml"} for key in keys
    ):
        raise DistributionError("v3 releases must not overwrite earlier trust feeds")
    if not bridge and not successor:
        raise DistributionError("latest pointer and Sparkle feed commit order is invalid")

    events: list[str] = []
    immutable = [item for item in plan if item.immutable]
    by_name = {item.source.name: item for item in immutable}
    try:
        website_aliases = (
            ("Owltype.pkg", by_name["Owltype.pkg"]),
            ("Owltype-update.pkg", by_name["Owltype-update.pkg"]),
            (
                "Owltype.dmg",
                next(item for item in immutable if item.source.suffix == ".dmg"),
            ),
            (
                "source.tar.gz",
                next(
                    item
                    for item in immutable
                    if item.source.name.endswith("-source.tar.gz")
                ),
            ),
        )
    except (KeyError, StopIteration) as error:
        raise DistributionError("publish plan is missing a website download alias") from error
    if source_tag is not None and tagger is not None:
        tagger.inspect(source_tag, check_remote=True)
    for item in plan:
        existing = store.read(item.key)
        if item.immutable and existing is not None:
            existing_sha256 = hashlib.sha256(existing).hexdigest()
            if existing_sha256 != item.sha256:
                raise DistributionError(
                    f"immutable object already exists with different content: {item.key}"
                )
            events.append(f"REUSE {item.key}")
        else:
            store.put(
                item.source,
                item.key,
                content_type=item.content_type,
                cache_control=item.cache_control,
            )
            written = store.read(item.key)
            if written is None or hashlib.sha256(written).hexdigest() != item.sha256:
                raise DistributionError(f"readback mismatch: {item.key}")
            events.append(f"UPLOAD {item.key}")
    # Release assets are public on upload. latest.json (the website aliases) and the Sparkle
    # feed become public together in this one commit, after every asset is in place.
    store.commit(f"owltype: publish {plan[0].key.split('/')[-2]}")
    events.append("COMMIT")
    for item in plan:
        verifier.verify(item.url, item.sha256)
    for alias, source_item in website_aliases:
        verifier.verify(f"https://responsay.com/owltype/{alias}", source_item.sha256)
    appcast_sha256 = next(
        item.sha256 for item in plan if item.key == feed_key
    )
    client_feed_url = f"{PUBLIC_ORIGIN}/{feed_key}"
    verifier.verify(client_feed_url, appcast_sha256)
    events.append(f"VERIFY {client_feed_url}")
    if bridge:
        verifier.verify(LEGACY_CLIENT_FEED_URL, appcast_sha256)
        events.append(f"VERIFY {LEGACY_CLIENT_FEED_URL}")
    if source_tag is not None and tagger is not None:
        events.append(tagger.publish(source_tag))
    return events


def plan_rollback(target_build_version: str, store: ObjectStore) -> RollbackPlan:
    _validate_version(target_build_version, "build version")
    prefix = f"{OBJECT_PREFIX}/releases/{target_build_version}"
    cohort_key = f"{prefix}/OWLTYPE-RELEASE-COHORT.json"
    cohort_bytes = store.read(cohort_key)
    if cohort_bytes is None:
        raise DistributionError(f"target release cohort not found: {cohort_key}")
    try:
        cohort = json.loads(cohort_bytes.decode("utf-8"))
    except (UnicodeDecodeError, json.JSONDecodeError) as error:
        raise DistributionError(f"target release cohort is invalid JSON: {cohort_key}") from error
    if not isinstance(cohort, dict):
        raise DistributionError(f"target release cohort is not a JSON object: {cohort_key}")
    try:
        owl_bundle.validate_cohort_shape(cohort)
    except ValueError as error:
        raise DistributionError(f"target release cohort has invalid schema: {error}") from error
    if cohort.get("status") != "complete":
        raise DistributionError(f"target release cohort is not complete: {cohort_key}")
    if cohort.get("buildVersion") != target_build_version:
        raise DistributionError(
            f"target release cohort buildVersion {cohort.get('buildVersion')!r} "
            f"does not match requested {target_build_version!r}"
        )
    version = cohort["version"]
    _validate_version(version, "marketing version")
    feed_mode = cohort.get("sparkleFeedMode")
    if feed_mode not in {"bridge", "successor"}:
        raise DistributionError(f"target release cohort has invalid Sparkle feed mode: {feed_mode!r}")
    feed_key = sparkle_feed_key(version)
    if feed_mode == "bridge" and feed_key == "owltype/v3/appcast.xml":
        raise DistributionError("v3 trust recovery requires manual installation, not a legacy bridge")

    current_latest_bytes = store.read(f"{OBJECT_PREFIX}/latest.json")
    if current_latest_bytes is not None:
        try:
            current_latest = json.loads(current_latest_bytes.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError) as error:
            raise DistributionError("current owltype/latest.json is invalid JSON") from error
        if not isinstance(current_latest, dict) or not isinstance(current_latest.get("version"), str):
            raise DistributionError("current owltype/latest.json has no valid version")
        current_version = current_latest["version"]
        current_feed_key = sparkle_feed_key(current_version)
        if current_feed_key != feed_key:
            raise DistributionError(
                f"cross-trust-domain rollback forbidden: current {current_version} ({current_feed_key}) "
                f"cannot roll back to {version} ({feed_key})"
            )

    outputs = cohort.get("outputs")
    if not isinstance(outputs, dict):
        raise DistributionError("target release cohort has no outputs")
    expected_appcast_sha = _require_sha256(outputs.get("appcast"), "output appcast")
    expected_source_sha = _require_sha256(outputs.get("source-archive"), "output source-archive")

    appcast_key = f"{prefix}/appcast.xml"
    appcast_bytes = store.read(appcast_key)
    if appcast_bytes is None:
        raise DistributionError(f"target release appcast not found: {appcast_key}")
    if hashlib.sha256(appcast_bytes).hexdigest() != expected_appcast_sha:
        raise DistributionError(f"target release appcast SHA-256 mismatch: {appcast_key}")
    try:
        appcast_text = appcast_bytes.decode("utf-8")
    except UnicodeDecodeError as error:
        raise DistributionError(f"target release appcast is not valid UTF-8: {appcast_key}") from error
    expected_update_url = versioned_asset_url(target_build_version, "Owltype-update.pkg")
    if expected_update_url not in appcast_text:
        raise DistributionError(f"target appcast does not reference {expected_update_url}")

    artifacts = cohort["artifacts"]
    binary_specs = (
        ("Owltype.pkg", "Owltype.pkg", _require_sha256(artifacts.get("installer-pkg"), "artifact installer-pkg")),
        ("Owltype-update.pkg", "Owltype-update.pkg", _require_sha256(artifacts.get("update-pkg"), "artifact update-pkg")),
        ("Owltype.dmg", f"Owltype-{version}.dmg", _require_sha256(artifacts.get("dmg"), "artifact dmg")),
        ("source.tar.gz", f"Owltype-macOS-{version}-source.tar.gz", expected_source_sha),
    )
    for _, filename, expected_sha in binary_specs:
        key = f"{prefix}/{filename}"
        payload = store.read(key)
        if payload is None:
            raise DistributionError(f"target release binary not found: {key}")
        if hashlib.sha256(payload).hexdigest() != expected_sha:
            raise DistributionError(f"target release binary SHA-256 mismatch: {key}")

    return RollbackPlan(
        version=version,
        build_version=target_build_version,
        feed_key=feed_key,
        cohort_bytes=cohort_bytes,
        appcast_bytes=appcast_bytes,
        website_aliases=tuple((alias, sha) for alias, _, sha in binary_specs),
    )


def rollback(
    plan: RollbackPlan,
    store: ObjectStore,
    verifier: PublicVerifier,
) -> list[str]:
    _validate_version(plan.version, "marketing version")
    _validate_version(plan.build_version, "build version")
    expected_feed_key = sparkle_feed_key(plan.version)
    if expected_feed_key == "owltype/v3/appcast.xml" and plan.feed_key in {
        "owltype/appcast.xml",
        "owltype/v2/appcast.xml",
    }:
        raise DistributionError("v3 rollback must not overwrite earlier trust feeds")
    if plan.feed_key not in {"owltype/v2/appcast.xml", "owltype/v3/appcast.xml"}:
        raise DistributionError(f"rollback refuses to write unsupported Sparkle feed: {plan.feed_key}")
    if plan.feed_key != expected_feed_key:
        raise DistributionError(
            f"rollback feed key {plan.feed_key} does not match version {plan.version} ({expected_feed_key})"
        )
    if not plan.cohort_bytes or not plan.appcast_bytes:
        raise DistributionError("rollback plan contains empty pointer payload")
    if tuple(alias for alias, _ in plan.website_aliases) != _WEBSITE_ALIAS_NAMES:
        raise DistributionError("rollback plan has invalid website download aliases")
    for alias, digest in plan.website_aliases:
        _validate_hex(digest, 64, f"website alias {alias} sha256")

    pointer_writes = (
        (f"{OBJECT_PREFIX}/latest.json", "latest.json", plan.cohort_bytes, "application/json"),
        (plan.feed_key, "appcast.xml", plan.appcast_bytes, "application/xml; charset=utf-8"),
    )

    events: list[str] = []
    with tempfile.TemporaryDirectory(prefix="owl-rollback-") as directory:
        staging = Path(directory)
        for key, filename, payload, content_type in pointer_writes:
            temp_path = staging / filename
            temp_path.write_bytes(payload)
            expected_sha = hashlib.sha256(payload).hexdigest()
            store.put(
                temp_path,
                key,
                content_type=content_type,
                cache_control=STABLE_CACHE_CONTROL,
            )
            written = store.read(key)
            if written is None or hashlib.sha256(written).hexdigest() != expected_sha:
                raise DistributionError(f"readback mismatch: {key}")
            events.append(f"UPLOAD {key}")

    store.commit(f"owltype: rollback to {plan.build_version}")
    events.append("COMMIT")

    latest_url = f"{PUBLIC_ORIGIN}/{OBJECT_PREFIX}/latest.json"
    verifier.verify(latest_url, hashlib.sha256(plan.cohort_bytes).hexdigest())
    events.append(f"VERIFY {latest_url}")

    feed_url = f"{PUBLIC_ORIGIN}/{plan.feed_key}"
    verifier.verify(feed_url, hashlib.sha256(plan.appcast_bytes).hexdigest())
    events.append(f"VERIFY {feed_url}")

    for alias, digest in plan.website_aliases:
        alias_url = f"https://responsay.com/owltype/{alias}"
        verifier.verify(alias_url, digest)
        events.append(f"VERIFY {alias_url}")

    return events


class GitSourceTagger:
    def __init__(self, repo_root: Path, remote: str = "origin", git: str = "git") -> None:
        self.repo_root = Path(repo_root)
        self.remote = remote
        self.git = git

    def _run_git(self, *args: str, check: bool = True) -> subprocess.CompletedProcess[str]:
        try:
            result = subprocess.run(
                [self.git, "-C", str(self.repo_root), *args],
                capture_output=True,
                text=True,
                check=False,
            )
        except OSError as error:
            raise DistributionError(f"git command failed ({' '.join(args)}): {error}") from error
        if check and result.returncode != 0:
            detail = result.stderr.strip() or result.stdout.strip() or f"exit {result.returncode}"
            raise DistributionError(f"git {' '.join(args)} failed: {detail}")
        return result

    def _inspect_state(self, tag: SourceTag, *, check_remote: bool) -> tuple[bool, bool]:
        _validate_version(tag.name, "source tag")
        _validate_hex(tag.revision, 40, "source revision")
        _validate_hex(tag.cohort_id, 64, "cohort identity")

        commit_check = self._run_git(
            "rev-parse", "--verify", "--quiet", f"{tag.revision}^{{commit}}", check=False
        )
        if commit_check.returncode != 0 or commit_check.stdout.strip() != tag.revision:
            raise DistributionError(f"source revision does not exist as a commit: {tag.revision}")

        ref_name = f"refs/tags/{tag.name}"
        local_ref = self._run_git("rev-parse", "--verify", "--quiet", ref_name, check=False)
        local_matches = False
        local_type = ""
        if local_ref.returncode == 0:
            peeled = self._run_git(
                "rev-parse", "--verify", "--quiet", f"{ref_name}^{{commit}}", check=False
            )
            local_commit = peeled.stdout.strip() if peeled.returncode == 0 else ""
            if local_commit != tag.revision:
                raise DistributionError(
                    f"local tag {tag.name} points to {local_commit or 'non-commit'}, "
                    f"expected {tag.revision}"
                )
            local_type = self._run_git("cat-file", "-t", ref_name).stdout.strip()
            local_matches = True

        remote_matches = False
        if check_remote:
            ls_remote = self._run_git(
                "ls-remote", "--tags", self.remote, ref_name, f"{ref_name}^{{}}", check=False
            )
            if ls_remote.returncode != 0:
                detail = ls_remote.stderr.strip() or ls_remote.stdout.strip() or f"exit {ls_remote.returncode}"
                raise DistributionError(
                    f"failed to inspect remote {self.remote} for tag {tag.name}: {detail}"
                )
            remote_refs: dict[str, str] = {}
            for line in ls_remote.stdout.splitlines():
                if not line.strip():
                    continue
                sha, sep, ref = line.partition("\t")
                if not sep:
                    parts = line.split()
                    if len(parts) != 2:
                        raise DistributionError(
                            f"unexpected git ls-remote output for tag {tag.name}: {line!r}"
                        )
                    sha, ref = parts
                remote_refs[ref] = sha
            remote_commit = remote_refs.get(f"{ref_name}^{{}}") or remote_refs.get(ref_name)
            if remote_commit is not None:
                if remote_commit != tag.revision:
                    raise DistributionError(
                        f"remote tag {tag.name} on {self.remote} points to {remote_commit}, "
                        f"expected {tag.revision}"
                    )
                remote_matches = True

        if local_matches and local_type != "tag" and not remote_matches:
            raise DistributionError(
                f"local tag {tag.name} is a lightweight tag ({local_type}), not an annotated tag; "
                f"remove it with `git tag -d {tag.name}` before publishing"
            )

        return local_matches, remote_matches

    def inspect(self, tag: SourceTag, *, check_remote: bool = True) -> str:
        local_matches, remote_matches = self._inspect_state(tag, check_remote=check_remote)
        if not check_remote:
            return "reuse" if local_matches else "create"
        if not local_matches:
            return "create"
        return "reuse" if remote_matches else "push"

    def publish(self, tag: SourceTag) -> str:
        local_matches, remote_matches = self._inspect_state(tag, check_remote=True)
        if local_matches and remote_matches:
            return f"REUSE_TAG {tag.name}"
        if not local_matches:
            self._run_git(
                "tag",
                "-a",
                tag.name,
                "-m",
                f"Owltype {tag.name}; published cohort {tag.cohort_id}",
                tag.revision,
            )
            if not remote_matches:
                self._run_git("push", self.remote, f"refs/tags/{tag.name}")
            return f"TAG {tag.name} {tag.revision}"
        self._run_git("push", self.remote, f"refs/tags/{tag.name}")
        return f"PUSH_TAG {tag.name} {tag.revision}"


class GitHubDownloadsStore:
    """Binaries are Release assets of the public downloads repository; every other
    object is a file under its site/ directory, which Cloudflare Pages serves at
    PUBLIC_ORIGIN. site/_redirects maps each binary URL to its asset."""

    def __init__(
        self,
        tag: str | None = None,
        repository: str = DOWNLOADS_REPOSITORY,
        gh: str = "gh",
    ) -> None:
        if shutil.which(gh) is None:
            raise DistributionError("gh is required and must be logged in to GitHub")
        self.gh, self.repository, self.tag = gh, repository, tag
        self._workdir = tempfile.TemporaryDirectory(prefix="owl-downloads-")
        self.checkout = Path(self._workdir.name) / "downloads"
        subprocess.run([gh, "repo", "clone", repository, str(self.checkout), "--", "--depth", "1"], check=True)
        self.site = self.checkout / "site"
        self.redirects_path = self.site / "_redirects"
        self.redirects: dict[str, str] = {}
        for line in self.redirects_path.read_text(encoding="utf-8").splitlines():
            if line.strip() and not line.startswith("#"):
                path, target, *_ = line.split()
                self.redirects[path] = target
        self.assets: set[str] | None = None

    def _asset_url(self, name: str) -> str:
        if self.tag is None:
            raise DistributionError("rollback store cannot upload binaries")
        return f"https://github.com/{self.repository}/releases/download/{self.tag}/{quote(name)}"

    def _release_assets(self) -> set[str]:
        if self.tag is None:
            raise DistributionError("rollback store cannot upload binaries")
        if self.assets is None:
            result = subprocess.run([self.gh, "release", "view", self.tag, "-R", self.repository,
                                     "--json", "assets", "-q", ".assets[].name"],
                                    capture_output=True, text=True, check=False)
            if result.returncode != 0:
                subprocess.run([self.gh, "release", "create", self.tag, "-R", self.repository,
                                "--title", self.tag, "--notes", f"Owltype {self.tag.removeprefix('owltype-')}",
                                "--latest=false"], check=True, stdout=subprocess.DEVNULL)
                self.assets = set()
            else:
                self.assets = set(result.stdout.split())
        return self.assets

    def read(self, key: str) -> bytes | None:
        if not key.endswith(_BINARY_SUFFIXES):
            path = self.site / key
            return path.read_bytes() if path.is_file() else None
        target = self.redirects.get(f"/{key}")
        if target is None:
            return None
        try:
            with urllib.request.urlopen(target, timeout=120) as response:
                return response.read()
        except urllib.error.HTTPError as error:
            if error.code == 404:
                return None
            raise DistributionError(
                f"failed to read {key} from {target}: HTTP {error.code}"
            ) from error
        except (urllib.error.URLError, OSError) as error:
            raise DistributionError(f"failed to read {key} from {target}: {error}") from error

    def put(self, source: Path, key: str, *, content_type: str, cache_control: str) -> None:
        if not key.endswith(_BINARY_SUFFIXES):
            path = self.site / key
            path.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(source, path)
            return
        if self.tag is None:
            raise DistributionError("rollback store cannot upload binaries")
        if source.name not in self._release_assets():
            subprocess.run([self.gh, "release", "upload", self.tag, "-R", self.repository, str(source)], check=True)
            assert self.assets is not None
            self.assets.add(source.name)
        self.redirects[f"/{key}"] = self._asset_url(source.name)
        self.redirects_path.write_text(
            "".join(f"{path} {target} 302\n" for path, target in self.redirects.items()), encoding="utf-8")

    def commit(self, message: str) -> None:
        git = ["git", "-C", str(self.checkout)]
        subprocess.run([*git, "add", "-A", "site"], check=True)
        if subprocess.run([*git, "diff", "--cached", "--quiet"], check=False).returncode == 0:
            return
        subprocess.run([*git, "commit", "-q", "-m", message], check=True)
        subprocess.run([*git, "push", "-q", "origin", "HEAD"], check=True)


class HTTPPublicVerifier:
    def verify(self, url: str, sha256: str) -> None:
        verified_url = f"{url}?owl-verify={sha256}"
        last_error: Exception | None = None
        for delay in (0, 5, 10, 20, 30, 60, 60):
            if delay:
                time.sleep(delay)
            digest = hashlib.sha256()
            try:
                request = urllib.request.Request(
                    verified_url,
                    headers={"Cache-Control": "no-cache", "User-Agent": "OwlReleaseVerifier/1"},
                )
                with urllib.request.urlopen(request, timeout=30) as response:
                    if response.status != 200:
                        raise DistributionError(f"public URL returned HTTP {response.status}: {url}")
                    for chunk in iter(lambda: response.read(1024 * 1024), b""):
                        digest.update(chunk)
                if digest.hexdigest() == sha256:
                    return
                last_error = DistributionError(f"public readback hash mismatch: {url}")
            except (OSError, urllib.error.URLError, DistributionError) as error:
                last_error = error
        raise DistributionError(f"public readback failed for {url}: {last_error}")


def _load_verified_cohort(repo_root: Path, output_root: Path) -> VerifiedCohort:
    state = repo_root / "scripts/release-cohort-state.py"
    gate = repo_root / "scripts/check-published-release.sh"
    subprocess.run(
        [
            sys.executable,
            str(state),
            "require-publish-authorization",
            str(output_root),
        ],
        check=True,
    )
    result = subprocess.run(
        ["bash", str(gate), "--print0", str(output_root)],
        stdout=subprocess.PIPE,
        check=True,
    )
    assets = [Path(value.decode()) for value in result.stdout.split(b"\0") if value]

    cohort_path = output_root / "release/OWLTYPE-RELEASE-COHORT.json"
    with cohort_path.open(encoding="utf-8") as handle:
        cohort = json.load(handle)
    version = str(cohort["version"])
    build_version = str(cohort["buildVersion"])
    feed_mode = str(cohort.get("sparkleFeedMode", ""))
    revision = str(cohort.get("revision", ""))
    cohort_id = str(cohort.get("cohortId", ""))
    if feed_mode not in {"bridge", "successor"}:
        raise DistributionError("verified cohort has no valid Sparkle feed mode")
    _validate_hex(revision, 40, "cohort revision")
    _validate_hex(cohort_id, 64, "cohort identity")

    appcast = next((path for path in assets if path.name == "appcast.xml"), None)
    expected_url = versioned_asset_url(build_version, "Owltype-update.pkg")
    if appcast is None or expected_url not in appcast.read_text(encoding="utf-8"):
        raise DistributionError(f"verified appcast does not reference {expected_url}")
    return VerifiedCohort(
        assets=assets,
        version=version,
        build_version=build_version,
        feed_mode=feed_mode,
        revision=revision,
        cohort_id=cohort_id,
    )


def main(argv: Sequence[str] | None = None) -> int:
    if argv is None:
        argv = sys.argv[1:]
    if argv and argv[0] == "asset-url":
        if len(argv) != 3:
            raise DistributionError("usage: owl_distribution.py asset-url BUILD_VERSION FILENAME")
        print(versioned_asset_url(argv[1], argv[2]))
        return 0

    parser = argparse.ArgumentParser(
        description="Publish or roll back verified Owltype releases on responsay.com"
    )
    parser.add_argument("--dry-run", action="store_true")
    parser.add_argument("--publish", action="store_true")
    parser.add_argument("--rollback", action="store_true")
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--output-root", type=Path)
    parser.add_argument("--to", dest="target_build_version", metavar="BUILD_VERSION")
    args = parser.parse_args(argv)

    if args.rollback:
        if args.publish:
            raise DistributionError("--rollback cannot be combined with --publish")
        if args.output_root is not None:
            raise DistributionError("--rollback does not accept --output-root; use --to BUILD_VERSION")
        if not args.target_build_version:
            raise DistributionError("--rollback requires --to BUILD_VERSION")
        if args.dry_run and args.apply:
            raise DistributionError("--rollback requires exactly one of --dry-run or --apply, not both")
        if not args.dry_run and not args.apply:
            raise DistributionError("--rollback requires --dry-run or --apply")

        store = GitHubDownloadsStore()
        plan = plan_rollback(args.target_build_version, store)
        if args.dry_run:
            latest_sha = hashlib.sha256(plan.cohort_bytes).hexdigest()
            appcast_sha = hashlib.sha256(plan.appcast_bytes).hexdigest()
            print(
                f"WOULD_ROLLBACK {OBJECT_PREFIX}/latest.json -> "
                f"{PUBLIC_ORIGIN}/{OBJECT_PREFIX}/latest.json (sha256={latest_sha})"
            )
            print(
                f"WOULD_ROLLBACK {plan.feed_key} -> "
                f"{PUBLIC_ORIGIN}/{plan.feed_key} (sha256={appcast_sha})"
            )
            print(
                f"PASS: Owltype {plan.version} (build {plan.build_version}) rollback plan verified; "
                "no remote state changed"
            )
            return 0

        events = rollback(plan, store, HTTPPublicVerifier())
        for event in events:
            print(event)
        print(
            f"PASS: Owltype {plan.version} (build {plan.build_version}) rollback committed and verified"
        )
        print(
            f"NEXT: install on this Mac with: bash scripts/install-release.sh --version {plan.build_version}"
        )
        return 0

    if args.apply:
        raise DistributionError(
            "--apply is only valid with --rollback; use --dry-run or --publish with --output-root"
        )
    if args.target_build_version is not None:
        raise DistributionError("--to is only valid with --rollback")
    if args.dry_run and args.publish:
        raise DistributionError("--dry-run and --publish are mutually exclusive")
    if not args.dry_run and not args.publish:
        raise DistributionError("choose --dry-run, --publish, or --rollback (--dry-run | --apply)")
    if args.output_root is None:
        raise DistributionError("--output-root is required with --dry-run or --publish")

    repo_root = Path(__file__).resolve().parent.parent
    output_root = args.output_root.expanduser().resolve()
    cohort = _load_verified_cohort(repo_root, output_root)
    plan = build_publish_plan(
        cohort.assets,
        version=cohort.version,
        build_version=cohort.build_version,
        feed_mode=cohort.feed_mode,
    )
    source_tag = SourceTag(
        name=cohort.version,
        revision=cohort.revision,
        cohort_id=cohort.cohort_id,
    )
    tagger = GitSourceTagger(repo_root)

    if args.dry_run:
        tag_action = tagger.inspect(source_tag, check_remote=False)
        for item in plan:
            mode_label = "IMMUTABLE" if item.immutable else "STABLE"
            print(f"WOULD_UPLOAD {mode_label} {item.source} -> {item.url}")
        tag_verb = "WOULD_REUSE_TAG" if tag_action == "reuse" else "WOULD_TAG"
        print(f"{tag_verb} {source_tag.name} -> {source_tag.revision} (cohort {source_tag.cohort_id})")
        print("PASS: complete responsay.com publication order rendered; no remote state changed")
        return 0

    events = publish(
        plan,
        GitHubDownloadsStore(f"owltype-{cohort.build_version}"),
        HTTPPublicVerifier(),
        source_tag=source_tag,
        tagger=tagger,
    )
    for event in events:
        print(event)
    print(
        f"PASS: Owltype {cohort.version} (build {cohort.build_version}) published; "
        f"Sparkle feed mode {cohort.feed_mode} committed successfully"
    )
    print(
        f"NEXT: install on this Mac with: bash scripts/install-release.sh --version {cohort.build_version}"
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (DistributionError, subprocess.CalledProcessError) as error:
        print(f"ERROR: {error}", file=sys.stderr)
        raise SystemExit(1) from error
