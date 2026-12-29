"""Offline tests for the build-time Nostalgia APK embedding path."""

from __future__ import annotations

import hashlib
import importlib.util
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import zipfile

ROOT = Path(__file__).resolve().parents[1]


def _load_tool(name: str):
    spec = importlib.util.spec_from_file_location(name, ROOT / "tools" / f"{name}.py")
    module = importlib.util.module_from_spec(spec)
    assert spec and spec.loader
    spec.loader.exec_module(module)
    return module


nostalgia = _load_tool("fetch_nostalgia_apk")
fetch_starling = _load_tool("fetch_starling_apk")


def _zip_bytes(files: dict[str, bytes]) -> bytes:
    output = io.BytesIO()
    with zipfile.ZipFile(output, "w", compression=zipfile.ZIP_DEFLATED) as archive:
        for name, data in files.items():
            archive.writestr(name, data)
    return output.getvalue()


def _fixture_apk(minecraft: str = "26.3") -> bytes:
    engine = _zip_bytes({"horizon-resources.json": json.dumps({"minecraft": minecraft}).encode()})
    return _zip_bytes({
        "AndroidManifest.xml": b"fixture manifest",
        "classes.dex": b"fixture dex",
        "lib/arm64-v8a/libhorizon_android.so": b"fixture native library",
        "assets/engine-data.zip": engine,
    })


class NostalgiaApkBundleTests(unittest.TestCase):
    def _verify(self, path: Path, **kwargs):
        payload = path.read_bytes()
        with patch.object(nostalgia, "_check_metadata", return_value={
            "package": nostalgia.PACKAGE,
            "apk_version": nostalgia.APK_VERSION,
        }):
            return nostalgia.verify_apk(
                path,
                expected_size=len(payload),
                expected_sha256=hashlib.sha256(payload).hexdigest(),
                **kwargs,
            )

    def test_verified_fixture_records_real_source_versions(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / nostalgia.ASSET_NAME
            path.write_bytes(_fixture_apk())
            report = self._verify(path)
            self.assertEqual(report["minecraft"], "26.3")
            self.assertEqual(report["apk_version"], "1.0.5")
            self.assertEqual(report["package"], "org.nostalgiamc.nosturbo")

    def test_hash_mismatch_is_rejected(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "fixture.apk"
            payload = _fixture_apk()
            path.write_bytes(payload)
            with self.assertRaisesRegex(ValueError, "SHA-256 mismatch"):
                nostalgia.verify_apk(path, expected_size=len(payload), expected_sha256="0" * 64)

    def test_engine_data_cannot_claim_a_different_minecraft_version(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "fixture.apk"
            payload = _fixture_apk("1.8.9")
            path.write_bytes(payload)
            with self.assertRaisesRegex(ValueError, "expected Minecraft 26.3"):
                self._verify(path)

    def test_staging_copies_the_verified_apk_as_an_asset(self) -> None:
        payload = _fixture_apk()
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            source = root / "source.apk"
            source.write_bytes(payload)
            with patch.object(nostalgia, "SIZE", len(payload)), patch.object(
                nostalgia, "SHA256", hashlib.sha256(payload).hexdigest()
            ), patch.object(nostalgia, "_check_metadata", return_value={}):
                staged = nostalgia.stage_apk(root / "assets", source)
            self.assertEqual(staged.name, nostalgia.ASSET_NAME)
            self.assertEqual(staged.read_bytes(), payload)

    def test_starling_cleanup_preserves_the_nostalgia_asset(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            assets = root / ".local/android/gradle-assets"
            assets.mkdir(parents=True)
            embedded = assets / nostalgia.ASSET_NAME
            embedded.write_bytes(b"embedded fixture")
            stale = assets / "old-starling.zip"
            stale.write_bytes(b"stale")
            with patch.object(fetch_starling, "ROOT", root):
                fetch_starling.clean_staged_starling_assets(assets)
            self.assertEqual(embedded.read_bytes(), b"embedded fixture")
            self.assertFalse(stale.exists())

    def test_android_build_and_gradle_keep_the_apk_embedded(self) -> None:
        build = (ROOT / "tools/android_build.py").read_text(encoding="utf-8")
        gradle = (ROOT / "packaging/android/build.gradle").read_text(encoding="utf-8")
        workflow = (ROOT / ".github/workflows/fetch-supplied-nostalgia-apk.yml").read_text(encoding="utf-8")
        self.assertIn("fetch_nostalgia_apk.stage_apk", build)
        self.assertIn("metadata_tool", build)
        self.assertIn("noCompress += ['mp4', 'apk']", gradle)
        self.assertIn("Upload the verified APK for packaging", workflow)
        self.assertIn("supplied-nostalgia-android-1-0-5", workflow)


if __name__ == "__main__":
    unittest.main()
