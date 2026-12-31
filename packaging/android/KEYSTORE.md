# The development signing key

`volt-dev.keystore` is the key every Volt Plus build is signed with, committed on
purpose: an Android update is only accepted over an installed copy when the new APK
carries the same signature, so a fresh key per build means the player has to uninstall
first (and lose the game files). This is a development key, not a release key: the
store password is in the Gradle file, so anyone with the repository can sign an APK
that updates over it. That is acceptable for a private repository and an app that
ships from it; it would not be for a store listing.

- File: `packaging/android/volt-dev.keystore` (JKS)
- Alias: `voltdev`, store and key password: `voltdev`
- Validity: 30 years (until 2056)

## Never replace it

Replacing this file changes the signature of every future APK. Installed copies then
refuse the update ("App not installed") and have to be uninstalled first, which takes
the downloaded game with it. If it is ever lost, generate a new one, accept that one
release needs a manual uninstall, and tell players before it ships.

## Rotating it deliberately

1. Generate the replacement with `keytool -genkeypair` (RSA 2048, 10950 days).
2. Commit it under the same name.
3. Bump the versionCode as usual and warn that this build needs the old app removed.
4. Or change `applicationId` in `packaging/android/build.gradle`, which installs
   alongside instead of over the old app.

A permanent release key can still be supplied instead: set `HORIZON_ANDROID_KEYSTORE`,
`HORIZON_ANDROID_KEYSTORE_PASSWORD`, `HORIZON_ANDROID_KEY_ALIAS` and
`HORIZON_ANDROID_KEY_PASSWORD` (the workflow reads them from the
`ANDROID_KEYSTORE_BASE64` and `ANDROID_KEYSTORE_PASSWORD` secrets). When that key is
present it wins, so it must then stay the same too.
