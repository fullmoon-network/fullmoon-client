//! Non-destructive exports. Accept an index key and a bounded edit decision,
//! never a file path, codec name or raw command-line flag from the webview.
use crate::{
    clips,
    error::{Error, Result},
    model::{Clip, Marker},
    paths, share,
};
use serde::Deserialize;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
};
use tauri::Manager;

#[derive(Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Codec {
    H264,
    Hevc,
    Av1,
}
#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Edit {
    pub id: String,
    pub start: f64,
    pub end: f64,
    pub cap: u32,
    pub codec: Codec,
}

impl Edit {
    fn validate(&self, length: f64) -> Result<()> {
        if !matches!(self.cap, 8 | 10 | 25 | 300)
            || !(0.25..=600.).contains(&(self.end - self.start))
            || self.start < 0.
            || self.end > length + 0.05
        {
            return Err(Error::Invalid("invalid trim or size".into()));
        }
        Ok(())
    }
    pub fn events(&self, clip: &Clip) -> Vec<Marker> {
        clip.events
            .iter()
            .filter(|m| (self.start..=self.end).contains(&m.offset_s))
            .take(50)
            .map(|m| Marker {
                kind: m.kind.clone(),
                offset_s: m.offset_s - self.start,
            })
            .collect()
    }
    fn args(&self, source: &Path, temp: &Path, rate: u32, pass: u8, log: &Path) -> Vec<OsString> {
        let mut args = Vec::new();
        let mut add = |opts: &[&str]| args.extend(opts.iter().map(OsString::from));
        add(&[
            "-hide_banner",
            "-loglevel",
            "error",
            "-nostdin",
            "-y",
            "-threads",
            "2",
            "-filter_threads",
            "1",
            "-ss",
            &format!("{:.3}", self.start),
            "-i",
        ]);
        args.push(source.as_os_str().into());
        let mut add = |opts: &[&str]| args.extend(opts.iter().map(OsString::from));
        let height = if rate < 800 {
            360
        } else if rate < 1600 {
            540
        } else if rate < 3500 {
            720
        } else {
            1080
        };
        add(&["-t",&format!("{:.3}",self.end-self.start),"-map","0:v:0","-map","0:a:0?","-map_metadata","-1","-vf",&format!("scale=w='min(iw,1920)':h='min(ih,{height})':force_original_aspect_ratio=decrease:force_divisible_by=2"),"-pix_fmt","yuv420p"]);
        match self.codec {
            Codec::H264 => add(&["-c:v", "libx264", "-preset", "medium"]),
            Codec::Hevc => add(&[
                "-c:v",
                "libx265",
                "-preset",
                "fast",
                "-tag:v",
                "hvc1",
                "-x265-params",
                "pools=2:frame-threads=1",
            ]),
            Codec::Av1 => add(&["-c:v", "libaom-av1", "-cpu-used", "7", "-row-mt", "1"]),
        }
        add(&["-threads", "2"]);
        if pass > 0 {
            add(&[
                "-b:v",
                &format!("{rate}k"),
                "-pass",
                &pass.to_string(),
                "-passlogfile",
            ]);
            args.push(log.as_os_str().into());
        } else {
            let crf = match self.codec {
                Codec::H264 => "20",
                Codec::Hevc => "24",
                Codec::Av1 => "31",
            };
            add(&[
                "-crf",
                crf,
                "-maxrate",
                &format!("{rate}k"),
                "-bufsize",
                &format!("{rate}k"),
            ]);
            if self.codec == Codec::Av1 {
                add(&["-b:v", &format!("{rate}k")]);
            }
        }
        if pass == 1 {
            args.push("-an".into());
        } else {
            args.extend(["-c:a", "aac", "-ac", "2", "-b:a", "112k"].map(OsString::from));
        }
        args.extend(["-movflags", "+faststart", "-f", "mp4"].map(OsString::from));
        args.push(temp.as_os_str().into());
        args
    }
}

pub async fn master(id: &str) -> Result<(Clip, PathBuf)> {
    let clip = clips::find_clip(id).await?;
    let path = clips::checked_path(&clip.path).await?;
    if !matches!(
        path.extension().and_then(|s| s.to_str()),
        Some("mp4" | "webm" | "mkv" | "mov" | "m4v" | "flv" | "avi" | "ts")
    ) {
        return Err(Error::Invalid("not a video".into()));
    }
    Ok((clip, path))
}
#[tauri::command]
pub async fn clips_preview(app: tauri::AppHandle, id: String) -> Result<String> {
    let (_, path) = master(&id).await?;
    app.asset_protocol_scope()
        .allow_file(&path)
        .map_err(|e| Error::Invalid(e.to_string()))?;
    Ok(path.to_string_lossy().into_owned())
}

static WORKER: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub async fn render(edit: &Edit) -> Result<(Clip, PathBuf)> {
    let _worker = WORKER.lock().await;
    crate::performance::idle().await;
    let (clip, input) = master(&edit.id).await?;
    let settings = clips::load_settings().await;
    let length = clips::probe_duration(&settings, &input)
        .await
        .ok_or_else(|| Error::Invalid("unreadable video".into()))?;
    edit.validate(length)?;
    let dir = paths::clips_dir();
    let id = uuid::Uuid::new_v4().simple().to_string();
    let scratch = TempDir(dir.join(format!(".encode-{id}")));
    tokio::fs::create_dir(&scratch.0).await?;
    let output = scratch.0.join("export.mp4");
    let ffmpeg = clips::tool_for(&settings, "ffmpeg");
    let limit = u64::from(edit.cap) * 1_000_000;
    let budget = limit as f64 * 0.94 * 0.008 / (edit.end - edit.start) - 112.;
    if budget < 80. {
        return Err(Error::Invalid("trim shorter".into()));
    }
    let mut rate = budget.min(10000.) as u32;
    for _ in 0..3 {
        let passes: &[u8] = if edit.codec == Codec::H264 && rate < 6000 {
            &[1, 2]
        } else {
            &[0]
        };
        for &pass in passes {
            share::run_job(&ffmpeg, &input, &output, &dir, None, |src, tmp| {
                edit.args(src, tmp, rate, pass, &scratch.0.join("stats"))
            })
            .await?;
        }
        let bytes = tokio::fs::metadata(&output).await?.len();
        if bytes <= limit {
            let dest = dir.join(format!("edit-{id}.mp4"));
            tokio::fs::rename(output, &dest).await?;
            return Ok((clip, dest));
        }
        rate = (rate as f64 * 0.92 * limit as f64 / bytes as f64) as u32;
    }
    Err(Error::Invalid("trim shorter".into()))
}
#[tauri::command]
pub async fn clips_export(edit: Edit) -> Result<Clip> {
    let (master, output) = render(&edit).await?;
    let id = output.file_stem().unwrap().to_string_lossy().into_owned();
    clips::register(
        &clips::load_settings().await,
        id,
        output,
        None,
        edit.events(&master),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates() {
        let mut edit = Edit {
            id: "clip".into(),
            start: 1.,
            end: 4.,
            cap: 8,
            codec: Codec::H264,
        };
        assert!(edit.validate(5.).is_ok());
        assert!(edit.validate(3.).is_err());
        edit.start = f64::NAN;
        assert!(edit.validate(5.).is_err());
    }
    #[tokio::test]
    #[ignore = "needs real recording in isolated FULLMOON_DATA_ROOT"]
    async fn real_trim() {
        let id = std::env::var("CLIP_ID").unwrap();
        let (_, path) = master(&id).await.unwrap();
        let original = tokio::fs::read(&path).await.unwrap();
        let end=crate::clips::find_clip(&id).await.unwrap().duration_sec.unwrap()-0.5;
        for cap in [8, 10, 25, 300] {
            let out = clips_export(Edit {
                id: id.clone(),
                start: 0.5,
                end,
                cap,
                codec: Codec::H264,
            })
            .await
            .unwrap();
            assert!(out.size_bytes <= u64::from(cap) * 1_000_000);
            assert!((out.duration_sec.unwrap() - (end-0.5)).abs() < 0.1);
            println!("cap {cap}: {out:?}");
        }
        assert_eq!(original, tokio::fs::read(path).await.unwrap());
    }
}
