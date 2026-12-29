#!/usr/bin/env python3
"""Fetch and verify the supplied Nostalgia APK for build-time embedding.

This is a packaging tool, not a runtime downloader. The resulting APK is copied into
Gradle's asset directory and shipped inside Volt Plus. The source artifact is intentionally
kept out of Git, like the repository's other downloaded Android artifacts.
"""

import argparse
import hashlib
import io
import json
from pathlib import Path
import shutil
import subprocess
import urllib.request
import zipfile

ROOT = Path(__file__).resolve().parents[1]
APK_URL = (
    "https://github.com/JunXmas/nos-releases/releases/download/android-v1.0.5/"
    "nostalgia-android-1.0.5.apk"
)
ASSET_NAME = "nostalgia-android-1.0.5.apk"
SIZE = 42_637_930
SHA256 = "bd37c5d7eaa020813d029bc4c04726e074ac88940bc93a9d98b64e616c33eb76"
PACKAGE = "org.nostalgiamc.nosturbo"
APK_VERSION = "1.0.5"
VERSION_CODE = 34
MINECRAFT_VERSION = "26.3"
CACHE_DIR = ROOT / ".local/android/nostalgia-cache"
REQUIRED_ENTRIES = {
    "AndroidManifest.xml",
    "classes.dex",
    "lib/arm64-v8a/libhorizon_android.so",
    "assets/engine-data.zip",
}


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def _check_metadata(apk_path: Path, metadata_tool: Path | None = None) -> dict:
    """Check the identity visible in the APK, when an Android metadata tool is available."""
    tool = metadata_tool or shutil.which("aapt") or shutil.which("aapt2")
    if tool is None:
        return {}
    badging = subprocess.check_output([str(tool), "dump", "badging", str(apk_path)], text=True)
    if f"package: name='{PACKAGE}'" not in badging:
        raise ValueError(f"{apk_path.name}: unexpected Android package identity")
    if f"versionName='{APK_VERSION}'" not in badging:
        raise ValueError(f"{apk_path.name}: expected APK version {APK_VERSION}")
    if f"versionCode='{VERSION_CODE}'" not in badging:
        raise ValueError(f"{apk_path.name}: expected APK versionCode {VERSION_CODE}")
    return {"package": PACKAGE, "apk_version": APK_VERSION, "version_code": VERSION_CODE}


def verify_apk(
    apk_path: Path,
    expected_sha256: str | None = None,
    expected_size: int | None = None,
    metadata_tool: Path | None = None,
) -> dict:
    """Verify both the outer APK and the engine-data version used by the launcher."""
    expected_sha256 = SHA256 if expected_sha256 is None else expected_sha256
    expected_size = SIZE if expected_size is None else expected_size
    apk_path = Path(apk_path)
    if not apk_path.is_file():
        raise FileNotFoundError(apk_path)
    actual_size = apk_path.stat().st_size
    if actual_size != expected_size:
        raise ValueError(
            f"{apk_path.name}: expected {expected_size} bytes, got {actual_size}"
        )
    actual_sha256 = sha256_file(apk_path)
    if actual_sha256.lower() != expected_sha256.lower():
        raise ValueError(
            f"{apk_path.name}: SHA-256 mismatch: expected {expected_sha256}, got {actual_sha256}"
        )
    with zipfile.ZipFile(apk_path) as archive:
        names = set(archive.namelist())
        missing = REQUIRED_ENTRIES.difference(names)
        if missing:
            raise ValueError(f"{apk_path.name}: missing required entries: {sorted(missing)}")
        with zipfile.ZipFile(io.BytesIO(archive.read("assets/engine-data.zip"))) as engine:
            manifest_name = "horizon-resources.json"
            if manifest_name not in engine.namelist():
                raise ValueError(f"{apk_path.name}: engine data has no {manifest_name}")
            manifest = json.loads(engine.read(manifest_name))
    minecraft = manifest.get("minecraft")
    if minecraft != MINECRAFT_VERSION:
        raise ValueError(
            f"{apk_path.name}: expected Minecraft {MINECRAFT_VERSION}, got {minecraft!r}"
        )
    return {
        "file": apk_path.name,
        "size": actual_size,
        "sha256": actual_sha256,
        "minecraft": minecraft,
        **_check_metadata(apk_path, metadata_tool),
    }


def fetch_apk(
    cache_dir: Path | None = None,
    url: str = APK_URL,
    expected_sha256: str | None = None,
) -> Path:
    """Download once into the ignored build cache, verifying before it is reused."""
    expected_sha256 = SHA256 if expected_sha256 is None else expected_sha256
    destination = (cache_dir or CACHE_DIR) / ASSET_NAME
    destination.parent.mkdir(parents=True, exist_ok=True)
    if destination.is_file():
        try:
            verify_apk(destination, expected_sha256=expected_sha256)
            return destination
        except (OSError, ValueError, zipfile.BadZipFile, json.JSONDecodeError):
            destination.unlink(missing_ok=True)
    partial = destination.with_suffix(".apk.part")
    request = urllib.request.Request(url, headers={"User-Agent": "volt-plus-build/1.0"})
    with urllib.request.urlopen(request, timeout=180) as response, partial.open("wb") as out:
        shutil.copyfileobj(response, out, length=1024 * 1024)
    try:
        verify_apk(partial, expected_sha256=expected_sha256)
    except Exception:
        partial.unlink(missing_ok=True)
        raise
    partial.replace(destination)
    return destination


def stage_apk(
    assets_dir: Path,
    apk_path: Path | None = None,
    metadata_tool: Path | None = None,
) -> Path:
    """Copy the verified APK into the asset directory used by the Android Gradle build."""
    apk = Path(apk_path) if apk_path is not None else fetch_apk()
    verify_apk(apk, metadata_tool=metadata_tool)
    target = Path(assets_dir) / ASSET_NAME
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(apk, target)
    verify_apk(target, metadata_tool=metadata_tool)
    return target


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--apk", type=Path, help="Use an existing APK instead of downloading")
    parser.add_argument("--assets-dir", type=Path, help="Stage into this Android assets directory")
    parser.add_argument("--cache-dir", type=Path, default=CACHE_DIR)
    parser.add_argument("--aapt", type=Path, help="Android aapt/aapt2 used to verify package metadata")
    parser.add_argument("--url", default=APK_URL)
    parser.add_argument("--sha256", default=SHA256)
    args = parser.parse_args()
    if args.apk is not None:
        apk = args.apk
        verify_apk(apk, expected_sha256=args.sha256, metadata_tool=args.aapt)
    else:
        apk = fetch_apk(args.cache_dir, args.url, args.sha256)
    if args.assets_dir is not None:
        apk = stage_apk(args.assets_dir, apk, metadata_tool=args.aapt)
    print(json.dumps(verify_apk(apk, expected_sha256=args.sha256, metadata_tool=args.aapt), indent=2))


if __name__ == "__main__":
    main()
