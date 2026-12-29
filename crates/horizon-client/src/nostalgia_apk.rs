//! Build-time-supplied Nostalgia APK preparation and native-activity handoff.
//!
//! The APK is embedded in Volt Plus as an uncompressed asset. Preparation verifies
//! that exact artifact and extracts its own engine data and ARM64 runtime. It never
//! downloads a replacement runtime or runs Volt's 26.3 installer for this source.

use crate::{
    Result,
    official_install::{InstallProgress, InstallStage},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::{Component, Path, PathBuf},
};

pub const APK_ASSET: &str = "nostalgia-android-1.0.5.apk";
pub const APK_SIZE: u64 = 42_637_930;
pub const APK_SHA256: &str = "bd37c5d7eaa020813d029bc4c04726e074ac88940bc93a9d98b64e616c33eb76";
pub const APK_VERSION: &str = "1.0.5";
pub const MINECRAFT_VERSION: &str = "26.3";
pub const DASHBOARD_LABEL: &str = "1.8.9";
pub const SOURCE_FILE: &str = "nostalgia-source.json";
pub const NATIVE_LIBRARY_ENTRY: &str = "lib/arm64-v8a/libhorizon_android.so";
pub const NATIVE_LIBRARY_NAME: &str = "libhorizon_android.so";
pub const NATIVE_LIBRARY_SHA256: &str =
    "1195edd290511404f29903e488433bc8b8e3b1b6667bc2488bd912fe6682235f";
pub const LAUNCH_REQUEST_FILE: &str = "nostalgia-native-launch.json";
const MAX_ENGINE_DATA: u64 = 256 * 1024 * 1024;
const MAX_NATIVE_LIBRARY: u64 = 128 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct SourceMetadata {
    pub dashboard_label: String,
    pub apk_version: String,
    pub minecraft: String,
    pub sha256: String,
    pub size: u64,
}

impl SourceMetadata {
    fn supplied() -> Self {
        Self {
            dashboard_label: DASHBOARD_LABEL.into(),
            apk_version: APK_VERSION.into(),
            minecraft: MINECRAFT_VERSION.into(),
            sha256: APK_SHA256.into(),
            size: APK_SIZE,
        }
    }
}

/// The validated request consumed by the Android activity wrapper on the next
/// process start. Paths are private to the Volt app and are checked again at load.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct NativeLaunchRequest {
    pub app_home: PathBuf,
    pub game_home: PathBuf,
    pub library: PathBuf,
    pub library_sha256: String,
    pub edition: String,
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let partial = path.with_extension("partial");
    {
        let mut file = fs::File::create(&partial)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(partial, path)?;
    Ok(())
}

fn verify_apk(apk: &[u8]) -> Result<()> {
    if apk.len() as u64 != APK_SIZE {
        return Err("The bundled Nostalgia APK has an unexpected size".into());
    }
    let digest = format!("{:x}", Sha256::digest(apk));
    if !digest.eq_ignore_ascii_case(APK_SHA256) {
        return Err("The bundled Nostalgia APK failed its SHA-256 check".into());
    }
    Ok(())
}

fn verify_native_library_bytes(bytes: &[u8]) -> Result<()> {
    let digest = format!("{:x}", Sha256::digest(bytes));
    if !digest.eq_ignore_ascii_case(NATIVE_LIBRARY_SHA256) {
        return Err("The extracted Nostalgia native library failed its SHA-256 check".into());
    }
    Ok(())
}

fn read_entry(archive: &mut zip::ZipArchive<Cursor<&[u8]>>, name: &str, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    archive
        .by_name(name)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(format!("The bundled Nostalgia entry {name} is too large").into());
    }
    Ok(bytes)
}

fn check_archive(archive: &mut zip::ZipArchive<Cursor<&[u8]>>) -> Result<()> {
    for required in [
        "AndroidManifest.xml",
        "classes.dex",
        NATIVE_LIBRARY_ENTRY,
        "assets/engine-data.zip",
    ] {
        if !archive
            .file_names()
            .any(|name| name.is_ok_and(|name| name.as_ref() == required))
        {
            return Err(format!("The bundled Nostalgia APK is missing {required}").into());
        }
    }
    Ok(())
}

/// Read and validate the engine-data payload from a verified embedded APK.
pub fn engine_data_from_apk(apk: &[u8]) -> Result<Vec<u8>> {
    verify_apk(apk)?;
    engine_data_from_archive(apk)
}

fn engine_data_from_archive(apk: &[u8]) -> Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(apk))?;
    check_archive(&mut archive)?;
    let engine_data = read_entry(&mut archive, "assets/engine-data.zip", MAX_ENGINE_DATA)?;
    let mut engine = zip::ZipArchive::new(Cursor::new(engine_data.as_slice()))?;
    let mut manifest = String::new();
    engine.by_name("horizon-resources.json")?.read_to_string(&mut manifest)?;
    let manifest: serde_json::Value = serde_json::from_str(&manifest)?;
    if manifest["minecraft"].as_str() != Some(MINECRAFT_VERSION) {
        return Err(format!(
            "The bundled Nostalgia APK declares Minecraft {}, not {MINECRAFT_VERSION}",
            manifest["minecraft"].as_str().unwrap_or("an unknown version")
        )
        .into());
    }
    Ok(engine_data)
}

/// Extract the exact native library carried by the pinned APK.
pub fn native_library_from_apk(apk: &[u8]) -> Result<Vec<u8>> {
    verify_apk(apk)?;
    native_library_from_archive(apk)
}

fn native_library_from_archive(apk: &[u8]) -> Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(apk))?;
    check_archive(&mut archive)?;
    let library = read_entry(&mut archive, NATIVE_LIBRARY_ENTRY, MAX_NATIVE_LIBRARY)?;
    verify_native_library_bytes(&library)?;
    Ok(library)
}

pub fn native_library_path(game_home: &Path) -> PathBuf {
    game_home.join("runtime").join(NATIVE_LIBRARY_NAME)
}

/// Verify a previously extracted library before it is passed to `dlopen`.
pub fn verify_native_library(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err("The Nostalgia native library is not a regular file".into());
    }
    verify_native_library_bytes(&fs::read(path)?)
}

/// True when this exact supplied runtime and its engine data are prepared. The
/// native runtime prepares its own edition-specific resources after handoff.
pub fn ready(home: &Path) -> bool {
    if !home.join("engine-data.zip").is_file() || verify_native_library(&native_library_path(home)).is_err() {
        return false;
    }
    let Ok(bytes) = fs::read(home.join(SOURCE_FILE)) else {
        return false;
    };
    serde_json::from_slice::<SourceMetadata>(&bytes)
        .is_ok_and(|metadata| metadata == SourceMetadata::supplied())
}

/// Prepare only files supplied by the embedded APK. Edition-specific client
/// resources remain the supplied runtime's responsibility, not Volt's 26.3 installer.
pub fn prepare(
    home: &Path,
    apk: &[u8],
    progress: impl Fn(InstallProgress) -> bool + Sync,
) -> Result<()> {
    if ready(home) {
        return Ok(());
    }
    for (stage, done, total) in [
        (InstallStage::Metadata, 0, 0),
        (InstallStage::Extract, 1, 2),
        (InstallStage::Finalize, 2, 2),
    ] {
        if !progress(InstallProgress { stage, done, total }) {
            return Err("Game preparation cancelled".into());
        }
        if stage == InstallStage::Metadata {
            verify_apk(apk)?;
        }
        if stage == InstallStage::Extract {
            let engine_data = engine_data_from_archive(apk)?;
            let library = native_library_from_archive(apk)?;
            fs::create_dir_all(home)?;
            write_atomic(&home.join("engine-data.zip"), &engine_data)?;
            write_atomic(&native_library_path(home), &library)?;
        }
    }
    // Publish the source marker only after both native payloads are committed.
    write_atomic(
        &home.join(SOURCE_FILE),
        &serde_json::to_vec_pretty(&SourceMetadata::supplied())?,
    )?;
    Ok(())
}

fn set_edition(game_home: &Path) -> Result<()> {
    let path = game_home.join("android-launcher.json");
    let mut config = match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice::<serde_json::Value>(&bytes)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            serde_json::json!({})
        }
        Err(error) => return Err(error.into()),
    };
    if !config.is_object() {
        return Err("The Nostalgia launcher settings are not a JSON object".into());
    }
    config["edition"] = serde_json::Value::String(DASHBOARD_LABEL.into());
    write_atomic(&path, &serde_json::to_vec_pretty(&config)?)
}

/// Arm a one-shot handoff to the supplied native activity. The request remains
/// present while that activity runs and is cleared when Android destroys it.
pub fn request_launch(app_home: &Path, game_home: &Path) -> Result<NativeLaunchRequest> {
    if has_parent_component(game_home)
        || !game_home.starts_with(&app_home.join("nostalgia-1.8.9"))
    {
        return Err("The Nostalgia launch home is outside the isolated source directory".into());
    }
    let library = native_library_path(game_home);
    verify_native_library(&library)?;
    let request = NativeLaunchRequest {
        app_home: app_home.to_path_buf(),
        game_home: game_home.to_path_buf(),
        library,
        library_sha256: NATIVE_LIBRARY_SHA256.into(),
        edition: DASHBOARD_LABEL.into(),
    };
    set_edition(game_home)?;
    // Reuse the same validation as the activity wrapper before publishing it.
    validate_request(&request, app_home)?;
    write_atomic(
        &app_home.join(LAUNCH_REQUEST_FILE),
        &serde_json::to_vec_pretty(&request)?,
    )?;
    Ok(request)
}

fn has_parent_component(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::ParentDir))
}

fn validate_request(request: &NativeLaunchRequest, app_home: &Path) -> Result<()> {
    if request.app_home != app_home || has_parent_component(&request.game_home) {
        return Err("The Nostalgia launch request has an invalid app home".into());
    }
    let isolated = app_home.join("nostalgia-1.8.9");
    if !request.game_home.starts_with(&isolated)
        || request.edition != DASHBOARD_LABEL
        || request.library_sha256 != NATIVE_LIBRARY_SHA256
        || request.library != native_library_path(&request.game_home)
    {
        return Err("The Nostalgia launch request does not match the pinned 1.8.9 runtime".into());
    }
    for path in [&request.game_home, &request.library] {
        let metadata = fs::symlink_metadata(path)?;
        if metadata.file_type().is_symlink() {
            return Err("The Nostalgia launch path must not be a symbolic link".into());
        }
    }
    let canonical_app = fs::canonicalize(app_home)?;
    let canonical_game = fs::canonicalize(&request.game_home)?;
    if !canonical_game.starts_with(&canonical_app.join("nostalgia-1.8.9")) {
        return Err("The Nostalgia launch home escapes its isolated directory".into());
    }
    verify_native_library(&request.library)?;
    Ok(())
}

/// Read and fully validate a request using the activity's original private path.
pub fn load_request(app_home: &Path) -> Option<NativeLaunchRequest> {
    let bytes = fs::read(app_home.join(LAUNCH_REQUEST_FILE)).ok()?;
    let request = serde_json::from_slice::<NativeLaunchRequest>(&bytes).ok()?;
    validate_request(&request, app_home).ok()?;
    Some(request)
}

pub fn clear_request(app_home: &Path) {
    let _ = fs::remove_file(app_home.join(LAUNCH_REQUEST_FILE));
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write as _;

    fn archive(manifest: &str) -> Vec<u8> {
        let mut engine = zip::ZipWriter::new(Cursor::new(Vec::new()));
        engine
            .start_file("horizon-resources.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        engine.write_all(manifest.as_bytes()).unwrap();
        let engine = engine.finish().unwrap().into_inner();
        let mut apk = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for name in [
            "AndroidManifest.xml",
            "classes.dex",
            NATIVE_LIBRARY_ENTRY,
        ] {
            apk.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            apk.write_all(b"fixture").unwrap();
        }
        apk.start_file("assets/engine-data.zip", zip::write::SimpleFileOptions::default())
            .unwrap();
        apk.write_all(&engine).unwrap();
        apk.finish().unwrap().into_inner()
    }

    #[test]
    fn reads_engine_data_and_checks_its_declared_version() {
        let apk = archive(r#"{"minecraft":"26.3"}"#);
        assert!(!engine_data_from_archive(&apk).unwrap().is_empty());
        let wrong = archive(r#"{"minecraft":"1.8.9"}"#);
        assert!(engine_data_from_archive(&wrong).is_err());
    }

    #[test]
    fn rejects_an_apk_with_the_wrong_outer_identity() {
        assert!(engine_data_from_apk(b"not the supplied APK").is_err());
    }

    #[test]
    fn source_marker_records_the_real_artifact_versions() {
        let metadata = SourceMetadata::supplied();
        assert_eq!(metadata.dashboard_label, "1.8.9");
        assert_eq!(metadata.apk_version, "1.0.5");
        assert_eq!(metadata.minecraft, "26.3");
    }

    #[test]
    fn native_library_hash_is_pinned_to_the_supplied_apk() {
        assert_eq!(NATIVE_LIBRARY_SHA256.len(), 64);
        assert!(native_library_from_archive(&archive(r#"{"minecraft":"26.3"}"#)).is_err());
    }
}
