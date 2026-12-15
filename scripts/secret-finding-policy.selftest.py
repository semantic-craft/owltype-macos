#!/usr/bin/env python3
"""Offline unit and adversarial tests for scripts/secret-finding-policy.py Mach-O gate."""

from __future__ import annotations

import base64
import importlib.util
import pathlib
import struct
import tempfile
import unittest


def _load_policy():
    path = pathlib.Path(__file__).with_name("secret-finding-policy.py")
    spec = importlib.util.spec_from_file_location("secret_finding_policy", path)
    module = importlib.util.module_from_spec(spec)
    assert spec.loader is not None
    spec.loader.exec_module(module)
    return module


POLICY = _load_policy()
SAMPLE_RAW = "A1B2C3D4" * 3  # 24 ASCII chars, synthetic non-secret pattern
JUNK_STRIDES = (4, 8, 12, 16, 20, 24, 28, 36)


def _sparse_utf16(
    raw: str,
    *,
    endian: str = "BE",
    odd: bool = False,
    strides: tuple[int, ...] = JUNK_STRIDES,
    inject_control_pairs: bool = False,
) -> bytes:
    parts = [b"\xff"] if odd else []
    for index, ch in enumerate(raw.encode("ascii")):
        pair = bytes((0, ch)) if endian == "BE" else bytes((ch, 0))
        parts.append(pair)
        junk_len = strides[index % len(strides)]
        if inject_control_pairs and index == 3 and junk_len >= 4:
            ctrl = b"\x00\x0a" if endian == "BE" else b"\x0a\x00"
            parts.append(b"\xca\x04" + ctrl + b"\xca\x04" * ((junk_len - 4) // 2))
        else:
            parts.append(b"\xca\x04" * (junk_len // 2))
    return b"".join(parts)


def _build_macho64(
    text_payload: bytes,
    cstring_payload: bytes = b"",
    data_payload: bytes = b"",
    *,
    filetype: int = 2,
    text_maxprot: int = 0x5,
    text_initprot: int = 0x5,
    text_flags: int = 0x80000400,
    include_text: bool = True,
    overlap_sections: bool = False,
    overlap_segments: bool = False,
    header_overlap_cstring: bool = False,
    include_zerofill: bool = False,
    zerofill_offset: int = 0,
) -> bytes:
    text_sects: list[tuple[str, str, bytes, int]] = []
    if include_text:
        text_sects.append(("__text", "__TEXT", text_payload, text_flags))
    if cstring_payload:
        text_sects.append(("__cstring", "__TEXT", cstring_payload, 0x2))
    segments: list[tuple[str, int, int, list[tuple[str, str, bytes, int]]]] = [
        ("__TEXT", text_maxprot, text_initprot, text_sects)
    ]
    data_sects: list[tuple[str, str, bytes, int]] = []
    if data_payload:
        data_sects.append(("__const", "__DATA", data_payload, 0x0))
    if include_zerofill:
        data_sects.append(("__bss", "__DATA", b"", 0x1))
    if data_sects or overlap_segments:
        segments.append(("__DATA", 0x3, 0x3, data_sects))

    cmd_sizes = [72 + 80 * len(sects) for _, _, _, sects in segments]
    sizeofcmds = sum(cmd_sizes)
    cursor = 32 + sizeofcmds
    if cursor % 16:
        cursor += 16 - (cursor % 16)

    body = bytearray(cursor)
    load_commands = bytearray()
    first_seg_off = cursor
    for seg_index, (segname, maxprot, initprot, sects) in enumerate(segments):
        seg_fileoff = first_seg_off if (overlap_segments and seg_index > 0) else cursor
        sect_headers = bytearray()
        for sectname, s_segname, payload, s_flags in sects:
            if (s_flags & 0xFF) == 0x1:
                s_offset = zerofill_offset
                s_size = 64
            elif header_overlap_cstring and sectname == "__cstring":
                s_offset = 16
                s_size = len(payload)
            elif overlap_sections and sectname == "__cstring":
                s_offset = max(32 + sizeofcmds, cursor - 8)
                s_size = len(payload)
            else:
                s_offset = cursor
                s_size = len(payload)
                body.extend(payload)
                cursor += len(payload)
                if cursor % 16:
                    pad = 16 - (cursor % 16)
                    body.extend(b"\xfe" * pad)
                    cursor += pad
            sect_headers.extend(
                struct.pack(
                    "<16s16sQQIIIIIIII",
                    sectname.encode("ascii").ljust(16, b"\x00"),
                    s_segname.encode("ascii").ljust(16, b"\x00"),
                    0x100000000 + s_offset,
                    s_size,
                    s_offset,
                    2,
                    0,
                    0,
                    s_flags,
                    0,
                    0,
                    0,
                )
            )
        seg_filesize = 16 if (overlap_segments and seg_index > 0) else (cursor - seg_fileoff)
        cmdsize = 72 + 80 * len(sects)
        load_commands.extend(
            struct.pack(
                "<II16sQQQQIIII",
                0x19,
                cmdsize,
                segname.encode("ascii").ljust(16, b"\x00"),
                0x100000000 + seg_fileoff,
                seg_filesize,
                seg_fileoff,
                seg_filesize,
                maxprot,
                initprot,
                len(sects),
                0,
            )
        )
        load_commands.extend(sect_headers)

    header = struct.pack(
        "<IIIIIIII",
        0xFEEDFACF,
        0x0100000C,
        0,
        filetype,
        len(segments),
        len(load_commands),
        0,
        0,
    )
    body[0:32] = header
    body[32 : 32 + len(load_commands)] = load_commands
    return bytes(body)


def _build_fat(
    slices: list[bytes],
    *,
    fat64: bool = False,
    overlap: bool = False,
    align: int = 12,
    misalign: bool = False,
) -> bytes:
    magic = 0xCAFEBABF if fat64 else 0xCAFEBABE
    entry_size = 32 if fat64 else 20
    header_size = 8 + entry_size * len(slices)
    granularity = 1 << min(align, 12)
    pad0 = (granularity - (header_size % granularity)) % granularity
    cursor = header_size + pad0
    entries = bytearray()
    payload = bytearray(b"\x00" * pad0)
    for index, blob in enumerate(slices):
        off = cursor - (16 if overlap and index > 0 else 0)
        if misalign and index == 0:
            off += 4
            payload.extend(b"\x00" * 4)
            cursor += 4
        if fat64:
            entries.extend(struct.pack(">IIQQII", 0x0100000C, index, off, len(blob), align, 0))
        else:
            entries.extend(struct.pack(">IIIII", 0x0100000C, index, off, len(blob), align))
        if not (overlap and index > 0):
            payload.extend(blob)
            cursor += len(blob)
            rem = cursor % granularity
            if rem:
                payload.extend(b"\x00" * (granularity - rem))
                cursor += granularity - rem
    return struct.pack(">II", magic, len(slices)) + bytes(entries) + bytes(payload)


class SecretFindingPolicyTests(unittest.TestCase):
    def _write_bundle_file(self, root: pathlib.Path, rel: str, content: bytes) -> pathlib.Path:
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)
        return path

    def _finding(self, path: pathlib.Path | str, **overrides) -> object:
        kwargs = dict(
            source="artifact",
            scanner="trufflehog",
            detector="SyntheticDetector",
            path=str(path),
            raw=SAMPLE_RAW,
            line=10,
            verified=False,
            decoder="UTF16",
        )
        kwargs.update(overrides)
        return POLICY.Finding(**kwargs)

    def test_normalizers_capture_decoder_v2_secret_parts_and_verification_error(self):
        single_rec = {
            "DetectorName": "TLy",
            "DecoderName": "UTF16",
            "Verified": False,
            "Raw": SAMPLE_RAW,
            "RawV2": "",
            "SecretParts": {"key": SAMPLE_RAW},
            "SourceMetadata": {"Data": {"Filesystem": {"file": "/tmp/a", "line": 42}}},
        }
        finding = POLICY.normalize_artifact_trufflehog(single_rec)
        self.assertIsNotNone(finding)
        self.assertEqual(finding.decoder, "UTF16")
        self.assertFalse(finding.has_extra_secret_parts)
        self.assertEqual(finding.verification_error, "")

        multi_rec = dict(
            single_rec,
            RawV2=f"{SAMPLE_RAW}:second",
            SecretParts={"id": SAMPLE_RAW, "secret": "second"},
            VerificationError="context deadline exceeded",
            SourceMetadata={"Data": {"Git": {"file": "a.py", "commit": "abcdef123456"}}},
        )
        hist = POLICY.normalize_history_trufflehog(multi_rec)
        self.assertIsNotNone(hist)
        self.assertEqual(hist.decoder, "UTF16")
        self.assertEqual(hist.raw_v2, f"{SAMPLE_RAW}:second")
        self.assertTrue(hist.has_extra_secret_parts)
        self.assertEqual(hist.verification_error, "context deadline exceeded")

    def test_allows_sparse_macho_be_le_helper_plugin_bundle_and_fat64(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            # BE even with interspersed \x00\x0a control pair + valid zerofill section.
            be_blob = _build_macho64(
                _sparse_utf16(SAMPLE_RAW, endian="BE", inject_control_pairs=True),
                include_zerofill=True,
            )
            main_bin = self._write_bundle_file(root, "Owltype.app/Contents/MacOS/Owltype", be_blob)
            decision = POLICY.decide(self._finding(main_bin))
            self.assertFalse(decision.rejected)
            self.assertIn("Mach-O", decision.waiver or "")

            # LE odd in Helpers + MH_BUNDLE in PlugIns + nested Contents/Library/*.app (DMG installer).
            le_blob = _build_macho64(_sparse_utf16(SAMPLE_RAW, endian="LE", odd=True), filetype=8)
            helper = self._write_bundle_file(root, "Owltype.app/Contents/Helpers/owltype-mcp", le_blob)
            plugin = self._write_bundle_file(root, "Owltype.app/Contents/PlugIns/Ext.bundle/Ext", le_blob)
            nested_dmg = self._write_bundle_file(
                root, "OwltypeInstaller.app/Contents/Library/Owltype.app/Contents/MacOS/Owltype", be_blob
            )
            self.assertFalse(POLICY.decide(self._finding(helper)).rejected)
            self.assertFalse(POLICY.decide(self._finding(plugin)).rejected)
            self.assertFalse(POLICY.decide(self._finding(nested_dmg)).rejected)

            # Universal FAT_MAGIC (32-bit) and FAT_MAGIC_64 (64-bit).
            s_a = _build_macho64(b"\xaa\xbb\xcc\xdd" * 16, filetype=6)
            s_b = _build_macho64(_sparse_utf16(SAMPLE_RAW, endian="BE"), filetype=6)
            for name, fat64 in (("Sparkle32", False), ("Sparkle64", True)):
                fat = self._write_bundle_file(
                    root,
                    f"Owltype.app/Contents/Frameworks/Sparkle.framework/Versions/B/{name}",
                    _build_fat([s_a, s_b], fat64=fat64),
                )
                self.assertFalse(POLICY.decide(self._finding(fat)).rejected)

    def test_rejects_metadata_multipart_and_verification_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            blob = _build_macho64(_sparse_utf16(SAMPLE_RAW))
            binary = self._write_bundle_file(pathlib.Path(tmp), "Owltype.app/Contents/MacOS/Owltype", blob)
            for overrides in [
                {"verified": True},
                {"verified": None},
                {"decoder": "PLAIN"},
                {"decoder": ""},
                {"source": "history"},
                {"scanner": "gitleaks"},
                {"raw": SAMPLE_RAW[:12]},
                {"raw": SAMPLE_RAW[:10] + "\n" + SAMPLE_RAW[11:]},
                {"raw_v2": f"{SAMPLE_RAW}:secret"},
                {"has_extra_secret_parts": True},
                {"verification_error": "timeout"},
            ]:
                with self.subTest(overrides=overrides):
                    self.assertTrue(POLICY.decide(self._finding(binary, **overrides)).rejected)

    def test_rejects_control_byte_chained_base64_and_cross_endian_bypasses(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            sparse = _sparse_utf16(SAMPLE_RAW)
            ctrl_le = (SAMPLE_RAW[:10] + "\n" + SAMPLE_RAW[10:]).encode("utf-16-le")
            ctrl_be = (SAMPLE_RAW[:10] + "\t" + SAMPLE_RAW[10:]).encode("utf-16-be")
            b64_le = b"X" + base64.b64encode(b"Z" + SAMPLE_RAW.encode("utf-16-le"))
            b64_url = base64.urlsafe_b64encode(b"ZZ" + SAMPLE_RAW.encode("utf-16-be"))
            escaped = "".join(f"\\u{b:04x}" for b in SAMPLE_RAW.encode("ascii")).encode("ascii")
            # Cross-endian bufLE + bufBE split inside __DATA (both k > half and k < half).
            cross_hi = SAMPLE_RAW[:15].encode("utf-16-le") + b"\xfe\xff" * 8 + SAMPLE_RAW[15:].encode("utf-16-be")
            cross_lo = SAMPLE_RAW[:7].encode("utf-16-le") + b"\xfe\xff" * 8 + SAMPLE_RAW[7:].encode("utf-16-be")

            cases = [
                ("ascii_in_cstring", _build_macho64(sparse, cstring_payload=SAMPLE_RAW.encode("ascii") + b"\x00")),
                ("utf16le_in_text", _build_macho64(SAMPLE_RAW.encode("utf-16-le"))),
                ("utf16be_in_text", _build_macho64(SAMPLE_RAW.encode("utf-16-be"))),
                ("ctrl_newline_le_in_data", _build_macho64(sparse, data_payload=ctrl_le)),
                ("ctrl_tab_be_in_data", _build_macho64(sparse, data_payload=ctrl_be)),
                ("chained_b64_utf16le_in_data", _build_macho64(sparse, data_payload=b64_le)),
                ("chained_b64url_utf16be_in_data", _build_macho64(sparse, data_payload=b64_url)),
                ("escaped_unicode_in_data", _build_macho64(sparse, data_payload=escaped)),
                ("cross_endian_hi_in_data", _build_macho64(sparse, data_payload=cross_hi)),
                ("cross_endian_lo_in_data", _build_macho64(sparse, data_payload=cross_lo)),
            ]
            for name, blob in cases:
                with self.subTest(name=name):
                    binary = self._write_bundle_file(root, f"{name}/Owltype.app/Contents/MacOS/Owltype", blob)
                    self.assertTrue(POLICY.decide(self._finding(binary)).rejected)

    def test_rejects_inline_mov_fixed_stride_and_density_violations(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            # x86_64 mov word [rbp-0x20], ch (6 bytes/char fixed stride) & ARM64 8-byte stride.
            x86_mov = b"".join(b"\x66\xc7\x45\xe0" + bytes((ch, 0)) for ch in SAMPLE_RAW.encode("ascii"))
            fixed_8 = _sparse_utf16(SAMPLE_RAW, endian="LE", strides=(6,))
            alt_2 = _sparse_utf16(SAMPLE_RAW, endian="BE", strides=(6, 10))
            run_3 = SAMPLE_RAW[:3].encode("utf-16-be") + _sparse_utf16(SAMPLE_RAW[3:])
            tight_span = _sparse_utf16(SAMPLE_RAW, strides=(2, 4, 6, 4))
            sparse = _sparse_utf16(SAMPLE_RAW)
            half_a = _sparse_utf16(SAMPLE_RAW[:12])
            half_b = _sparse_utf16(SAMPLE_RAW[12:])
            cases = [
                ("x86_mov_imm_stride6", _build_macho64(x86_mov)),
                ("fixed_stride_8", _build_macho64(fixed_8)),
                ("alternating_2_strides", _build_macho64(alt_2)),
                ("contiguous_run_3", _build_macho64(run_3)),
                ("tight_span_lt_8x", _build_macho64(tight_span)),
                ("sparse_only_in_data", _build_macho64(b"\xaa\xbb\xcc\xdd" * 16, data_payload=sparse)),
                ("sparse_in_both_text_and_data", _build_macho64(sparse, data_payload=sparse)),
                ("sparse_crossing_text_to_cstring", _build_macho64(half_a, cstring_payload=half_b)),
            ]
            for name, blob in cases:
                with self.subTest(name=name):
                    binary = self._write_bundle_file(root, f"{name}/Owltype.app/Contents/MacOS/Owltype", blob)
                    self.assertTrue(POLICY.decide(self._finding(binary)).rejected)

    def test_rejects_unsafe_macho_headers_and_path_traversal(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            sparse = _sparse_utf16(SAMPLE_RAW)
            cases = [
                ("writable_initprot", _build_macho64(sparse, text_initprot=0x7)),
                ("writable_maxprot", _build_macho64(sparse, text_maxprot=0x7)),
                ("non_pure_instructions", _build_macho64(sparse, text_flags=0x0)),
                ("no_text_section", _build_macho64(b"", cstring_payload=sparse, include_text=False)),
                ("overlapping_sections", _build_macho64(sparse, cstring_payload=b"hello\x00", overlap_sections=True)),
                ("overlapping_segments", _build_macho64(sparse, overlap_segments=True)),
                ("cstring_header_overlap", _build_macho64(sparse, cstring_payload=b"hi\x00", header_overlap_cstring=True)),
                ("zerofill_nonzero_off", _build_macho64(sparse, include_zerofill=True, zerofill_offset=64)),
                ("overlapping_fat32", _build_fat([_build_macho64(sparse), _build_macho64(b"\xaa" * 64)], overlap=True)),
                ("overlapping_fat64", _build_fat([_build_macho64(sparse), _build_macho64(b"\xaa" * 64)], fat64=True, overlap=True)),
                ("misaligned_fat", _build_fat([_build_macho64(sparse)], misalign=True)),
                ("fat_zero_slices", struct.pack(">II", 0xCAFEBABE, 0) + b"\x00" * 64),
                ("fat_mixed_bad_slice", _build_fat([_build_macho64(sparse), b"NOT_MACHO" * 16])),
                ("non_macho_blob", b"NOTMACHO" + sparse),
            ]
            for name, blob in cases:
                with self.subTest(name=name):
                    binary = self._write_bundle_file(root, f"{name}/Owltype.app/Contents/MacOS/Owltype", blob)
                    self.assertTrue(POLICY.decide(self._finding(binary)).rejected)

            valid = _build_macho64(sparse)
            # Path boundary, traversal, nested-app-in-Resources, case-insensitive resources, and symlink checks.
            for bad_rel in (
                "Owltype.app/Contents/Resources/blob",
                "Owltype.app/Contents/Resources/Evil.app/Contents/MacOS/Evil",
                "Owltype.app/Contents/Frameworks/Foo.framework/Resources/data.bin",
                "Owltype.app/Contents/Frameworks/Foo.framework/resources/data.bin",
                "OwltypeInstaller.app/Contents/Library/random.bin",
                "OwltypeInstaller.app/Contents/Library/Owltype.app/Contents/Resources/blob",
                ".app/Contents/MacOS/EmptyStem",
            ):
                with self.subTest(bad_rel=bad_rel):
                    bad_file = self._write_bundle_file(root, bad_rel, valid)
                    self.assertTrue(POLICY.decide(self._finding(bad_file)).rejected)

            outside = self._write_bundle_file(root, "outside/evil", valid)
            (root / "Owltype.app/Contents/MacOS").mkdir(parents=True, exist_ok=True)
            traversal_path = f"{root}/Owltype.app/Contents/MacOS/../../../outside/evil"
            self.assertTrue(pathlib.Path(traversal_path).is_file())
            self.assertTrue(POLICY.decide(self._finding(traversal_path)).rejected)

            # Leaf symlink AND ancestor directory symlink inside bundle.
            real_bin = self._write_bundle_file(root, "sym/Owltype.app/Contents/MacOS/OwltypeReal", valid)
            link_bin = real_bin.with_name("Owltype")
            link_bin.symlink_to(real_bin)
            self.assertTrue(POLICY.decide(self._finding(link_bin)).rejected)

            real_dir = root / "symdir_target"
            real_dir.mkdir()
            (real_dir / "Owltype").write_bytes(valid)
            sym_contents = root / "symdir/Owltype.app/Contents"
            sym_contents.mkdir(parents=True)
            (sym_contents / "MacOS").symlink_to(real_dir)
            self.assertTrue(POLICY.decide(self._finding(sym_contents / "MacOS/Owltype")).rejected)
            self.assertTrue(POLICY.decide(self._finding(root / "Owltype.app/Contents/MacOS/Missing")).rejected)

    def test_size_cap_and_lru_cache_invalidation(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            valid = _build_macho64(_sparse_utf16(SAMPLE_RAW))
            binary = self._write_bundle_file(root, "Owltype.app/Contents/MacOS/Owltype", valid)
            self.assertFalse(POLICY.decide(self._finding(binary)).rejected)
            # Overwriting with an unsafe binary invalidates the (path, size, mtime_ns) cache key.
            unsafe = _build_macho64(SAMPLE_RAW.encode("utf-16-be")) + b"\x00" * 64
            binary.write_bytes(unsafe)
            self.assertTrue(POLICY.decide(self._finding(binary)).rejected)
            # Enforcing MAX_MACHO_SCAN_BYTES rejects oversized files without reading them.
            original_cap = POLICY.MAX_MACHO_SCAN_BYTES
            try:
                POLICY.MAX_MACHO_SCAN_BYTES = 16
                capped = self._write_bundle_file(root, "Cap/Owltype.app/Contents/MacOS/Owltype", valid)
                self.assertTrue(POLICY.decide(self._finding(capped)).rejected)
            finally:
                POLICY.MAX_MACHO_SCAN_BYTES = original_cap


if __name__ == "__main__":
    unittest.main()
