#!/usr/bin/env python3
"""Fetch and stage the official Nostalgia Android APK into Volt+'s Gradle assets.

The dashboard's third version option (1.8.9, played by Nos Turbo) needs the exact official
release APK shipped inside the Volt Plus APK as a bundled asset
(`assets/nostalgia-android-1.0.5.apk`); it is installed on the phone by
`NostalgiaBundled.java` on first use, after which Play opens its game activity directly.
Nothing is downloaded at runtime here — the engine downloads the 1.8.9 game files on first
entry when they are missing.

Like `tools/fetch_starling_apk.py`, the bytes are pinned: the file is downloaded from the
official `JunXmas/nos-releases` GitHub release, its size and SHA-256 must match the pinned
digest below (the same digest the Java installer re-verifies on the phone), and only then is
it copied into the Gradle assets staging directory. The APK is never committed to Git
(`*.apk` is ignored); it is build output under `.local/`.

To bundle a different Nostalgia release later, update `RELEASE_TAG`, `FILENAME`, `SIZE` and
`SHA256` here and the matching constants in `NostalgiaBundled.java` together. A local file can
be supplied with `--apk` / `VOLT_NOSTALGIA_APK`, but it must be the pinned official bytes: the
phone-side installer refuses anything else.
"""
import argparse
import hashlib
import os
import shutil
import time
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
RELEASE_TAG = 'android-v1.0.5'
RELEASE_BASE_URL = f'https://github.com/JunXmas/nos-releases/releases/download/{RELEASE_TAG}'
FILENAME = 'nostalgia-android-1.0.5.apk'
DROPIN_DIR = ROOT / '.local/android/nostalgia-override'

# Verified size and SHA-256 of the official android-v1.0.5 release asset
# (JunXmas/nos-releases). Must match NostalgiaBundled.BUNDLED_SHA256 / BUNDLED_SIZE.
SIZE = 42637930
SHA256 = 'bd37c5d7eaa020813d029bc4c04726e074ac88940bc93a9d98b64e616c33eb76'


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open('rb') as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b''):
            digest.update(chunk)
    return digest.hexdigest()


def verify_pinned_apk(apk_path: Path) -> None:
    actual_size = apk_path.stat().st_size
    if actual_size != SIZE:
        raise ValueError(
            f"{apk_path.name}: expected {SIZE} bytes for Nostalgia {RELEASE_TAG}, got {actual_size}"
        )
    actual_sha = sha256_file(apk_path)
    if actual_sha != SHA256:
        raise ValueError(
            f"{apk_path.name}: SHA-256 mismatch for Nostalgia {RELEASE_TAG}: "
            f"expected {SHA256}, got {actual_sha}"
        )


def download_apk(cache_dir: Path | None = None) -> Path:
    target_dir = cache_dir or (ROOT / '.local/android/nostalgia-cache' / RELEASE_TAG)
    target_dir.mkdir(parents=True, exist_ok=True)
    destination = target_dir / FILENAME
    if destination.is_file():
        try:
            verify_pinned_apk(destination)
            return destination
        except ValueError:
            destination.unlink(missing_ok=True)
    url = f"{RELEASE_BASE_URL}/{FILENAME}"
    partial = destination.with_suffix('.apk.part')
    last_error: Exception | None = None
    for attempt in range(3):
        try:
            request = urllib.request.Request(url, headers={'User-Agent': 'volt-plus-build/1.0'})
            with urllib.request.urlopen(request, timeout=300) as response, partial.open('wb') as out:
                shutil.copyfileobj(response, out, length=1024 * 1024)
            verify_pinned_apk(partial)
            partial.replace(destination)
            return destination
        except Exception as error:  # retry transient network failures like the Gradle step does
            last_error = error
            partial.unlink(missing_ok=True)
            if attempt < 2:
                time.sleep(15 * (attempt + 1))
    raise RuntimeError(f"Could not download the pinned Nostalgia APK from {url}: {last_error}")


def discover_local_override() -> Path | None:
    """Discover an optional drop-in copy of the pinned APK before downloading it."""
    env_any = os.environ.get('VOLT_NOSTALGIA_APK')
    if env_any:
        path = Path(env_any)
        if not path.is_file():
            raise FileNotFoundError(f'VOLT_NOSTALGIA_APK does not exist: {path}')
        return path
    for candidate in (DROPIN_DIR / FILENAME, DROPIN_DIR / 'nostalgia.apk'):
        if candidate.is_file():
            return candidate
    return None


def remove_staged(assets_dir: Path) -> None:
    """Remove a previously staged Nostalgia asset (e.g. for a non-arm64 build)."""
    (assets_dir / FILENAME).unlink(missing_ok=True)


def fetch_and_stage(
    assets_dir: Path | None = None,
    apk_override: Path | None = None,
    cache_dir: Path | None = None,
) -> dict:
    target_assets = assets_dir or (ROOT / '.local/android/gradle-assets')
    target_assets.mkdir(parents=True, exist_ok=True)
    destination = target_assets / FILENAME
    if destination.is_file():
        try:
            verify_pinned_apk(destination)
            return {'apk': str(destination), 'asset': FILENAME, 'path': str(destination), 'size': SIZE}
        except ValueError:
            destination.unlink(missing_ok=True)
    source = apk_override or discover_local_override() or download_apk(cache_dir=cache_dir)
    verify_pinned_apk(source)
    partial = destination.with_suffix('.apk.part')
    shutil.copyfile(source, partial)
    try:
        verify_pinned_apk(partial)
    except Exception:
        partial.unlink(missing_ok=True)
        raise
    partial.replace(destination)
    return {'apk': str(source), 'asset': FILENAME, 'path': str(destination), 'size': SIZE}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--apk', type=Path, help='Local copy of the pinned Nostalgia APK (skips download)')
    parser.add_argument('--assets-dir', type=Path, help='Destination assets directory')
    parser.add_argument('--cache-dir', type=Path, help='Download cache directory')
    args = parser.parse_args()
    result = fetch_and_stage(
        assets_dir=args.assets_dir,
        apk_override=args.apk,
        cache_dir=args.cache_dir,
    )
    print(
        f"Staged Nostalgia ({result['apk']}): assets/{result['asset']} "
        f"({result['size']} bytes, SHA-256 verified)",
        flush=True,
    )


if __name__ == '__main__':
    main()
