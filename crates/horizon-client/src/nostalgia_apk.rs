//! Build-time-supplied Nostalgia APK preparation.
//!
//! The APK is embedded in Volt Plus as an uncompressed asset. This module verifies that
//! asset and extracts its engine-data ZIP; it never fetches the APK at runtime. Missing
//! Minecraft files are prepared by the same resumable official installer used by Volt.

use crate::{Result, official_install::{InstallProgress, InstallStage}};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::Path,
};

pub const APK_ASSET: &str = "nostalgia-android-1.0.5.apk";
pub const APK_SIZE: u64 = 42_637_930;
pub const APK_SHA256: &str = "bd37c5d7eaa020813d029bc4c04726e074ac88940bc93a9d98b64e616c33eb76";
pub const APK_VERSION: &str = "1.0.5";
pub const MINECRAFT_VERSION: &str = "26.3";
pub const DASHBOARD_LABEL: &str = "1.8.9";
pub const SOURCE_FILE: &str = "nostalgia-source.json";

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

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let partial = path.with_extension("partial");
    {
        let mut file = fs::File::create(&partial)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    fs::rename(partial, path)?;
    Ok(())
}

/// Read and validate the engine-data payload from a verified embedded APK.
pub fn engine_data_from_apk(apk: &[u8]) -> Result<Vec<u8>> {
    if apk.len() as u64 != APK_SIZE {
        return Err("The bundled Nostalgia APK has an unexpected size".into());
    }
    let digest = format!("{:x}", Sha256::digest(apk));
    if !digest.eq_ignore_ascii_case(APK_SHA256) {
        return Err("The bundled Nostalgia APK failed its SHA-256 check".into());
    }
    engine_data_from_archive(apk)
}

fn engine_data_from_archive(apk: &[u8]) -> Result<Vec<u8>> {
    let mut archive = zip::ZipArchive::new(Cursor::new(apk))?;
    for required in [
        "AndroidManifest.xml",
        "classes.dex",
        "lib/arm64-v8a/libhorizon_android.so",
        "assets/engine-data.zip",
    ] {
        if !archive.file_names().any(|name| name == required) {
            return Err(format!("The bundled Nostalgia APK is missing {required}").into());
        }
    }
    let mut engine_data = Vec::new();
    archive
        .by_name("assets/engine-data.zip")?
        .take(256 * 1024 * 1024)
        .read_to_end(&mut engine_data)?;
    let mut engine = zip::ZipArchive::new(Cursor::new(engine_data.clone()))?;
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

/// True only when both the official resources and this exact embedded source are prepared.
pub fn ready(home: &Path) -> bool {
    if !home.join("engine-data.zip").is_file() || !crate::official_install::ready(home) {
        return false;
    }
    let Ok(bytes) = fs::read(home.join(SOURCE_FILE)) else {
        return false;
    };
    serde_json::from_slice::<SourceMetadata>(&bytes).is_ok_and(|metadata| {
        metadata == SourceMetadata::supplied()
    })
}

/// Prepare missing game files from the embedded APK and Mojang's official downloads.
/// The callback may return false to cancel; completed downloads remain cached.
pub fn prepare(
    home: &Path,
    apk: &[u8],
    progress: impl Fn(InstallProgress) -> bool + Sync,
) -> Result<()> {
    if ready(home) {
        return Ok(());
    }
    if !progress(InstallProgress {
        stage: InstallStage::Metadata,
        done: 0,
        total: 0,
    }) {
        return Err("Game preparation cancelled".into());
    }
    let engine_data = engine_data_from_apk(apk)?;
    fs::create_dir_all(home)?;
    write_atomic(&home.join("engine-data.zip"), &engine_data)?;
    crate::official_install::install_controlled(home, progress)?;
    // Publish the source marker only after the complete installation has been committed.
    write_atomic(
        &home.join(SOURCE_FILE),
        &serde_json::to_vec_pretty(&SourceMetadata::supplied())?,
    )?;
    Ok(())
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
            "lib/arm64-v8a/libhorizon_android.so",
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
}
