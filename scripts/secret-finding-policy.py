#!/usr/bin/env python3
"""Normalize secret-scanner findings and apply the shared release-gate policy.

Scanner adapters stop at translating scanner-specific JSON into ``Finding``.
All exemptions, rejection decisions, and redacted reporting live here so the
history and artifact gates cannot drift apart.
"""

from __future__ import annotations

import argparse
import base64
import collections
import dataclasses
import functools
import hashlib
import importlib.util
import json
import pathlib
import re
import sqlite3
import struct
import sys
import tarfile
from collections.abc import Callable, Iterable
from contextlib import closing
from typing import Any, Literal


Source = Literal["history", "artifact"]
Scanner = Literal["gitleaks", "trufflehog"]


@dataclasses.dataclass(frozen=True)
class Finding:
    source: Source
    scanner: Scanner
    detector: str
    path: str
    raw: str = ""
    location: Literal["file", "commit_message"] = "file"
    commit: str = ""
    line: int | None = None
    verified: bool | None = None
    decoder: str = ""
    raw_v2: str = ""
    has_extra_secret_parts: bool = False
    verification_error: str = ""
    # Set only after validating the original source artifact and extracted view.
    source_archive_root: str = ""


@dataclasses.dataclass(frozen=True)
class Decision:
    finding: Finding
    waiver: str | None

    @property
    def rejected(self) -> bool:
        return self.waiver is None


class PolicyInputError(Exception):
    """The scanner report could not be safely normalized."""


HASH_MANIFESTS = {"OWLTYPE-FILE-MANIFEST.sha256", "OWLTYPE-SOURCE-MANIFEST.sha256"}
SHA256 = re.compile(r"^[0-9a-f]{64}$")
MANIFEST_LINE = re.compile(r"^[0-9a-f]{64} {2}\S")
SWIFT_MANGLED = re.compile(r"^s\d+Owltype")

# Lob recognizes a five-character environment prefix followed by exactly 35
# token characters.  The exemption accepts only the test environment, requires
# an identifier separator, and is limited to files below a test directory.
LOB_TEST_IDENTIFIER = re.compile(
    r"^test_(?=[A-Za-z0-9_]{35}$)(?=[A-Za-z0-9_]*_)[A-Za-z0-9_]{35}$"
)
TEST_PATH_COMPONENTS = {"test", "tests"}
SOURCE_SUFFIXES = {
    ".swift",
    ".py",
    ".cpp",
    ".cc",
    ".c",
    ".h",
    ".hpp",
    ".m",
    ".mm",
    ".go",
    ".rs",
    ".java",
    ".js",
    ".ts",
    ".rb",
    ".lua",
}


def _text(value: Any, default: str = "") -> str:
    return value if isinstance(value, str) and value else default


def _line_number(value: Any) -> int | None:
    if isinstance(value, int) and value > 0:
        return value
    if isinstance(value, str) and value.isdigit() and int(value) > 0:
        return int(value)
    return None


def normalize_gitleaks(record: dict[str, Any], source: Source) -> Finding:
    """Translate one Gitleaks report entry without making a policy decision."""
    return Finding(
        source=source,
        scanner="gitleaks",
        detector=_text(record.get("RuleID"), "unknown"),
        path=_text(record.get("File"), "unknown"),
        commit=_text(record.get("Commit"))[:12],
    )


def _has_extra_secret_parts(record: dict[str, Any], raw: str) -> bool:
    parts = record.get("SecretParts")
    if parts is None:
        return False
    if isinstance(parts, dict):
        return any(not isinstance(value, str) or (value and value != raw) for value in parts.values())
    if isinstance(parts, list):
        return any(not isinstance(value, str) or (value and value != raw) for value in parts)
    return True


def normalize_history_trufflehog(record: dict[str, Any]) -> Finding | None:
    """Translate one TruffleHog Git record; JSON log records are not findings."""
    detector = _text(record.get("DetectorName"))
    if not detector:
        return None
    metadata = record.get("SourceMetadata")
    metadata = metadata if isinstance(metadata, dict) else {}
    data = metadata.get("Data")
    data = data if isinstance(data, dict) else {}
    git_data = data.get("Git")
    if not isinstance(git_data, dict):
        git_data = {}
    path = _text(git_data.get("file"))
    raw = _text(record.get("Raw"))
    return Finding(
        source="history",
        scanner="trufflehog",
        detector=detector,
        path=path or "(commit message)",
        raw=raw,
        location="file" if path else "commit_message",
        commit=_text(git_data.get("commit"), "unknown")[:12],
        verified=record.get("Verified") if isinstance(record.get("Verified"), bool) else None,
        decoder=_text(record.get("DecoderName")),
        raw_v2=_text(record.get("RawV2")),
        has_extra_secret_parts=_has_extra_secret_parts(record, raw),
        verification_error=_text(record.get("VerificationError")),
    )


def normalize_artifact_trufflehog(record: dict[str, Any]) -> Finding | None:
    """Translate one TruffleHog filesystem record without applying policy."""
    detector = _text(record.get("DetectorName"))
    if not detector:
        return None
    metadata = record.get("SourceMetadata")
    metadata = metadata if isinstance(metadata, dict) else {}
    data = metadata.get("Data")
    data = data if isinstance(data, dict) else {}
    filesystem = data.get("Filesystem")
    if not isinstance(filesystem, dict):
        filesystem = {}
    raw = _text(record.get("Raw"))
    return Finding(
        source="artifact",
        scanner="trufflehog",
        detector=detector,
        path=_text(filesystem.get("file"), "unknown"),
        raw=raw,
        line=_line_number(filesystem.get("line")),
        verified=record.get("Verified") if isinstance(record.get("Verified"), bool) else None,
        decoder=_text(record.get("DecoderName")),
        raw_v2=_text(record.get("RawV2")),
        has_extra_secret_parts=_has_extra_secret_parts(record, raw),
        verification_error=_text(record.get("VerificationError")),
    )


def manifest_hash_column(finding: Finding) -> bool:
    """Allow only the leading digest column of a generated SHA-256 manifest."""
    if finding.source != "artifact" or finding.scanner != "trufflehog":
        return False
    if finding.detector != "PhraseAccessToken" or not SHA256.fullmatch(finding.raw):
        return False
    path = pathlib.Path(finding.path)
    if path.name not in HASH_MANIFESTS or finding.line is None:
        return False
    try:
        with path.open(encoding="utf-8", errors="replace") as handle:
            for index, line in enumerate(handle, start=1):
                if index == finding.line:
                    return bool(MANIFEST_LINE.match(line)) and line[:64] == finding.raw
    except OSError:
        return False
    return False


def swift_symbol(finding: Finding) -> bool:
    """Allow Owltype Swift symbol names only inside executable bundle locations."""
    if finding.source != "artifact" or finding.scanner != "trufflehog":
        return False
    if not SWIFT_MANGLED.match(finding.raw):
        return False
    path = pathlib.Path(finding.path)
    return path.is_file() and path.parent.name in {"MacOS", "Frameworks", "PlugIns"}


def lob_test_identifier(finding: Finding) -> bool:
    """Allow an exact Lob-shaped test identifier only in a source file."""
    if finding.scanner != "trufflehog" or finding.detector != "Lob":
        return False
    if finding.location != "file" or not LOB_TEST_IDENTIFIER.fullmatch(finding.raw):
        return False
    path = pathlib.PurePosixPath(finding.path.replace("\\", "/"))
    if path.suffix not in SOURCE_SUFFIXES:
        return False
    in_test_directory = any(
        part.casefold() in TEST_PATH_COMPONENTS for part in path.parts[:-1]
    )
    is_selftest_source = ".selftest." in path.name.casefold()
    return in_test_directory or is_selftest_source


# Public dict-v2.1.19 msime-english.db is shipped byte-for-byte from the
# SHA-pinned official manifest. Eraser matches one serialized word/display
# pair and TravisCI matches one serialized word/display/weight record rather
# than credentials. Pin these single raw matches as well as the complete
# public file; do not exempt a path, table, detector or generic shape.
PUBLIC_ENGLISH_DB_SHA256 = "4a2247d4524880b2b4039e499e2a4cccc78ab6495c0e3cb865ecb802be247ce6"
PUBLIC_ENGLISH_PAIR_SHA256 = "0765860a9a46aa632108905db5870971f1e74c377435cf6df910651abd976298"
PUBLIC_ENGLISH_TRAVIS_RAW_SHA256 = "71cd9c16d9681405dd48e8a2e6a18fa9744bc8583bb438c5d6c5607552ebb2f1"
UPSTREAM_NOTICE_OCC_DIGEST_SHA256 = "2a94ef08e0bd47079e3e946441a98f7236bdcab093b1018548f2834fb2563f9d"


_COHORT_CHECKER = None


def source_cohort_checker():
    """Reuse the release protocol; never execute code from an input archive."""
    global _COHORT_CHECKER
    if _COHORT_CHECKER is None:
        spec = importlib.util.spec_from_file_location(
            'owl_source_scan_cohort', pathlib.Path(__file__).with_name('release-cohort-state.py'))
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
        _COHORT_CHECKER = module
    return _COHORT_CHECKER


def validated_source_scan_root(archive: pathlib.Path, root: pathlib.Path) -> pathlib.Path | None:
    """Require a real, complete corresponding-source artifact context, not a path pattern."""
    try:
        checker = source_cohort_checker()
        output_root = archive.parent.parent
        if (archive.is_symlink() or not archive.is_file() or archive.parent.name != 'release'
                or root.is_symlink() or not root.is_dir()):
            return None
        for path in (archive.parent / 'OWLTYPE-RELEASE-COHORT.json',
                     archive.parent / 'OWLTYPE-FILE-MANIFEST.sha256',
                     archive.with_name(archive.name + '.sha256')):
            if path.is_symlink() or not path.is_file():
                return None
        cohort = checker.read_cohort(archive.parent)
        checker.validate_cohort_shape(cohort)
        if (cohort['status'] != 'complete' or not re.fullmatch('[0-9a-f]{40}', cohort['revision'])
                or not SHA256.fullmatch(cohort['buildAppSha256'])):
            return None
        version = cohort['version']
        if (not re.fullmatch('[0-9][A-Za-z0-9._-]*', version)
                or archive.name != f'Owltype-macOS-{version}-source.tar.gz'
                or root.name != f'Owltype-macOS-{version}-source'):
            return None
        root_hash = checker.output_root_fingerprint(output_root)
        if cohort['outputRootSha256'] != root_hash:
            return None
        identity = checker.cohort_identifier(cohort['revision'], version, cohort['buildVersion'],
            root_hash, cohort['buildAppSha256'], cohort['sourceSha256'], cohort['seedSha256'],
            cohort['submodules'], sparkle_signing_public_key=cohort.get('sparkleSigningPublicKey', ''),
            sparkle_feed_mode=cohort.get('sparkleFeedMode', ''))
        if identity != cohort['cohortId']:
            return None
        record = cohort['outputs']['source-archive']
        if (record.get('base') != 'outputRoot' or record.get('path') != 'release/' + archive.name
                or checker.sha256(archive) != record.get('sha256')):
            return None
        # The existing validator reads the bound App seed; reject redirected roots first.
        seed = output_root / 'Build/Products/Release/Owltype.app/Contents/SharedSupport'
        for path in (seed, *seed.parents):
            if path == output_root.parent:
                break
            if path.is_symlink():
                return None
        checker.validate_source_archive(archive, cohort, archive.parent)
        # Bind the scanner's actual extracted files to those same canonical source/seed trees.
        entries = checker.file_tree_snapshot(root)
        provenance = entries.pop('OWLTYPE-SOURCE-PROVENANCE.txt')
        manifest = entries.pop('OWLTYPE-SOURCE-MANIFEST.sha256')
        with tarfile.open(archive, 'r:gz') as source:
            for name, entry in [('OWLTYPE-SOURCE-PROVENANCE.txt', provenance),
                                ('OWLTYPE-SOURCE-MANIFEST.sha256', manifest)]:
                stream = source.extractfile(root.name + '/' + name)
                if stream is None or hashlib.sha256(stream.read()).hexdigest() != entry.sha256:
                    return None
        prefix = 'data/owl-rime/'
        source_entries = {name: entry for name, entry in entries.items() if not name.startswith(prefix)}
        seed_entries = {name.removeprefix(prefix): entry for name, entry in entries.items() if name.startswith(prefix)}
        if (checker.tree_fingerprint(source_entries) != cohort['sourceSha256']
                or checker.tree_fingerprint(seed_entries) != cohort['seedSha256']):
            return None
        return root.resolve()
    except Exception:
        # Untrusted metadata and errors can contain secrets. No context is safer than echoing them.
        return None


def public_english_location(finding: Finding, path: pathlib.Path) -> bool:
    if (path.parts[-4:] == ('Contents', 'SharedSupport', 'msime', 'msime-english.db')
            and path.parents[3].name.endswith('.app')):
        return True
    if finding.source_archive_root:
        expected = pathlib.Path(finding.source_archive_root) / 'data/owl-rime/msime/msime-english.db'
        return path.absolute() == expected or path.resolve() == expected
    return False


def public_english_row_pair(finding: Finding) -> bool:
    """Allow only proven unverified serialized row matches in the unchanged public DB."""
    if (finding.source != "artifact" or finding.scanner != "trufflehog"
            or finding.verified is not False):
        return False
    raw = finding.raw
    if finding.detector == "Eraser":
        if (len(raw) != 20 or not raw.isascii() or not raw.isalpha() or not raw.islower()
                or hashlib.sha256(raw.encode()).hexdigest() != PUBLIC_ENGLISH_PAIR_SHA256):
            return False
        query = "SELECT COUNT(*) FROM english_words WHERE word = display AND word || display = ?"
    elif finding.detector == "TravisCI":
        if (len(raw) != 22 or not raw.isascii() or not raw.isalpha() or not raw[:20].islower()
                or hashlib.sha256(raw.encode()).hexdigest() != PUBLIC_ENGLISH_TRAVIS_RAW_SHA256):
            return False
        query = (
            "SELECT COUNT(*) FROM english_words "
            "WHERE word = display AND weight BETWEEN 256 AND 65535 "
            "AND word || display || char(weight >> 8) || char(weight & 255) = ?"
        )
    else:
        return False
    path = pathlib.Path(finding.path)
    if path.is_symlink() or not public_english_location(finding, path):
        return False
    try:
        if hashlib.sha256(path.read_bytes()).hexdigest() != PUBLIC_ENGLISH_DB_SHA256:
            return False
        # Read exactly the hashed DB; do not incorporate an ambient WAL/journal.
        with closing(sqlite3.connect(f"{path.resolve().as_uri()}?mode=ro&immutable=1", uri=True)) as db:
            row = db.execute(query, (raw,)).fetchone()
            return row == (1,)
    except (OSError, sqlite3.Error):
        return False


def upstream_notice_digest_row(finding: Finding) -> bool:
    """Allow only the pinned zhuyin dictionary SHA-256 row in upstream NOTICE."""
    if (finding.scanner != "trufflehog" or finding.detector != "PhraseAccessToken"
            or finding.location != "file" or finding.verified is not False):
        return False
    raw = finding.raw
    if (not SHA256.fullmatch(raw)
            or hashlib.sha256(raw.encode()).hexdigest() != UPSTREAM_NOTICE_OCC_DIGEST_SHA256):
        return False
    if finding.source == "history":
        return finding.path == "data/msime-upstream-licensing-NOTICE.md"
    path = pathlib.Path(finding.path)
    if path.is_symlink() or path.name != "msime-upstream-licensing-NOTICE.md" or finding.line is None:
        return False
    expected_row = "| `sources/zhuyin/phr" + f"ase.occ` | `{raw}` |"
    try:
        with path.open(encoding="utf-8", errors="replace") as handle:
            for index, line in enumerate(handle, start=1):
                if index == finding.line:
                    return line.rstrip("\r\n") == expected_row
    except OSError:
        return False
    return False


MH_MAGIC_64 = 0xFEEDFACF
FAT_MAGIC = 0xCAFEBABE
FAT_MAGIC_64 = 0xCAFEBABF
LC_SEGMENT_64 = 0x19
MACHO_EXECUTABLE_FILETYPES = {2, 6, 8}  # MH_EXECUTE, MH_DYLIB, MH_BUNDLE
VM_PROT_WRITE = 0x2
VM_PROT_EXECUTE = 0x4
SECTION_TYPE_MASK = 0xFF
S_REGULAR = 0x0
ZEROFILL_SECTION_TYPES = {0x1, 0xC, 0x12}
S_ATTR_PURE_INSTRUCTIONS = 0x80000000
BUNDLE_EXEC_DIRS = {"MacOS", "Helpers", "Frameworks", "PlugIns"}
BUNDLE_FORBIDDEN_SUBDIRS_CF = {"resources", "sharedsupport"}
# Matches TruffleHog pkg/decoders/utf16.go + utf8.go isPrintableByte (0x20..0x7E only).
UTF16_BE_ASCII = re.compile(rb"\x00[\x20-\x7e]")
UTF16_LE_ASCII = re.compile(rb"[\x20-\x7e]\x00")
MIN_MACHO_SPARSE_RAW_LEN = 16
MAX_CONTIGUOUS_UTF16_RUN = 2
MAX_MACHO_SCAN_BYTES = 256 * 1024 * 1024
CROSS_ENDIAN_CHUNK_WINDOW = 65536


def _app_executable_location(path: pathlib.Path) -> bool:
    parts = path.parts
    if len(parts) < 4 or ".." in parts:
        return False
    outer_index = next(
        (idx for idx, part in enumerate(parts) if part.endswith(".app") and len(part) > 4),
        None,
    )
    if outer_index is None or outer_index + 3 >= len(parts):
        return False
    if parts[outer_index + 1] != "Contents":
        return False
    exec_index = outer_index + 2
    if parts[exec_index] == "Library":
        # Apple nested-code convention: Outer.app/Contents/Library/Inner.app/Contents/<exec_dir>/...
        inner_index = outer_index + 3
        if (inner_index + 3 >= len(parts)
                or not (parts[inner_index].endswith(".app") and len(parts[inner_index]) > 4)
                or parts[inner_index + 1] != "Contents"
                or parts[inner_index + 2] not in BUNDLE_EXEC_DIRS):
            return False
        exec_index = inner_index + 2
    elif parts[exec_index] not in BUNDLE_EXEC_DIRS:
        return False
    if any(part.casefold() in BUNDLE_FORBIDDEN_SUBDIRS_CF for part in parts[exec_index + 1 : -1]):
        return False
    app_depth = len(parts) - 1 - outer_index
    for depth in range(app_depth + 1):
        candidate = path if depth == 0 else path.parents[depth - 1]
        if candidate.is_symlink():
            return False
    exec_root = pathlib.Path(*parts[: exec_index + 1])
    try:
        return path.resolve().is_relative_to(exec_root.resolve())
    except OSError:
        return False


def _parse_macho64_text_ranges(
    data: bytes, slice_off: int, slice_size: int
) -> list[tuple[int, int]] | None:
    if slice_size < 32 or slice_off < 0 or slice_off + slice_size > len(data):
        return None
    magic, _, _, filetype, ncmds, sizeofcmds, _, _ = struct.unpack_from(
        "<IIIIIIII", data, slice_off
    )
    if magic != MH_MAGIC_64 or filetype not in MACHO_EXECUTABLE_FILETYPES:
        return None
    if 32 + sizeofcmds > slice_size:
        return None
    cmd_off = slice_off + 32
    cmds_end = cmd_off + sizeofcmds
    all_file_segments: list[tuple[int, int]] = []
    all_file_sections: list[tuple[int, int]] = []
    text_ranges: list[tuple[int, int]] = []
    for _ in range(ncmds):
        if cmd_off + 8 > cmds_end:
            return None
        cmd, cmdsize = struct.unpack_from("<II", data, cmd_off)
        if cmdsize < 8 or (cmdsize % 4) != 0 or cmd_off + cmdsize > cmds_end:
            return None
        if cmd == LC_SEGMENT_64:
            if cmdsize < 72:
                return None
            segname_b, _, _, fileoff, filesize, maxprot, initprot, nsects, _ = struct.unpack_from(
                "<16sQQQQIIII", data, cmd_off + 8
            )
            if 72 + nsects * 80 > cmdsize or fileoff + filesize > slice_size:
                return None
            if filesize > 0:
                all_file_segments.append((slice_off + fileoff, slice_off + fileoff + filesize))
            segname = segname_b.split(b"\x00", 1)[0].decode("ascii", "replace")
            is_exec_text_seg = (
                segname == "__TEXT"
                and (initprot & VM_PROT_EXECUTE) != 0
                and (initprot & VM_PROT_WRITE) == 0
                and (maxprot & VM_PROT_WRITE) == 0
            )
            for index in range(nsects):
                sect_off = cmd_off + 72 + index * 80
                sectname_b, s_segname_b, _, size, s_offset, _, _, _, s_flags, _, _, _ = (
                    struct.unpack_from("<16s16sQQIIIIIIII", data, sect_off)
                )
                sec_type = s_flags & SECTION_TYPE_MASK
                if sec_type in ZEROFILL_SECTION_TYPES:
                    if s_offset != 0:
                        return None
                    continue
                if size == 0:
                    continue
                if (s_offset < 32 + sizeofcmds or s_offset < fileoff
                        or s_offset + size > fileoff + filesize
                        or s_offset + size > slice_size):
                    return None
                sec_range = (slice_off + s_offset, slice_off + s_offset + size)
                all_file_sections.append(sec_range)
                sectname = sectname_b.split(b"\x00", 1)[0].decode("ascii", "replace")
                s_segname = s_segname_b.split(b"\x00", 1)[0].decode("ascii", "replace")
                if (is_exec_text_seg and sectname == "__text" and s_segname == "__TEXT"
                        and sec_type == S_REGULAR and (s_flags & S_ATTR_PURE_INSTRUCTIONS) != 0):
                    text_ranges.append(sec_range)
        cmd_off += cmdsize
    if cmd_off != cmds_end:
        return None
    for ranges in (all_file_segments, all_file_sections):
        ranges.sort()
        for prev, cur in zip(ranges, ranges[1:]):
            if prev[1] > cur[0]:
                return None
    return text_ranges


def _macho_pure_instruction_ranges(data: bytes) -> list[tuple[int, int]]:
    if len(data) < 32:
        return []
    be_magic = struct.unpack_from(">I", data, 0)[0]
    if be_magic in {FAT_MAGIC, FAT_MAGIC_64}:
        nfat = struct.unpack_from(">I", data, 4)[0]
        entry_size = 20 if be_magic == FAT_MAGIC else 32
        header_end = 8 + nfat * entry_size
        if not (1 <= nfat <= 16) or header_end > len(data):
            return []
        slices: list[tuple[int, int]] = []
        for index in range(nfat):
            entry_off = 8 + index * entry_size
            if be_magic == FAT_MAGIC:
                _, _, offset, size, align = struct.unpack_from(">IIIII", data, entry_off)
            else:
                _, _, offset, size, align, _ = struct.unpack_from(">IIQQII", data, entry_off)
            if (align > 30 or (offset % (1 << align)) != 0
                    or offset < header_end or size < 32 or offset + size > len(data)):
                return []
            slices.append((offset, size))
        ordered = sorted(slices)
        for (prev_off, prev_size), (cur_off, _) in zip(ordered, ordered[1:]):
            if prev_off + prev_size > cur_off:
                return []
        ranges: list[tuple[int, int]] = []
        for offset, size in slices:
            parsed = _parse_macho64_text_ranges(data, offset, size)
            if parsed is None:
                return []
            ranges.extend(parsed)
        return ranges
    parsed = _parse_macho64_text_ranges(data, 0, len(data))
    return [] if parsed is None else parsed


def _is_sparse_utf16_match(offsets: list[int]) -> bool:
    count = len(offsets)
    if count < MIN_MACHO_SPARSE_RAW_LEN or offsets[-1] - offsets[0] < count * 8:
        return False
    gaps = [offsets[index + 1] - offsets[index] for index in range(count - 1)]
    if sum(1 for gap in gaps if gap > 2) * 20 < len(gaps) * 17:
        return False
    gap_counts = collections.Counter(gaps)
    min_distinct = min(6, max(4, len(gaps) // 4))
    if len(gap_counts) < min_distinct or max(gap_counts.values()) * 2 >= len(gaps):
        return False
    run = 1
    for gap in gaps:
        if gap == 2:
            run += 1
            if run > MAX_CONTIGUOUS_UTF16_RUN:
                return False
        else:
            run = 1
    return True


def _has_encoded_secret_anywhere(data: bytes, raw: str) -> bool:
    raw_ascii = raw.encode("ascii")
    raw_le = raw.encode("utf-16-le")
    raw_be = raw.encode("utf-16-be")
    if raw_ascii in data or raw_le in data or raw_be in data:
        return True
    for payload in (raw_ascii, raw_le, raw_be):
        for encoder in (base64.b64encode, base64.urlsafe_b64encode):
            for shift in (0, 1, 2):
                encoded = encoder(b"A" * shift + payload)
                start = 4 if shift else 0
                tail = (shift + len(payload)) % 3
                end = len(encoded) - 4 if tail else len(encoded)
                inner = encoded[start:end]
                if len(inner) >= 16 and inner in data:
                    return True
    escaped = "".join(f"\\u{byte:04x}" for byte in raw_ascii)
    if escaped.encode("ascii") in data or escaped.upper().replace("\\U", "\\u").encode("ascii") in data:
        return True
    return False


def _in_text_ranges(pos: int, text_ranges: tuple[tuple[int, int], ...]) -> bool:
    return any(sec_start <= pos and pos + 2 <= sec_end for sec_start, sec_end in text_ranges)


@dataclasses.dataclass(frozen=True)
class _MachOUtf16Index:
    data: bytes
    text_ranges: tuple[tuple[int, int], ...]
    be_streams: tuple[tuple[str, tuple[int, ...]], tuple[str, tuple[int, ...]]]
    le_streams: tuple[tuple[str, tuple[int, ...]], tuple[str, tuple[int, ...]]]
    non_text_be: tuple[tuple[str, tuple[int, ...]], tuple[str, tuple[int, ...]]]
    non_text_le: tuple[tuple[str, tuple[int, ...]], tuple[str, tuple[int, ...]]]


@functools.lru_cache(maxsize=2)
def _load_macho_utf16_index(
    resolved_path: str, file_size: int, mtime_ns: int
) -> _MachOUtf16Index | None:
    del file_size, mtime_ns
    try:
        data = pathlib.Path(resolved_path).read_bytes()
    except OSError:
        return None
    text_ranges = tuple(_macho_pure_instruction_ranges(data))
    if not text_ranges:
        return None

    def extract(
        pattern: re.Pattern[bytes], char_offset: int
    ) -> tuple[
        tuple[tuple[str, tuple[int, ...]], tuple[str, tuple[int, ...]]],
        tuple[tuple[str, tuple[int, ...]], tuple[str, tuple[int, ...]]],
    ]:
        all_chars: tuple[list[str], list[str]] = ([], [])
        all_pos: tuple[list[int], list[int]] = ([], [])
        nt_chars: tuple[list[str], list[str]] = ([], [])
        nt_pos: tuple[list[int], list[int]] = ([], [])
        for match in pattern.finditer(data):
            pos = match.start()
            parity = pos & 1
            ch = chr(data[pos + char_offset])
            all_chars[parity].append(ch)
            all_pos[parity].append(pos)
            if not _in_text_ranges(pos, text_ranges):
                nt_chars[parity].append(ch)
                nt_pos[parity].append(pos)
        return (
            (("".join(all_chars[0]), tuple(all_pos[0])), ("".join(all_chars[1]), tuple(all_pos[1]))),
            (("".join(nt_chars[0]), tuple(nt_pos[0])), ("".join(nt_chars[1]), tuple(nt_pos[1]))),
        )

    be_streams, non_text_be = extract(UTF16_BE_ASCII, 1)
    le_streams, non_text_le = extract(UTF16_LE_ASCII, 0)
    return _MachOUtf16Index(
        data=data,
        text_ranges=text_ranges,
        be_streams=be_streams,
        le_streams=le_streams,
        non_text_be=non_text_be,
        non_text_le=non_text_le,
    )


def _has_non_text_cross_endian_split(index: _MachOUtf16Index, raw: str) -> bool:
    half = len(raw) // 2
    prefix_anchor = raw[:half]
    suffix_anchor = raw[-half:]
    for le_text, le_pos in index.non_text_le:
        cursor = 0
        while True:
            hit = le_text.find(prefix_anchor, cursor)
            if hit == -1:
                break
            anchor_off = le_pos[hit]
            for split in range(half, len(raw)):
                if le_text.startswith(raw[:split], hit):
                    rem = raw[split:]
                    for be_text, be_pos in index.non_text_be:
                        bcur = 0
                        while True:
                            bhit = be_text.find(rem, bcur)
                            if bhit == -1:
                                break
                            if abs(be_pos[bhit] - anchor_off) <= CROSS_ENDIAN_CHUNK_WINDOW:
                                return True
                            bcur = bhit + 1
            cursor = hit + 1
    for be_text, be_pos in index.non_text_be:
        cursor = 0
        while True:
            hit = be_text.find(suffix_anchor, cursor)
            if hit == -1:
                break
            anchor_off = be_pos[hit]
            for split in range(1, len(raw) - half + 1):
                tail = raw[split:]
                start_idx = hit - (len(tail) - half)
                if start_idx >= 0 and be_text.startswith(tail, start_idx):
                    head = raw[:split]
                    for le_text, le_pos in index.non_text_le:
                        lcur = 0
                        while True:
                            lhit = le_text.find(head, lcur)
                            if lhit == -1:
                                break
                            if abs(le_pos[lhit] - anchor_off) <= CROSS_ENDIAN_CHUNK_WINDOW:
                                return True
                            lcur = lhit + 1
            cursor = hit + 1
    return False


def macho_executable_sparse_utf16(finding: Finding) -> bool:
    """Allow only unverified UTF-16 decoder coincidences proven to span sparse Mach-O __TEXT,__text instructions."""
    if (finding.source != "artifact" or finding.scanner != "trufflehog"
            or finding.verified is not False or finding.decoder != "UTF16"
            or finding.verification_error or finding.has_extra_secret_parts
            or (finding.raw_v2 and finding.raw_v2 != finding.raw)):
        return False
    raw = finding.raw
    if len(raw) < MIN_MACHO_SPARSE_RAW_LEN or not all(0x20 <= ord(ch) <= 0x7E for ch in raw):
        return False
    path = pathlib.Path(finding.path)
    if not path.is_file() or not _app_executable_location(path):
        return False
    try:
        resolved = path.resolve()
        stat = resolved.stat()
    except OSError:
        return False
    if stat.st_size <= 0 or stat.st_size > MAX_MACHO_SCAN_BYTES:
        return False
    index = _load_macho_utf16_index(str(resolved), stat.st_size, stat.st_mtime_ns)
    if index is None:
        return False
    if _has_encoded_secret_anywhere(index.data, raw):
        return False
    if _has_non_text_cross_endian_split(index, raw):
        return False
    found_any = False
    for text, positions in (*index.be_streams, *index.le_streams):
        cursor = 0
        while True:
            hit = text.find(raw, cursor)
            if hit == -1:
                break
            matched = list(positions[hit : hit + len(raw)])
            if not any(
                sec_start <= matched[0] and matched[-1] + 2 <= sec_end
                for sec_start, sec_end in index.text_ranges
            ):
                return False
            if not _is_sparse_utf16_match(matched):
                return False
            found_any = True
            cursor = hit + 1
    return found_any


Predicate = tuple[str, Callable[[Finding], bool]]
ALLOWED: tuple[Predicate, ...] = (
    ("SHA-256 清单的哈希列", manifest_hash_column),
    ("Swift 符号修饰", swift_symbol),
    ("Lob 撞测试函数名", lob_test_identifier),
    ("固定公开英文词库的词条列拼接", public_english_row_pair),
    ("上游许可证声明的词库 SHA-256 摘要列", upstream_notice_digest_row),
    ("Mach-O 可执行代码段稀疏 UTF-16 指令字节巧合", macho_executable_sparse_utf16),
)


def decide(finding: Finding) -> Decision:
    for reason, predicate in ALLOWED:
        if predicate(finding):
            return Decision(finding=finding, waiver=reason)
    return Decision(finding=finding, waiver=None)


def _load_gitleaks(path: pathlib.Path, source: Source) -> list[Finding]:
    try:
        with path.open(encoding="utf-8", errors="replace") as handle:
            records = json.load(handle)
    except (OSError, json.JSONDecodeError) as error:
        raise PolicyInputError("Gitleaks report is missing or invalid") from error
    if not isinstance(records, list):
        raise PolicyInputError("Gitleaks report is not a JSON array")
    if any(not isinstance(record, dict) for record in records):
        raise PolicyInputError("Gitleaks report contains a non-object finding")
    return [normalize_gitleaks(record, source) for record in records]


def _load_trufflehog(path: pathlib.Path, source: Source) -> list[Finding]:
    normalizer = (
        normalize_history_trufflehog if source == "history" else normalize_artifact_trufflehog
    )
    findings: list[Finding] = []
    try:
        with path.open(encoding="utf-8", errors="replace") as handle:
            for line_number, line in enumerate(handle, start=1):
                if not line.strip():
                    continue
                try:
                    record = json.loads(line)
                except json.JSONDecodeError as error:
                    raise PolicyInputError(
                        f"TruffleHog report has invalid JSON on line {line_number}"
                    ) from error
                if not isinstance(record, dict):
                    raise PolicyInputError(
                        f"TruffleHog report has a non-object record on line {line_number}"
                    )
                finding = normalizer(record)
                if finding is not None:
                    findings.append(finding)
    except OSError as error:
        raise PolicyInputError("TruffleHog report is missing or unreadable") from error
    return findings


def load_findings(path: pathlib.Path, source: Source, scanner: Scanner) -> list[Finding]:
    if scanner == "gitleaks":
        return _load_gitleaks(path, source)
    return _load_trufflehog(path, source)


def _safe_field(value: str) -> str:
    sanitized = "".join(character if character.isprintable() else "?" for character in value)
    return sanitized[:240] or "unknown"


def report_rejected(finding: Finding, label: str | None) -> None:
    path = _safe_field(finding.path)
    detector = _safe_field(finding.detector)
    detector_field = "rule" if finding.scanner == "gitleaks" else "detector"
    if finding.source == "artifact":
        artifact = _safe_field(label or "unknown")
        print(
            f"potential secret found in artifact: scanner={finding.scanner} "
            f"artifact={artifact} {detector_field}={detector} file={path}",
            file=sys.stderr,
        )
        return

    location = f" commit={_safe_field(finding.commit)}" if finding.commit else ""
    print(
        f"potential secret found: scanner={finding.scanner} "
        f"{detector_field}={detector} file={path}{location}",
        file=sys.stderr,
    )


def report_pass(source: Source, scanner: Scanner, label: str | None, waivers: Iterable[str]) -> None:
    if scanner != "trufflehog":
        return
    counts = collections.Counter(waivers)
    suffix = ""
    if counts:
        summary = "，".join(f"{reason} {count} 条" for reason, count in counts.items())
        suffix = f"（已按既有误报判据豁免：{summary}）"
    if source == "artifact":
        print(f"PASS: no secrets in artifact {_safe_field(label or 'unknown')}{suffix}")
    else:
        print(f"PASS: TruffleHog found no secrets in reachable history{suffix}")


def run_policy(source: Source, scanner: Scanner, report: pathlib.Path, label: str | None,
               source_root: pathlib.Path | None = None) -> int:
    try:
        findings = load_findings(report, source, scanner)
    except PolicyInputError as error:
        print(f"ERROR: {error}; scanner output was suppressed", file=sys.stderr)
        return 2

    if source == 'artifact' and scanner == 'trufflehog' and source_root is not None and label:
        context = validated_source_scan_root(pathlib.Path(label), source_root)
        if context is not None:
            findings = [dataclasses.replace(finding, source_archive_root=str(context)) for finding in findings]
    decisions = [decide(finding) for finding in findings]
    rejected = [decision.finding for decision in decisions if decision.rejected]
    if rejected:
        for finding in rejected:
            report_rejected(finding, label)
        return 1

    report_pass(
        source,
        scanner,
        label,
        (decision.waiver for decision in decisions if decision.waiver is not None),
    )
    return 0


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser()
    parser.add_argument("source", choices=("history", "artifact"))
    parser.add_argument("scanner", choices=("gitleaks", "trufflehog"))
    parser.add_argument("report", type=pathlib.Path)
    parser.add_argument("--label")
    parser.add_argument("--source-root", type=pathlib.Path)
    return parser.parse_args(argv)


def main(argv: list[str] | None = None) -> int:
    args = parse_args(sys.argv[1:] if argv is None else argv)
    if args.source == "artifact" and not args.label:
        print("ERROR: artifact policy requires --label", file=sys.stderr)
        return 2
    return run_policy(args.source, args.scanner, args.report, args.label, args.source_root)


if __name__ == "__main__":
    raise SystemExit(main())
