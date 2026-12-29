# The Volt source switch

The dashboard opens with a **Volt version** switch at the top of the Play screen. It picks which
engine the Play button boots, and it is remembered in `android-launcher.json` as `volt_version`.
The persisted values are `"current"`, `"legacy"`, and `"nostalgia"`; a missing value means
`"current"`.

| Switch label | Engine | Updates | Prepared game directory |
| --- | --- | --- | --- |
| `1.2.3` (Latest) | bundled Starling runtime (`rust_handoff`) | follows GitHub releases through the in-app updater | Starling's shared folder (`Starling`, `StarlingDev`, `StarlingPreview`), or the private `files` home when storage is not granted |
| `1.1.4` (Frozen) | the old in-process Volt engine (`official_install` + `game_launch`) | never checks, never installs, never prompts | `VoltLegacy` beside Starling's folder on shared storage (`StarlingLegacy`/`StarlingDevLegacy` for a dev or preview install), `profiles/profile-N` for a non-zero profile, else app-private `files/volt-legacy` |
| `1.8.9` (Embedded APK 1.0.5) | the in-process Volt engine using the verified engine data from the embedded Nostalgia APK | frozen; no updater | app-private `files/nostalgia-1.8.9`, with `profiles/profile-N` for a non-zero profile |

## The exact 1.8.9 label and artifact identity

The third dashboard segment is deliberately labeled exactly **`1.8.9`**. That label is a dashboard
alias, not an assertion that the supplied artifact identifies itself as version 1.8.9. The pinned
source artifact is `nostalgia-android-1.0.5.apk`: Android package `org.nostalgiamc.nosturbo`,
APK version `1.0.5` (versionCode 34), and engine data declaring Minecraft `26.3`.
Its SHA-256 is
`bd37c5d7eaa020813d029bc4c04726e074ac88940bc93a9d98b64e616c33eb76` and its size is
42,637,930 bytes. The source metadata is retained in the prepared directory as
`nostalgia-source.json`; the secondary switch caption also keeps `Embedded APK 1.0.5` visible.

## Source-specific directories and memory

Each source keeps its own game directory, so worlds, mods, packs, screenshots, and prepared engine
inputs of one source never land in another:

- **1.2.3** uses the Starling shared folder resolved by `StarlingActivity.sharedFolder()`. That
  folder is the one the bundled runtime itself reads, so mods and packs installed for the current
  build keep working.
- **1.1.4** uses `VoltLegacy`, a real folder created on demand beside Starling's own folder, so it
  shows up in a file manager instead of hiding inside the app. Without shared storage it falls back
  to the app-private `files/volt-legacy`. Either way Starling never touches it.
- **1.8.9** uses the app-private `files/nostalgia-1.8.9` directory. It does not use Starling's
  shared folder or the old Volt directory, and its `.local/horizon-client/26.3` prepared installation
  is independent of the other sources. Android's process-wide download cache may be reused for the
  same hash-verified Mojang files; it is not a shared game/settings directory.

The launcher process and its account/skin cache are still shared. Only one engine is resident at a
time; switching sources does not restart or migrate worlds. Settings carry over once between the
current and old Volt directories using the existing non-destructive preference adoption. The
Nostalgia directory has its own prepared game settings rather than sharing Starling's files.

## Nostalgia Play preparation and direct launch

The supplied APK is fetched and verified by GitHub Actions and by the Android build's
`tools/fetch_nostalgia_apk.py` step. It is copied into the ignored Android staging directory as
`assets/nostalgia-android-1.0.5.apk`, marked uncompressed by Gradle, and embedded directly in the
Volt Plus APK. It is not committed to Git and is not downloaded or installed as another app at
runtime.

Selecting `1.8.9` and tapping Play reads that embedded asset, verifies its outer hash/size and
required entries, and checks the nested `horizon-resources.json` for Minecraft `26.3`. Play extracts
its `assets/engine-data.zip` into the Nostalgia private home and uses the existing resumable
`official_install` flow to prepare missing Minecraft files from Mojang's official endpoints. When
preparation finishes, the same Play request continues into the existing direct in-process
`game_launch` handoff. It does not start the Nostalgia `HorizonActivity`, send a launcher intent,
open the Nostalgia dashboard, or require a second Play tap.

## Updates

`updater::set_updates_enabled(false)` is called for the frozen Legacy and Nostalgia selections. It
disables the automatic startup check, the manual check, the full-screen update prompt and the About
card's update button. Selecting `1.2.3` turns updates back on immediately. The Nostalgia source is
never silently updated to a different artifact; changing the pinned APK requires a deliberate build
change and a new verified hash.

## Where the code lives

- `crates/horizon-client/src/android/catalog.rs`: `VoltVersion`, `Config::volt_version`,
  `Config::shared_home`, `Config::game_home`, `Config::nostalgia_root`, and preference adoption.
- `crates/horizon-client/src/android/launcher_pages.rs`: the three-segment switch,
  `Action::SelectVoltVersion`, source captions, and the About card's frozen state.
- `crates/horizon-client/src/android/launcher.rs`: `installed_for_display` and the Play flow, which
  boots Starling for `1.2.3` and the in-process engine for `1.1.4` and `1.8.9` (replays use the
  in-process engine).
- `crates/horizon-client/src/nostalgia_apk.rs`: embedded APK verification, engine-data extraction,
  source metadata, and resumable preparation.
- `tools/fetch_nostalgia_apk.py`, `tools/android_build.py`, and
  `packaging/android/build.gradle`: Actions/build-time fetch, verification, staging, and embedding.
- `.github/workflows/fetch-supplied-nostalgia-apk.yml`: the explicit Actions fetch and verified
  workflow artifact.
- `crates/horizon-client/src/android/updater.rs`: `set_updates_enabled` and `updates_enabled`.
