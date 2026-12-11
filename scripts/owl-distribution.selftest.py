#!/usr/bin/env python3

from __future__ import annotations

import hashlib
import io
import json
import subprocess
import tempfile
import unittest
from contextlib import redirect_stdout
from dataclasses import replace
from pathlib import Path
from unittest.mock import patch

import owl_bundle
from owl_distribution import (
    IMMUTABLE_CACHE_CONTROL,
    LEGACY_CLIENT_FEED_URL,
    PUBLIC_ORIGIN,
    STABLE_CACHE_CONTROL,
    SUCCESSOR_CLIENT_FEED_URL,
    DistributionError,
    GitHubDownloadsStore,
    GitSourceTagger,
    RollbackPlan,
    SourceTag,
    VerifiedCohort,
    build_publish_plan,
    main,
    plan_rollback,
    publish,
    rollback,
    versioned_asset_url,
)


class FakeObjectStore:
    def __init__(self, existing: dict[str, bytes] | None = None) -> None:
        self.objects = dict(existing or {})
        self.puts: list[str] = []
        self.put_meta: list[tuple[str, str, str]] = []
        self.commits: list[tuple[str, list[str]]] = []

    def read(self, key: str) -> bytes | None:
        return self.objects.get(key)

    def put(
        self,
        source: Path,
        key: str,
        *,
        content_type: str,
        cache_control: str,
    ) -> None:
        self.objects[key] = source.read_bytes()
        self.puts.append(key)
        self.put_meta.append((key, content_type, cache_control))

    def commit(self, message: str) -> None:
        self.commits.append((message, list(self.puts)))


class FakePublicVerifier:
    def __init__(self, store: FakeObjectStore | None = None) -> None:
        self.store = store
        self.verified: list[tuple[str, str]] = []
        self.alias_latest_states: list[bool] = []

    def verify(self, url: str, sha256: str) -> None:
        if url.startswith("https://responsay.com/owltype/") and not url.endswith(
            "appcast.xml"
        ):
            self.alias_latest_states.append(
                self.store is not None and "owltype/latest.json" in self.store.objects
            )
        self.verified.append((url, sha256))


def fixture_assets(root: Path, version: str) -> list[Path]:
    names = [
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
    ]
    assets = []
    for index, name in enumerate(names):
        path = root / name
        path.write_bytes(f"fixture-{index}-{name}\n".encode())
        assets.append(path)
    return assets


class DistributionPlanTests(unittest.TestCase):
    def test_versioned_update_url_uses_responsay_download_host(self) -> None:
        self.assertEqual(
            versioned_asset_url("162", "Owltype-update.pkg"),
            "https://downloads.responsay.com/owltype/releases/162/Owltype-update.pkg",
        )

    def test_versioned_update_url_rejects_path_segments(self) -> None:
        with self.assertRaises(DistributionError):
            versioned_asset_url("1.6.2", "../Owltype-update.pkg")
        with self.assertRaises(DistributionError):
            versioned_asset_url("1..6", "Owltype-update.pkg")

    def test_bridge_plan_commits_successor_feed_then_legacy_feed_last(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            assets = fixture_assets(Path(directory), "1.6.2")
            plan = build_publish_plan(
                assets,
                version="1.6.2",
                build_version="162",
                feed_mode="bridge",
            )

        versioned = plan[:10]
        self.assertEqual(len(versioned), 10)
        self.assertTrue(all(item.immutable for item in versioned))
        self.assertTrue(
            all(item.cache_control == IMMUTABLE_CACHE_CONTROL for item in versioned)
        )
        self.assertEqual(
            versioned[1].url,
            "https://downloads.responsay.com/owltype/releases/162/Owltype-update.pkg",
        )
        self.assertEqual(plan[-3].key, "owltype/latest.json")
        self.assertEqual(plan[-2].key, "owltype/v2/appcast.xml")
        self.assertEqual(plan[-1].key, "owltype/appcast.xml")
        self.assertEqual(plan[-1].cache_control, STABLE_CACHE_CONTROL)
        self.assertFalse(plan[-1].immutable)
        self.assertEqual(plan[-1].source.name, "appcast.xml")
        self.assertNotIn("owltype/latest/Owltype-update.pkg", [item.key for item in plan])

    def test_successor_plan_never_writes_the_legacy_feed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            assets = fixture_assets(Path(directory), "2.0.2")
            plan = build_publish_plan(
                assets,
                version="2.0.2",
                build_version="2.0.2",
                feed_mode="successor",
            )
        self.assertEqual(plan[-2].key, "owltype/latest.json")
        self.assertEqual(plan[-1].key, "owltype/v2/appcast.xml")
        self.assertNotIn("owltype/appcast.xml", [item.key for item in plan])

    def test_recovery_release_keeps_both_old_feeds_frozen(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            assets = fixture_assets(Path(directory), "2.0.10")
            plan = build_publish_plan(assets, version="2.0.10", build_version="2.0.10", feed_mode="successor")
            self.assertEqual(plan[-1].key, "owltype/v3/appcast.xml")
            frozen = {"owltype/appcast.xml": b"old bridge", "owltype/v2/appcast.xml": b"2.0.9 signed feed"}
            store = FakeObjectStore(frozen)
            verifier = FakePublicVerifier(store)
            publish(plan, store, verifier)
            for key, value in frozen.items():
                self.assertEqual(store.objects[key], value)
                self.assertNotIn(key, store.puts)
            self.assertEqual(verifier.verified[-1][0], "https://downloads.responsay.com/owltype/v3/appcast.xml")
            self.assertEqual(verifier.alias_latest_states, [True] * 4)
            with self.assertRaisesRegex(DistributionError, "manual installation"):
                build_publish_plan(assets, version="2.0.10", build_version="2.0.10", feed_mode="bridge")
            historical = build_publish_plan(assets, version="2.0.10", build_version="2.0.10", feed_mode="successor")
            historical.insert(10, replace(plan[-1], key="owltype/v2/appcast.xml"))
            with self.assertRaisesRegex(DistributionError, "earlier trust feeds"):
                publish(historical, store, verifier)

    def test_plan_rejects_incomplete_corresponding_source_contract(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            assets = fixture_assets(Path(directory), "1.6.2")
            assets = [path for path in assets if not path.name.endswith("-source.tar.gz")]
            with self.assertRaisesRegex(DistributionError, "publishing contract"):
                build_publish_plan(
                    assets, version="1.6.2", build_version="162", feed_mode="bridge"
                )


class PublisherTests(unittest.TestCase):
    def test_store_requires_gh(self) -> None:
        with patch("owl_distribution.shutil.which", return_value=None):
            with self.assertRaisesRegex(DistributionError, "gh is required"):
                GitHubDownloadsStore("owltype-2.0.15")

    def test_store_uploads_binaries_as_release_assets_and_stages_the_rest(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            dmg = root / "Owltype-2.0.15.dmg"
            dmg.write_bytes(b"signed-dmg-bytes")
            notes = root / "OWLTYPE-RELEASE-COHORT.json"
            notes.write_text("{}\n")
            calls: list[list[str]] = []

            def fake_run(command, **kwargs):
                import subprocess
                calls.append(list(command))
                if command[1:3] == ["repo", "clone"]:
                    (Path(command[4]) / "site").mkdir(parents=True)
                    (Path(command[4]) / "site/_redirects").write_text("")
                if command[1:3] == ["release", "view"]:
                    return subprocess.CompletedProcess(command, 1, "", "release not found")
                return subprocess.CompletedProcess(command, 0, "", "")

            with (
                patch("owl_distribution.shutil.which", return_value="/fixture/gh"),
                patch("owl_distribution.tempfile.TemporaryDirectory") as temporary,
                patch("owl_distribution.subprocess.run", side_effect=fake_run),
            ):
                temporary.return_value.name = str(root / "work")
                store = GitHubDownloadsStore("owltype-2.0.15")
                store.put(dmg, "owltype/releases/2.0.15/Owltype-2.0.15.dmg",
                          content_type="x", cache_control=IMMUTABLE_CACHE_CONTROL)
                store.put(notes, "owltype/latest.json", content_type="x", cache_control=STABLE_CACHE_CONTROL)
                self.assertEqual(store.read("owltype/latest.json"), b"{}\n")

            self.assertEqual([c[1:3] for c in calls if c[0] == "/fixture/gh" or c[0] == "gh"][-2:],
                             [["release", "create"], ["release", "upload"]])
            self.assertEqual(
                (root / "work/downloads/site/_redirects").read_text(),
                "/owltype/releases/2.0.15/Owltype-2.0.15.dmg https://github.com/semantic-craft/downloads"
                "/releases/download/owltype-2.0.15/Owltype-2.0.15.dmg 302\n",
            )

    def test_publish_is_idempotent_for_matching_immutable_objects_and_feed_is_last(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            assets = fixture_assets(Path(directory), "1.6.2")
            plan = build_publish_plan(
                assets,
                version="1.6.2",
                build_version="162",
                feed_mode="bridge",
            )
            first = plan[0]
            store = FakeObjectStore({first.key: first.source.read_bytes()})
            verifier = FakePublicVerifier(store)
            events = publish(plan, store, verifier)

        self.assertEqual(events[0], f"REUSE {first.key}")
        self.assertNotIn(first.key, store.puts)
        self.assertEqual(store.puts[-1], "owltype/appcast.xml")
        self.assertEqual(len(store.commits), 1)
        self.assertEqual(store.commits[0][1], store.puts)
        self.assertEqual(len(verifier.verified), len(plan) + 6)
        manual_urls = [
            url
            for url, _ in verifier.verified
            if url.startswith("https://responsay.com/owltype/")
            and not url.endswith("appcast.xml")
        ]
        self.assertEqual(
            manual_urls,
            [
                "https://responsay.com/owltype/Owltype.pkg",
                "https://responsay.com/owltype/Owltype-update.pkg",
                "https://responsay.com/owltype/Owltype.dmg",
                "https://responsay.com/owltype/source.tar.gz",
            ],
        )
        self.assertEqual(verifier.alias_latest_states, [True, True, True, True])
        self.assertEqual(verifier.verified[-2][0], SUCCESSOR_CLIENT_FEED_URL)
        self.assertEqual(verifier.verified[-1][0], LEGACY_CLIENT_FEED_URL)

    def test_website_aliases_do_not_confuse_installer_with_update_package(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            assets = fixture_assets(Path(directory), "1.6.3")
            assets.sort(key=lambda path: path.name != "Owltype-update.pkg")
            plan = build_publish_plan(
                assets,
                version="1.6.3",
                build_version="1.6.3",
                feed_mode="bridge",
            )
            verifier = FakePublicVerifier()
            publish(plan, FakeObjectStore(), verifier)

        installer = next(item for item in plan if item.source.name == "Owltype.pkg")
        update = next(item for item in plan if item.source.name == "Owltype-update.pkg")
        verified = dict(verifier.verified)
        self.assertNotEqual(installer.sha256, update.sha256)
        self.assertEqual(
            verified["https://responsay.com/owltype/Owltype.pkg"], installer.sha256
        )
        self.assertEqual(
            verified["https://responsay.com/owltype/Owltype-update.pkg"], update.sha256
        )

    def test_publish_rejects_replacement_of_immutable_versioned_object(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            assets = fixture_assets(Path(directory), "1.6.2")
            plan = build_publish_plan(
                assets,
                version="1.6.2",
                build_version="162",
                feed_mode="bridge",
            )
            expected = hashlib.sha256(plan[0].source.read_bytes()).hexdigest()
            store = FakeObjectStore({plan[0].key: b"different release"})
            with self.assertRaisesRegex(DistributionError, "immutable object"):
                publish(plan, store, FakePublicVerifier())

        self.assertEqual(plan[0].sha256, expected)


class RecordingSourceTagger:
    def __init__(
        self,
        *,
        inspect_result: str = "create",
        inspect_error: Exception | None = None,
        publish_result: str | None = None,
    ) -> None:
        self.inspect_result = inspect_result
        self.inspect_error = inspect_error
        self.publish_result = publish_result
        self.calls: list[tuple[str, SourceTag, bool | None]] = []

    def inspect(self, tag: SourceTag, *, check_remote: bool = True) -> str:
        self.calls.append(("inspect", tag, check_remote))
        if self.inspect_error is not None:
            raise self.inspect_error
        return self.inspect_result

    def publish(self, tag: SourceTag) -> str:
        self.calls.append(("publish", tag, None))
        return self.publish_result or f"TAG {tag.name} {tag.revision}"


def init_temp_git_repos(root: Path) -> tuple[Path, Path, str, str]:
    root.mkdir(parents=True, exist_ok=True)
    remote = root / "remote.git"
    local = root / "local"
    subprocess.run(["git", "init", "--bare", "-q", str(remote)], check=True)
    subprocess.run(["git", "init", "-q", str(local)], check=True)
    for key, value in (
        ("user.name", "Owl Distribution Test"),
        ("user.email", "owl-distribution-test@example.invalid"),
        ("tag.gpgSign", "false"),
        ("commit.gpgSign", "false"),
    ):
        subprocess.run(["git", "-C", str(local), "config", key, value], check=True)
    subprocess.run(["git", "-C", str(local), "remote", "add", "origin", str(remote)], check=True)

    (local / "file.txt").write_text("v1\n", encoding="utf-8")
    subprocess.run(["git", "-C", str(local), "add", "file.txt"], check=True)
    subprocess.run(["git", "-C", str(local), "commit", "-qm", "first"], check=True)
    rev1 = subprocess.check_output(
        ["git", "-C", str(local), "rev-parse", "HEAD"], text=True
    ).strip()

    (local / "file.txt").write_text("v2\n", encoding="utf-8")
    subprocess.run(["git", "-C", str(local), "add", "file.txt"], check=True)
    subprocess.run(["git", "-C", str(local), "commit", "-qm", "second"], check=True)
    rev2 = subprocess.check_output(
        ["git", "-C", str(local), "rev-parse", "HEAD"], text=True
    ).strip()
    subprocess.run(["git", "-C", str(local), "push", "-q", "origin", "HEAD"], check=True)
    return local, remote, rev1, rev2


def make_release_objects(
    version: str,
    build_version: str,
    *,
    feed_mode: str = "successor",
    status: str = "complete",
) -> tuple[dict[str, bytes], dict[str, str]]:
    prefix = f"owltype/releases/{build_version}"
    installer_bytes = f"installer-pkg-{build_version}\n".encode()
    update_bytes = f"update-pkg-{build_version}\n".encode()
    dmg_bytes = f"dmg-{version}-{build_version}\n".encode()
    source_bytes = f"source-archive-{version}-{build_version}\n".encode()
    update_url = versioned_asset_url(build_version, "Owltype-update.pkg")
    appcast_bytes = (
        f'<?xml version="1.0" encoding="utf-8"?>'
        f'<rss version="2.0"><channel><item>'
        f'<enclosure url="{update_url}" />'
        f"</item></channel></rss>\n"
    ).encode("utf-8")

    digests = {
        "installer-pkg": hashlib.sha256(installer_bytes).hexdigest(),
        "update-pkg": hashlib.sha256(update_bytes).hexdigest(),
        "dmg": hashlib.sha256(dmg_bytes).hexdigest(),
        "source-archive": hashlib.sha256(source_bytes).hexdigest(),
        "appcast": hashlib.sha256(appcast_bytes).hexdigest(),
    }
    artifact_state = "stapled" if status == "complete" else "built"
    cohort = {
        "schemaVersion": owl_bundle.COHORT_SCHEMA_VERSION,
        "status": status,
        "version": version,
        "buildVersion": build_version,
        "revision": "a" * 40,
        "cohortId": "b" * 64,
        "sourceSha256": "c" * 64,
        "seedSha256": "d" * 64,
        "submodules": {"Sparkle": "e" * 40},
        "sparkleFeedMode": feed_mode,
        "artifacts": {
            "app": {"state": artifact_state, "sha256": "1" * 64},
            "installer-pkg": {"state": artifact_state, "sha256": digests["installer-pkg"]},
            "update-pkg": {"state": artifact_state, "sha256": digests["update-pkg"]},
            "dmg": {"state": artifact_state, "sha256": digests["dmg"]},
        },
        "outputs": {
            "appcast": {"sha256": digests["appcast"]},
            "source-archive": {"sha256": digests["source-archive"]},
        },
    }
    cohort_bytes = (json.dumps(cohort, indent=2, sort_keys=True) + "\n").encode("utf-8")
    objects = {
        f"{prefix}/OWLTYPE-RELEASE-COHORT.json": cohort_bytes,
        f"{prefix}/appcast.xml": appcast_bytes,
        f"{prefix}/Owltype.pkg": installer_bytes,
        f"{prefix}/Owltype-update.pkg": update_bytes,
        f"{prefix}/Owltype-{version}.dmg": dmg_bytes,
        f"{prefix}/Owltype-macOS-{version}-source.tar.gz": source_bytes,
    }
    return objects, digests


class SourceTaggerTests(unittest.TestCase):
    def test_create_push_and_idempotent_reuse_against_real_bare_remote(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            local, remote, rev1, _ = init_temp_git_repos(Path(directory))
            cohort_id = "f" * 64
            tag = SourceTag(name="2.5.12", revision=rev1, cohort_id=cohort_id)
            tagger = GitSourceTagger(local)

            self.assertEqual(tagger.inspect(tag, check_remote=False), "create")
            self.assertEqual(tagger.inspect(tag, check_remote=True), "create")
            self.assertEqual(tagger.publish(tag), f"TAG 2.5.12 {rev1}")

            tag_type = subprocess.check_output(
                ["git", "-C", str(local), "cat-file", "-t", "refs/tags/2.5.12"], text=True
            ).strip()
            self.assertEqual(tag_type, "tag")
            tag_msg = subprocess.check_output(
                ["git", "-C", str(local), "tag", "-l", "--format=%(contents)", "2.5.12"],
                text=True,
            ).strip()
            self.assertEqual(tag_msg, f"Owltype 2.5.12; published cohort {cohort_id}")
            remote_peeled = subprocess.check_output(
                ["git", "-C", str(remote), "rev-parse", "refs/tags/2.5.12^{commit}"], text=True
            ).strip()
            self.assertEqual(remote_peeled, rev1)

            self.assertEqual(tagger.inspect(tag, check_remote=True), "reuse")
            self.assertEqual(tagger.inspect(tag, check_remote=False), "reuse")
            self.assertEqual(tagger.publish(tag), "REUSE_TAG 2.5.12")

    def test_local_tag_exists_remote_missing_pushes_tag(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            local, remote, rev1, _ = init_temp_git_repos(Path(directory))
            tag = SourceTag(name="2.5.12", revision=rev1, cohort_id="a" * 64)
            subprocess.run(
                ["git", "-C", str(local), "tag", "-a", "2.5.12", "-m", "preexisting", rev1],
                check=True,
            )
            tagger = GitSourceTagger(local)

            self.assertEqual(tagger.inspect(tag, check_remote=False), "reuse")
            self.assertEqual(tagger.inspect(tag, check_remote=True), "push")
            self.assertEqual(tagger.publish(tag), f"PUSH_TAG 2.5.12 {rev1}")
            remote_peeled = subprocess.check_output(
                ["git", "-C", str(remote), "rev-parse", "refs/tags/2.5.12^{commit}"], text=True
            ).strip()
            self.assertEqual(remote_peeled, rev1)
            self.assertEqual(tagger.publish(tag), "REUSE_TAG 2.5.12")

    def test_local_missing_remote_matches_creates_local_without_overwriting_remote(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            local, remote, rev1, _ = init_temp_git_repos(Path(directory))
            tag = SourceTag(name="2.5.12", revision=rev1, cohort_id="c" * 64)
            subprocess.run(
                ["git", "-C", str(local), "tag", "-a", "2.5.12", "-m", "remote-first", rev1],
                check=True,
            )
            subprocess.run(["git", "-C", str(local), "push", "-q", "origin", "refs/tags/2.5.12"], check=True)
            remote_tag_oid = subprocess.check_output(
                ["git", "-C", str(remote), "rev-parse", "refs/tags/2.5.12"], text=True
            ).strip()
            subprocess.run(["git", "-C", str(local), "tag", "-d", "2.5.12"], check=True, stdout=subprocess.DEVNULL)

            tagger = GitSourceTagger(local)
            self.assertEqual(tagger.inspect(tag, check_remote=True), "create")
            self.assertEqual(tagger.publish(tag), f"TAG 2.5.12 {rev1}")
            local_peeled = subprocess.check_output(
                ["git", "-C", str(local), "rev-parse", "refs/tags/2.5.12^{commit}"], text=True
            ).strip()
            self.assertEqual(local_peeled, rev1)
            self.assertEqual(
                subprocess.check_output(
                    ["git", "-C", str(remote), "rev-parse", "refs/tags/2.5.12"], text=True
                ).strip(),
                remote_tag_oid,
            )
            self.assertEqual(tagger.publish(tag), "REUSE_TAG 2.5.12")

    def test_remote_lightweight_tag_matching_and_conflicting(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            local, _, rev1, rev2 = init_temp_git_repos(Path(directory))
            tagger = GitSourceTagger(local)
            matching = SourceTag(name="2.5.12", revision=rev1, cohort_id="d" * 64)
            conflicting = SourceTag(name="2.5.12", revision=rev2, cohort_id="d" * 64)

            subprocess.run(["git", "-C", str(local), "tag", "2.5.12", rev1], check=True)
            with self.assertRaisesRegex(DistributionError, "lightweight tag.*git tag -d 2.5.12"):
                tagger.inspect(matching, check_remote=False)
            with self.assertRaisesRegex(DistributionError, "lightweight tag.*git tag -d 2.5.12"):
                tagger.inspect(matching, check_remote=True)
            with self.assertRaisesRegex(DistributionError, "lightweight tag.*git tag -d 2.5.12"):
                tagger.publish(matching)

            subprocess.run(["git", "-C", str(local), "push", "-q", "origin", "refs/tags/2.5.12"], check=True)
            self.assertEqual(tagger.inspect(matching, check_remote=True), "reuse")
            subprocess.run(["git", "-C", str(local), "tag", "-d", "2.5.12"], check=True, stdout=subprocess.DEVNULL)

            self.assertEqual(tagger.inspect(matching, check_remote=True), "create")
            with self.assertRaisesRegex(DistributionError, f"remote tag 2.5.12.*{rev1}.*{rev2}"):
                tagger.inspect(conflicting, check_remote=True)

    def test_tag_conflicts_and_input_validation_fail_closed(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            local, _, rev1, rev2 = init_temp_git_repos(Path(directory))
            tagger = GitSourceTagger(local)

            with self.assertRaisesRegex(DistributionError, "source tag"):
                tagger.inspect(SourceTag(name="v2.5.12", revision=rev1, cohort_id="a" * 64))
            with self.assertRaisesRegex(DistributionError, "source revision"):
                tagger.inspect(SourceTag(name="2.5.12", revision="deadbeef", cohort_id="a" * 64))
            with self.assertRaisesRegex(DistributionError, "cohort identity"):
                tagger.inspect(SourceTag(name="2.5.12", revision=rev1, cohort_id="short"))
            with self.assertRaisesRegex(DistributionError, "does not exist as a commit"):
                tagger.inspect(SourceTag(name="2.5.12", revision="0" * 40, cohort_id="a" * 64))

            subprocess.run(
                ["git", "-C", str(local), "tag", "-a", "2.5.12", "-m", "wrong", rev2],
                check=True,
            )
            with self.assertRaisesRegex(DistributionError, f"local tag 2.5.12.*{rev2}.*{rev1}"):
                tagger.inspect(SourceTag(name="2.5.12", revision=rev1, cohort_id="a" * 64), check_remote=False)

            subprocess.run(["git", "-C", str(local), "push", "-q", "origin", "refs/tags/2.5.12"], check=True)
            subprocess.run(["git", "-C", str(local), "tag", "-d", "2.5.12"], check=True, stdout=subprocess.DEVNULL)
            with self.assertRaisesRegex(DistributionError, f"remote tag 2.5.12.*{rev2}.*{rev1}"):
                tagger.inspect(SourceTag(name="2.5.12", revision=rev1, cohort_id="a" * 64), check_remote=True)

            tree_sha = subprocess.check_output(
                ["git", "-C", str(local), "rev-parse", f"{rev1}^{{tree}}"], text=True
            ).strip()
            subprocess.run(["git", "-C", str(local), "tag", "2.5.13", tree_sha], check=True)
            with self.assertRaisesRegex(DistributionError, f"local tag 2.5.13.*{rev1}"):
                tagger.inspect(SourceTag(name="2.5.13", revision=rev1, cohort_id="a" * 64), check_remote=False)

    def test_inspect_without_remote_does_zero_network_io(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            local, _, rev1, _ = init_temp_git_repos(Path(directory))
            subprocess.run(
                ["git", "-C", str(local), "remote", "set-url", "origin", "file:///nonexistent/owltype-remote.git"],
                check=True,
            )
            tagger = GitSourceTagger(local)
            tag = SourceTag(name="2.5.12", revision=rev1, cohort_id="e" * 64)
            self.assertEqual(tagger.inspect(tag, check_remote=False), "create")
            with self.assertRaisesRegex(DistributionError, "failed to inspect remote"):
                tagger.inspect(tag, check_remote=True)

    def test_publish_requires_source_tag_and_tagger_together(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            assets = fixture_assets(Path(directory), "2.5.12")
            plan = build_publish_plan(assets, version="2.5.12", build_version="2.5.12", feed_mode="successor")
            tag = SourceTag(name="2.5.12", revision="a" * 40, cohort_id="b" * 64)
            tagger = RecordingSourceTagger()
            with self.assertRaisesRegex(DistributionError, "provided together"):
                publish(plan, FakeObjectStore(), FakePublicVerifier(), source_tag=tag)
            with self.assertRaisesRegex(DistributionError, "provided together"):
                publish(plan, FakeObjectStore(), FakePublicVerifier(), tagger=tagger)

    def test_publish_inspects_tag_before_mutations_and_tags_after_verification(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            assets = fixture_assets(Path(directory), "2.5.12")
            plan = build_publish_plan(assets, version="2.5.12", build_version="2.5.12", feed_mode="successor")
            tag = SourceTag(name="2.5.12", revision="a" * 40, cohort_id="b" * 64)

            conflict_store = FakeObjectStore()
            conflict_verifier = FakePublicVerifier(conflict_store)
            conflict_tagger = RecordingSourceTagger(inspect_error=DistributionError("remote tag conflict"))
            with self.assertRaisesRegex(DistributionError, "remote tag conflict"):
                publish(plan, conflict_store, conflict_verifier, source_tag=tag, tagger=conflict_tagger)
            self.assertEqual(conflict_store.puts, [])
            self.assertEqual(conflict_store.commits, [])
            self.assertEqual(conflict_verifier.verified, [])
            self.assertEqual(conflict_tagger.calls, [("inspect", tag, True)])

            failing_verifier_tagger = RecordingSourceTagger()

            class FailingVerifier:
                def verify(self, url: str, sha256: str) -> None:
                    del url, sha256
                    raise DistributionError("public readback failed")

            with self.assertRaisesRegex(DistributionError, "public readback failed"):
                publish(
                    plan,
                    FakeObjectStore(),
                    FailingVerifier(),
                    source_tag=tag,
                    tagger=failing_verifier_tagger,
                )
            self.assertEqual(failing_verifier_tagger.calls, [("inspect", tag, True)])

            store = FakeObjectStore()
            verifier = FakePublicVerifier(store)
            tagger = RecordingSourceTagger()
            events = publish(plan, store, verifier, source_tag=tag, tagger=tagger)
            self.assertEqual(tagger.calls, [("inspect", tag, True), ("publish", tag, None)])
            self.assertEqual(events[-1], f"TAG 2.5.12 {'a' * 40}")
            self.assertEqual(events[-2], f"VERIFY {PUBLIC_ORIGIN}/owltype/v3/appcast.xml")

    def test_publish_end_to_end_with_real_git_source_tagger(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            local, remote, rev1, _ = init_temp_git_repos(root / "git")
            assets_dir = root / "assets"
            assets_dir.mkdir()
            assets = fixture_assets(assets_dir, "2.5.12")
            plan = build_publish_plan(assets, version="2.5.12", build_version="2.5.12", feed_mode="successor")
            tag = SourceTag(name="2.5.12", revision=rev1, cohort_id="9" * 64)
            store = FakeObjectStore()
            verifier = FakePublicVerifier(store)
            tagger = GitSourceTagger(local)

            events = publish(plan, store, verifier, source_tag=tag, tagger=tagger)
            self.assertEqual(events[-1], f"TAG 2.5.12 {rev1}")
            remote_peeled = subprocess.check_output(
                ["git", "-C", str(remote), "rev-parse", "refs/tags/2.5.12^{commit}"], text=True
            ).strip()
            self.assertEqual(remote_peeled, rev1)

            retry_events = publish(plan, store, FakePublicVerifier(store), source_tag=tag, tagger=tagger)
            self.assertEqual(retry_events[-1], "REUSE_TAG 2.5.12")


class RollbackTests(unittest.TestCase):
    def test_rollback_store_forbids_binary_uploads_but_allows_pointer_updates(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            pkg = root / "Owltype.pkg"
            pkg.write_bytes(b"pkg-bytes")
            latest = root / "latest.json"
            latest.write_text('{"version":"2.5.11"}\n', encoding="utf-8")

            def fake_run(command, **kwargs):
                del kwargs
                if command[1:3] == ["repo", "clone"]:
                    site = Path(command[4]) / "site"
                    site.mkdir(parents=True)
                    (site / "_redirects").write_text(
                        "/owltype/releases/2.5.11/Owltype.pkg https://example.invalid/Owltype.pkg 302\n",
                        encoding="utf-8",
                    )
                if command[2:5] == ["diff", "--cached", "--quiet"]:
                    return subprocess.CompletedProcess(command, 1, "", "")
                return subprocess.CompletedProcess(command, 0, "", "")

            class FakeHTTPResponse:
                def __enter__(self):
                    return self

                def __exit__(self, *exc):
                    return False

                def read(self) -> bytes:
                    return b"pkg-bytes"

            with (
                patch("owl_distribution.shutil.which", return_value="/fixture/gh"),
                patch("owl_distribution.tempfile.TemporaryDirectory") as temporary,
                patch("owl_distribution.subprocess.run", side_effect=fake_run),
                patch("owl_distribution.urllib.request.urlopen", return_value=FakeHTTPResponse()),
            ):
                temporary.return_value.name = str(root / "work")
                store = GitHubDownloadsStore()
                self.assertEqual(store.read("owltype/releases/2.5.11/Owltype.pkg"), b"pkg-bytes")
                store.put(latest, "owltype/latest.json", content_type="application/json", cache_control=STABLE_CACHE_CONTROL)
                self.assertEqual(store.read("owltype/latest.json"), b'{"version":"2.5.11"}\n')
                store.commit("owltype: rollback to 2.5.11")
                with self.assertRaisesRegex(DistributionError, "rollback store cannot upload binaries"):
                    store.put(
                        pkg,
                        "owltype/releases/2.5.11/Owltype.pkg",
                        content_type="application/octet-stream",
                        cache_control=IMMUTABLE_CACHE_CONTROL,
                    )
                with self.assertRaisesRegex(DistributionError, "rollback store cannot upload binaries"):
                    store._release_assets()

            with (
                patch("owl_distribution.shutil.which", return_value="/fixture/gh"),
                patch("owl_distribution.tempfile.TemporaryDirectory") as temporary,
                patch("owl_distribution.subprocess.run", side_effect=fake_run),
                patch(
                    "owl_distribution.urllib.request.urlopen",
                    side_effect=OSError("connection reset"),
                ),
            ):
                temporary.return_value.name = str(root / "work-err")
                err_store = GitHubDownloadsStore()
                with self.assertRaisesRegex(DistributionError, "failed to read owltype/releases/2.5.11/Owltype.pkg"):
                    err_store.read("owltype/releases/2.5.11/Owltype.pkg")

    def test_plan_and_execute_v3_rollback_is_atomic_and_preserves_frozen_feeds(self) -> None:
        v2511_objects, v2511_digests = make_release_objects("2.5.11", "2.5.11")
        v2512_objects, _ = make_release_objects("2.5.12", "2.5.12")
        frozen = {
            "owltype/appcast.xml": b"frozen-legacy-bridge",
            "owltype/v2/appcast.xml": b"frozen-v2-feed",
        }
        store = FakeObjectStore(
            {
                **frozen,
                **v2511_objects,
                **v2512_objects,
                "owltype/latest.json": v2512_objects["owltype/releases/2.5.12/OWLTYPE-RELEASE-COHORT.json"],
                "owltype/v3/appcast.xml": v2512_objects["owltype/releases/2.5.12/appcast.xml"],
            }
        )

        plan = plan_rollback("2.5.11", store)
        self.assertEqual(plan.version, "2.5.11")
        self.assertEqual(plan.build_version, "2.5.11")
        self.assertEqual(plan.feed_key, "owltype/v3/appcast.xml")
        self.assertEqual(store.puts, [])
        self.assertEqual(store.commits, [])

        verifier = FakePublicVerifier(store)
        events = rollback(plan, store, verifier)

        self.assertEqual(store.puts, ["owltype/latest.json", "owltype/v3/appcast.xml"])
        self.assertEqual(
            [meta[2] for meta in store.put_meta],
            [STABLE_CACHE_CONTROL, STABLE_CACHE_CONTROL],
        )
        self.assertEqual(
            store.commits,
            [("owltype: rollback to 2.5.11", ["owltype/latest.json", "owltype/v3/appcast.xml"])],
        )
        self.assertEqual(
            store.objects["owltype/latest.json"],
            v2511_objects["owltype/releases/2.5.11/OWLTYPE-RELEASE-COHORT.json"],
        )
        self.assertEqual(
            store.objects["owltype/v3/appcast.xml"],
            v2511_objects["owltype/releases/2.5.11/appcast.xml"],
        )
        for key, value in frozen.items():
            self.assertEqual(store.objects[key], value)
            self.assertNotIn(key, store.puts)

        verified_urls = [url for url, _ in verifier.verified]
        self.assertEqual(
            verified_urls,
            [
                f"{PUBLIC_ORIGIN}/owltype/latest.json",
                f"{PUBLIC_ORIGIN}/owltype/v3/appcast.xml",
                "https://responsay.com/owltype/Owltype.pkg",
                "https://responsay.com/owltype/Owltype-update.pkg",
                "https://responsay.com/owltype/Owltype.dmg",
                "https://responsay.com/owltype/source.tar.gz",
            ],
        )
        verified_map = dict(verifier.verified)
        self.assertEqual(verified_map["https://responsay.com/owltype/Owltype.pkg"], v2511_digests["installer-pkg"])
        self.assertEqual(verified_map["https://responsay.com/owltype/Owltype-update.pkg"], v2511_digests["update-pkg"])
        self.assertEqual(verified_map["https://responsay.com/owltype/Owltype.dmg"], v2511_digests["dmg"])
        self.assertEqual(verified_map["https://responsay.com/owltype/source.tar.gz"], v2511_digests["source-archive"])
        self.assertEqual(events[:3], ["UPLOAD owltype/latest.json", "UPLOAD owltype/v3/appcast.xml", "COMMIT"])

    def test_plan_rollback_allows_same_domain_v2_and_forbids_cross_trust_domain(self) -> None:
        v208_objects, _ = make_release_objects("2.0.8", "2.0.8")
        v209_objects, _ = make_release_objects("2.0.9", "2.0.9")
        v2512_objects, _ = make_release_objects("2.5.12", "2.5.12")

        same_v2_store = FakeObjectStore(
            {
                **v208_objects,
                "owltype/latest.json": v209_objects["owltype/releases/2.0.9/OWLTYPE-RELEASE-COHORT.json"],
                "owltype/appcast.xml": b"frozen-bridge",
            }
        )
        plan = plan_rollback("2.0.8", same_v2_store)
        self.assertEqual(plan.feed_key, "owltype/v2/appcast.xml")
        rollback(plan, same_v2_store, FakePublicVerifier(same_v2_store))
        self.assertEqual(same_v2_store.puts, ["owltype/latest.json", "owltype/v2/appcast.xml"])
        self.assertEqual(same_v2_store.objects["owltype/appcast.xml"], b"frozen-bridge")

        v3_to_v2_store = FakeObjectStore(
            {
                **v209_objects,
                "owltype/latest.json": v2512_objects["owltype/releases/2.5.12/OWLTYPE-RELEASE-COHORT.json"],
            }
        )
        with self.assertRaisesRegex(DistributionError, "cross-trust-domain"):
            plan_rollback("2.0.9", v3_to_v2_store)

        v2_to_v3_store = FakeObjectStore(
            {
                **v2512_objects,
                "owltype/latest.json": v209_objects["owltype/releases/2.0.9/OWLTYPE-RELEASE-COHORT.json"],
            }
        )
        with self.assertRaisesRegex(DistributionError, "cross-trust-domain"):
            plan_rollback("2.5.12", v2_to_v3_store)

    def test_plan_rollback_rejects_missing_or_tampered_cohort_appcast_and_binaries(self) -> None:
        base_objects, _ = make_release_objects("2.5.11", "2.5.11")

        with self.assertRaisesRegex(DistributionError, "invalid build version"):
            plan_rollback("../2.5.11", FakeObjectStore(base_objects))

        with self.assertRaisesRegex(DistributionError, "cohort not found"):
            plan_rollback("2.5.11", FakeObjectStore({}))

        bad_schema = dict(base_objects)
        cohort_data = json.loads(bad_schema["owltype/releases/2.5.11/OWLTYPE-RELEASE-COHORT.json"])
        cohort_data["schemaVersion"] = 999
        bad_schema["owltype/releases/2.5.11/OWLTYPE-RELEASE-COHORT.json"] = json.dumps(cohort_data).encode()
        with self.assertRaisesRegex(DistributionError, "invalid schema"):
            plan_rollback("2.5.11", FakeObjectStore(bad_schema))

        corrupt_latest = dict(base_objects)
        corrupt_latest["owltype/latest.json"] = b"{not-json"
        with self.assertRaisesRegex(DistributionError, "latest.json is invalid JSON"):
            plan_rollback("2.5.11", FakeObjectStore(corrupt_latest))

        incomplete_objects, _ = make_release_objects("2.5.11", "2.5.11", status="active")
        with self.assertRaisesRegex(DistributionError, "not complete"):
            plan_rollback("2.5.11", FakeObjectStore(incomplete_objects))

        bad_build = dict(base_objects)
        cohort_data = json.loads(bad_build["owltype/releases/2.5.11/OWLTYPE-RELEASE-COHORT.json"])
        cohort_data["buildVersion"] = "2.5.99"
        bad_build["owltype/releases/2.5.11/OWLTYPE-RELEASE-COHORT.json"] = json.dumps(cohort_data).encode()
        with self.assertRaisesRegex(DistributionError, "buildVersion"):
            plan_rollback("2.5.11", FakeObjectStore(bad_build))

        bad_mode = dict(base_objects)
        cohort_data = json.loads(bad_mode["owltype/releases/2.5.11/OWLTYPE-RELEASE-COHORT.json"])
        cohort_data["sparkleFeedMode"] = "unknown"
        bad_mode["owltype/releases/2.5.11/OWLTYPE-RELEASE-COHORT.json"] = json.dumps(cohort_data).encode()
        with self.assertRaisesRegex(DistributionError, "Sparkle feed mode"):
            plan_rollback("2.5.11", FakeObjectStore(bad_mode))

        bad_appcast_hash = dict(base_objects)
        bad_appcast_hash["owltype/releases/2.5.11/appcast.xml"] = b"<rss>tampered</rss>"
        with self.assertRaisesRegex(DistributionError, "appcast SHA-256 mismatch"):
            plan_rollback("2.5.11", FakeObjectStore(bad_appcast_hash))

        bad_appcast_url = dict(base_objects)
        wrong_appcast = b"<rss><channel><item><enclosure url='https://downloads.responsay.com/owltype/releases/2.5.99/Owltype-update.pkg'/></item></channel></rss>"
        cohort_data = json.loads(bad_appcast_url["owltype/releases/2.5.11/OWLTYPE-RELEASE-COHORT.json"])
        cohort_data["outputs"]["appcast"]["sha256"] = hashlib.sha256(wrong_appcast).hexdigest()
        bad_appcast_url["owltype/releases/2.5.11/OWLTYPE-RELEASE-COHORT.json"] = json.dumps(cohort_data).encode()
        bad_appcast_url["owltype/releases/2.5.11/appcast.xml"] = wrong_appcast
        with self.assertRaisesRegex(DistributionError, "does not reference"):
            plan_rollback("2.5.11", FakeObjectStore(bad_appcast_url))

        for filename in (
            "Owltype.pkg",
            "Owltype-update.pkg",
            "Owltype-2.5.11.dmg",
            "Owltype-macOS-2.5.11-source.tar.gz",
        ):
            missing = dict(base_objects)
            del missing[f"owltype/releases/2.5.11/{filename}"]
            with self.assertRaisesRegex(DistributionError, "binary not found"):
                plan_rollback("2.5.11", FakeObjectStore(missing))

            tampered = dict(base_objects)
            tampered[f"owltype/releases/2.5.11/{filename}"] = b"corrupted-binary"
            with self.assertRaisesRegex(DistributionError, "binary SHA-256 mismatch"):
                plan_rollback("2.5.11", FakeObjectStore(tampered))

    def test_rollback_rejects_legacy_feed_targets_and_readback_corruption(self) -> None:
        v2511_objects, _ = make_release_objects("2.5.11", "2.5.11")
        plan = plan_rollback("2.5.11", FakeObjectStore(v2511_objects))

        for forbidden_feed in ("owltype/appcast.xml", "owltype/v2/appcast.xml"):
            with self.assertRaisesRegex(DistributionError, "earlier trust feeds"):
                rollback(replace(plan, feed_key=forbidden_feed), FakeObjectStore(), FakePublicVerifier())

        v208_objects, _ = make_release_objects("2.0.8", "2.0.8")
        v2_plan = plan_rollback("2.0.8", FakeObjectStore(v208_objects))
        with self.assertRaisesRegex(DistributionError, "unsupported Sparkle feed"):
            rollback(replace(v2_plan, feed_key="owltype/appcast.xml"), FakeObjectStore(), FakePublicVerifier())

        class CorruptReadbackStore(FakeObjectStore):
            def put(self, source: Path, key: str, *, content_type: str, cache_control: str) -> None:
                del source, content_type, cache_control
                self.objects[key] = b"corrupted"
                self.puts.append(key)

        corrupt_store = CorruptReadbackStore()
        with self.assertRaisesRegex(DistributionError, "readback mismatch"):
            rollback(plan, corrupt_store, FakePublicVerifier())
        self.assertEqual(corrupt_store.commits, [])


class CLITests(unittest.TestCase):
    def test_cli_dry_run_and_publish_integrate_source_tagger(self) -> None:
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            assets_dir = root / "assets"
            assets_dir.mkdir()
            assets = fixture_assets(assets_dir, "2.5.12")
            verified = VerifiedCohort(
                assets=assets,
                version="2.5.12",
                build_version="2.5.12",
                feed_mode="successor",
                revision="a" * 40,
                cohort_id="b" * 64,
            )
            tagger = RecordingSourceTagger(inspect_result="create")
            stdout = io.StringIO()
            with (
                patch("owl_distribution._load_verified_cohort", return_value=verified),
                patch("owl_distribution.GitSourceTagger", return_value=tagger),
                redirect_stdout(stdout),
            ):
                rc = main(["--dry-run", "--output-root", str(root)])
            self.assertEqual(rc, 0)
            output = stdout.getvalue()
            self.assertIn(f"WOULD_TAG 2.5.12 -> {'a' * 40} (cohort {'b' * 64})", output)
            self.assertIn("PASS: complete responsay.com publication order rendered; no remote state changed", output)
            self.assertEqual(
                tagger.calls,
                [("inspect", SourceTag("2.5.12", "a" * 40, "b" * 64), False)],
            )

            reuse_tagger = RecordingSourceTagger(inspect_result="reuse")
            reuse_stdout = io.StringIO()
            with (
                patch("owl_distribution._load_verified_cohort", return_value=verified),
                patch("owl_distribution.GitSourceTagger", return_value=reuse_tagger),
                redirect_stdout(reuse_stdout),
            ):
                rc = main(["--dry-run", "--output-root", str(root)])
            self.assertEqual(rc, 0)
            self.assertIn(f"WOULD_REUSE_TAG 2.5.12 -> {'a' * 40} (cohort {'b' * 64})", reuse_stdout.getvalue())

            store = FakeObjectStore()
            verifier = FakePublicVerifier(store)
            publish_tagger = RecordingSourceTagger()
            publish_stdout = io.StringIO()
            with (
                patch("owl_distribution._load_verified_cohort", return_value=verified),
                patch("owl_distribution.GitHubDownloadsStore", return_value=store) as store_cls,
                patch("owl_distribution.HTTPPublicVerifier", return_value=verifier),
                patch("owl_distribution.GitSourceTagger", return_value=publish_tagger),
                redirect_stdout(publish_stdout),
            ):
                rc = main(["--publish", "--output-root", str(root)])
            self.assertEqual(rc, 0)
            store_cls.assert_called_once_with("owltype-2.5.12")
            self.assertEqual(
                publish_tagger.calls,
                [
                    ("inspect", SourceTag("2.5.12", "a" * 40, "b" * 64), True),
                    ("publish", SourceTag("2.5.12", "a" * 40, "b" * 64), None),
                ],
            )
            self.assertIn(f"TAG 2.5.12 {'a' * 40}", publish_stdout.getvalue())

    def test_cli_rollback_dry_run_and_apply(self) -> None:
        v2511_objects, _ = make_release_objects("2.5.11", "2.5.11")
        v2512_objects, _ = make_release_objects("2.5.12", "2.5.12")
        initial = {
            **v2511_objects,
            **v2512_objects,
            "owltype/latest.json": v2512_objects["owltype/releases/2.5.12/OWLTYPE-RELEASE-COHORT.json"],
            "owltype/v3/appcast.xml": v2512_objects["owltype/releases/2.5.12/appcast.xml"],
        }

        dry_store = FakeObjectStore(initial)
        dry_stdout = io.StringIO()
        with (
            patch("owl_distribution.GitHubDownloadsStore", return_value=dry_store) as store_cls,
            redirect_stdout(dry_stdout),
        ):
            rc = main(["--rollback", "--to", "2.5.11", "--dry-run"])
        self.assertEqual(rc, 0)
        store_cls.assert_called_once_with()
        self.assertEqual(dry_store.puts, [])
        self.assertEqual(dry_store.commits, [])
        self.assertIn("WOULD_ROLLBACK owltype/latest.json", dry_stdout.getvalue())
        self.assertIn("WOULD_ROLLBACK owltype/v3/appcast.xml", dry_stdout.getvalue())
        self.assertIn("no remote state changed", dry_stdout.getvalue())

        apply_store = FakeObjectStore(initial)
        apply_verifier = FakePublicVerifier(apply_store)
        apply_stdout = io.StringIO()
        with (
            patch("owl_distribution.GitHubDownloadsStore", return_value=apply_store) as store_cls,
            patch("owl_distribution.HTTPPublicVerifier", return_value=apply_verifier),
            redirect_stdout(apply_stdout),
        ):
            rc = main(["--rollback", "--to", "2.5.11", "--apply"])
        self.assertEqual(rc, 0)
        store_cls.assert_called_once_with()
        self.assertEqual(apply_store.puts, ["owltype/latest.json", "owltype/v3/appcast.xml"])
        self.assertEqual(len(apply_store.commits), 1)
        self.assertIn("PASS: Owltype 2.5.11 (build 2.5.11) rollback committed and verified", apply_stdout.getvalue())

    def test_cli_rejects_invalid_flag_combinations(self) -> None:
        invalid_cases = (
            ([], "--dry-run"),
            (["--dry-run"], "--output-root"),
            (["--dry-run", "--publish", "--output-root", "/tmp/out"], "mutually exclusive"),
            (["--apply", "--output-root", "/tmp/out"], "--rollback"),
            (["--to", "2.5.11", "--dry-run", "--output-root", "/tmp/out"], "--rollback"),
            (["--rollback", "--to", "2.5.11"], "--dry-run or --apply"),
            (["--rollback", "--to", "2.5.11", "--dry-run", "--apply"], "--dry-run or --apply"),
            (["--rollback", "--dry-run"], "--to"),
            (["--rollback", "--to", "2.5.11", "--publish"], "--publish"),
            (["--rollback", "--to", "2.5.11", "--dry-run", "--output-root", "/tmp/out"], "--output-root"),
        )
        for argv, expected in invalid_cases:
            with self.subTest(argv=argv):
                with self.assertRaisesRegex(DistributionError, expected):
                    main(argv)


if __name__ == "__main__":
    unittest.main()
