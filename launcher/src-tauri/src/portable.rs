//! Versioned installations are published only after verifying the complete release archive.
use crate::{
    error::{Error, Result},
    paths,
};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::AsyncWriteExt;

pub fn studio_root() -> PathBuf {
    paths::obs_dir().join("studio-32.0.4")
}
pub fn tool(name: &str) -> PathBuf {
    paths::obs_dir()
        .join("tools-8.0.1/ffmpeg-8.0.1-essentials_build/bin")
        .join(format!("{name}.exe"))
}

async fn install(dir: PathBuf, url: &str, digest: &str) -> Result<()> {
    let stage = dir.with_extension("installing");
    if stage.exists() {
        tokio::fs::remove_dir_all(&stage).await?;
    }
    tokio::fs::create_dir_all(&stage).await?;
    let archive = stage.join("release.zip");
    let mut response = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()?
        .get(url)
        .send()
        .await?
        .error_for_status()?;
    let mut hash = Sha256::new();
    let mut file = tokio::fs::File::create(&archive).await?;
    let mut size = 0;
    while let Some(chunk) = response.chunk().await? {
        size += chunk.len();
        if size > 512 * 1024 * 1024 {
            return Err(Error::Invalid("oversized release".into()));
        }
        hash.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.sync_all().await?;
    drop(file);
    if hex::encode(hash.finalize()) != digest {
        return Err(Error::Invalid("release digest mismatch".into()));
    }
    tokio::task::spawn_blocking(move || -> Result<()> {
        zip::ZipArchive::new(std::fs::File::open(&archive)?)
            .and_then(|mut zip| zip.extract(&stage))
            .map_err(|e| Error::Invalid(e.to_string()))?;
        std::fs::remove_file(archive)?;
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        std::fs::rename(stage, dir)?;
        Ok(())
    })
    .await
    .map_err(|e| Error::Invalid(e.to_string()))?
}

pub async fn prepare() -> Result<PathBuf> {
    if !cfg!(windows) {
        return Ok(Path::new(if cfg!(target_os = "macos") {
            "/Applications/OBS.app/Contents/MacOS/OBS"
        } else {
            "obs"
        })
        .into());
    }
    let exe = studio_root().join("bin/64bit/obs64.exe");
    if !exe.is_file()
        || !studio_root()
            .join("obs-plugins/64bit/obs-websocket.dll")
            .is_file()
    {
        install(studio_root(),"https://github.com/obsproject/obs-studio/releases/download/32.0.4/OBS-Studio-32.0.4-Windows-x64.zip","fd367a7f156319426f1a600720c1288ad0011da168dff41e0f94dbb18cc1dc0f").await?;
    }
    if !tool("ffmpeg").is_file() || !tool("ffprobe").is_file() {
        install(paths::obs_dir().join("tools-8.0.1"),"https://github.com/GyanD/codexffmpeg/releases/download/8.0.1/ffmpeg-8.0.1-essentials_build.zip","e2aaeaa0fdbc397d4794828086424d4aaa2102cef1fb6874f6ffd29c0b88b673").await?;
    }
    Ok(exe)
}
