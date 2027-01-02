//! Non-destructive exports. Accept an index key and a bounded edit decision,
//! never a file path, codec name or raw command-line flag from the webview.
use crate::{
    clips,
    error::{clip_ui_error, Error, Result},
    model::{Clip, Marker},
    paths, share,
};
use serde::{Deserialize, Serialize};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};
use tauri::Manager;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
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
fn native_asset_media_supported() -> bool {
    // Tauri 2.11 does not ship the Linux GStreamer plugin that teaches
    // GStreamer how to open `asset://`. Skip the doomed native load there so
    // the UI moves straight to the cached Blob-URL proxy.
    !cfg!(target_os = "linux")
}

#[tauri::command]
pub async fn clips_preview(app: tauri::AppHandle, id: String) -> Result<String> {
    if !native_asset_media_supported() {
        return Err(Error::Invalid(
            "WebKitGTK uses the cached preview proxy".into(),
        ));
    }
    let (_, path) = master(&id).await.map_err(clip_ui_error)?;
    app.asset_protocol_scope()
        .allow_file(&path)
        .map_err(|e| clip_ui_error(Error::Invalid(e.to_string())))?;
    Ok(path.to_string_lossy().into_owned())
}

/// Serve the cached preview as raw IPC bytes instead of an `asset://` URL.
/// WebKitGTK in Tauri 2.11 has no GStreamer handler for custom schemes, so
/// `<video src="asset://...">` fails on Linux. A same-origin Blob URL built
/// from these bounded preview bytes plays with the stock VP8/Opus plugins.
#[tauri::command]
pub async fn clips_preview_proxy(id: String) -> Result<tauri::ipc::Response> {
    let bytes = preview_proxy_bytes(&id).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[derive(Debug, Serialize, Deserialize, PartialEq, Eq)]
struct PreviewStamp {
    len: u64,
    modified_ns: u64,
}

static PREVIEW: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn preview_args(source: &Path, output: &Path) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-threads",
        "2",
        "-filter_threads",
        "1",
        "-i",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    args.push(source.as_os_str().into());
    args.extend(
        [
            "-map",
            "0:v:0",
            "-map",
            "0:a:0?",
            "-map_metadata",
            "-1",
            "-vf",
            "scale=w='min(iw,1280)':h='min(ih,720)':force_original_aspect_ratio=decrease:force_divisible_by=2",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            "libvpx",
            "-deadline",
            "realtime",
            "-cpu-used",
            "8",
            "-crf",
            "32",
            "-b:v",
            "0",
            "-threads",
            "2",
            "-c:a",
            "libopus",
            "-b:a",
            "48k",
            "-ac",
            "1",
            "-f",
            "webm",
        ]
        .iter()
        .map(OsString::from),
    );
    args.push(output.as_os_str().into());
    args
}

async fn source_stamp(path: &Path) -> Result<PreviewStamp> {
    let meta = tokio::fs::metadata(path).await?;
    let modified_ns = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map(|span| span.as_nanos().min(u64::MAX as u128) as u64)
        .unwrap_or(0);
    Ok(PreviewStamp {
        len: meta.len(),
        modified_ns,
    })
}

async fn preview_cache_hit(preview: &Path, stamp_file: &Path, stamp: &PreviewStamp) -> bool {
    let Ok(bytes) = tokio::fs::read(stamp_file).await else {
        return false;
    };
    let Ok(saved) = serde_json::from_slice::<PreviewStamp>(&bytes) else {
        return false;
    };
    saved == *stamp && tokio::fs::try_exists(preview).await.unwrap_or(false)
}

/// WebKitGTK's stock GStreamer stack cannot decode every master container or
/// codec. Encode a small, local VP8/Opus preview proxy on demand and cache it
/// beside the clips; the master is never modified and the UI only calls this
/// after the original asset fails to play.
pub async fn preview_proxy(id: &str) -> Result<PathBuf> {
    let (clip, source) = master(id).await?;
    let (preview, stamp_file) = clips::preview_cache_paths(&clip.id);
    let initial_stamp = source_stamp(&source).await?;
    if preview_cache_hit(&preview, &stamp_file, &initial_stamp).await {
        return Ok(preview);
    }

    let _guard = PREVIEW.lock().await;
    let stamp = source_stamp(&source).await?;
    if preview_cache_hit(&preview, &stamp_file, &stamp).await {
        return Ok(preview);
    }
    let dir = preview
        .parent()
        .ok_or_else(|| Error::Invalid("preview cache path has no parent".into()))?;
    paths::ensure_dir(dir).await?;
    let settings = clips::load_settings().await;
    let ffmpeg = clips::tool_for(&settings, "ffmpeg");
    let clips_dir = paths::clips_dir();
    share::run_job(
        &ffmpeg,
        &source,
        &preview,
        &clips_dir,
        Some(share::EncodeCancel::new(Duration::from_secs(600))),
        preview_args,
    )
    .await?;
    let tmp_stamp = stamp_file.with_extension("json.tmp");
    tokio::fs::write(&tmp_stamp, serde_json::to_vec(&stamp)?).await?;
    tokio::fs::rename(&tmp_stamp, &stamp_file).await?;
    Ok(preview)
}

async fn preview_proxy_bytes(id: &str) -> Result<Vec<u8>> {
    let path = preview_proxy(id).await?;
    Ok(tokio::fs::read(path).await?)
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
    let _master_lease = crate::clip_storage::lease(&edit.id).await;
    let (master, output) = render(&edit).await.map_err(clip_ui_error)?;
    let id = output.file_stem().unwrap().to_string_lossy().into_owned();
    // A trimmed copy of a PUBG clip keeps the match metadata and moves the
    // clip's start instant by the trim offset so uploads stay time-accurate.
    let shifted_start = master
        .clip_start_utc
        .as_deref()
        .and_then(|raw| {
            time::OffsetDateTime::parse(raw, &time::format_description::well_known::Rfc3339).ok()
        })
        .and_then(|at| {
            (at + time::Duration::milliseconds((edit.start * 1000.0).round() as i64))
                .format(&time::format_description::well_known::Rfc3339)
                .ok()
        });
    clips::register(
        &clips::load_settings().await,
        id,
        output,
        None,
        edit.events(&master),
        Some(clips::ClipSource {
            game: master.game.clone(),
            ended_utc: None,
            clip_start_utc: shifted_start,
            replay: master.replay.clone(),
        }),
    )
    .await
    .map_err(clip_ui_error)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args_for(codec: Codec, rate: u32, pass: u8) -> Vec<String> {
        Edit {
            id: "clip".into(),
            start: 1.,
            end: 30.,
            cap: 25,
            codec,
        }
        .args(
            Path::new("/tmp/in.mp4"),
            Path::new("/tmp/out.mp4"),
            rate,
            pass,
            Path::new("/tmp/stats"),
        )
        .into_iter()
        .map(|s| s.to_string_lossy().into_owned())
        .collect()
    }

    fn value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        args.iter()
            .position(|a| a == flag)
            .map(|i| args[i + 1].as_str())
    }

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

    #[test]
    fn webview_codec_names_deserialize() {
        for (wire, codec) in [
            ("\"h264\"", Codec::H264),
            ("\"hevc\"", Codec::Hevc),
            ("\"av1\"", Codec::Av1),
        ] {
            assert_eq!(serde_json::from_str::<Codec>(wire).unwrap(), codec);
        }
    }

    #[test]
    fn hevc_export_uses_hvc1_tagged_libx265_with_bounded_vbv() {
        let args = args_for(Codec::Hevc, 2000, 0);
        assert_eq!(value(&args, "-c:v"), Some("libx265"));
        assert_eq!(value(&args, "-preset"), Some("fast"));
        assert_eq!(value(&args, "-tag:v"), Some("hvc1"));
        assert_eq!(value(&args, "-x265-params"), Some("pools=2:frame-threads=1"));
        assert_eq!(value(&args, "-crf"), Some("24"));
        assert_eq!(value(&args, "-maxrate"), Some("2000k"));
        assert_eq!(value(&args, "-bufsize"), Some("2000k"));
        assert_eq!(value(&args, "-c:a"), Some("aac"));
        assert_eq!(value(&args, "-movflags"), Some("+faststart"));
        assert_eq!(value(&args, "-b:v"), None, "HEVC CQ does not need an ABR target");
        assert_eq!(args.last().map(String::as_str), Some("/tmp/out.mp4"));
    }

    #[test]
    fn av1_export_uses_bounded_libaom_quality() {
        let args = args_for(Codec::Av1, 2000, 0);
        assert_eq!(value(&args, "-c:v"), Some("libaom-av1"));
        assert_eq!(value(&args, "-cpu-used"), Some("7"));
        assert_eq!(value(&args, "-row-mt"), Some("1"));
        assert_eq!(value(&args, "-crf"), Some("31"));
        assert_eq!(value(&args, "-b:v"), Some("2000k"));
        assert_eq!(value(&args, "-maxrate"), Some("2000k"));
        assert_eq!(value(&args, "-bufsize"), Some("2000k"));
        assert_eq!(value(&args, "-c:a"), Some("aac"));
        assert_eq!(value(&args, "-movflags"), Some("+faststart"));
        assert_eq!(value(&args, "-tag:v"), None, "MP4 tags AV1 as av01 by itself");
        assert_eq!(args.last().map(String::as_str), Some("/tmp/out.mp4"));
    }

    #[test]
    fn first_pass_drops_audio_and_later_passes_keep_it() {
        let first = args_for(Codec::H264, 2000, 1);
        assert_eq!(value(&first, "-pass"), Some("1"));
        assert!(first.iter().any(|a| a == "-an"));
        assert_eq!(value(&first, "-c:a"), None);

        let second = args_for(Codec::H264, 2000, 2);
        assert_eq!(value(&second, "-pass"), Some("2"));
        assert_eq!(value(&second, "-c:a"), Some("aac"));
        assert!(!second.iter().any(|a| a == "-an"));

        let single = args_for(Codec::Av1, 2000, 0);
        assert_eq!(value(&single, "-pass"), None);
        assert_eq!(value(&single, "-c:a"), Some("aac"));
    }

    #[test]
    fn export_height_follows_the_bitrate_budget() {
        for (rate, height) in [
            (799, "min(ih,360)"),
            (800, "min(ih,540)"),
            (1599, "min(ih,540)"),
            (1600, "min(ih,720)"),
            (3499, "min(ih,720)"),
            (3500, "min(ih,1080)"),
            (10000, "min(ih,1080)"),
        ] {
            let args = args_for(Codec::H264, rate, 0);
            let scale = value(&args, "-vf").unwrap();
            assert!(scale.contains(height), "rate {rate} should pick {height}, got {scale}");
        }
    }

    #[test]
    fn exports_stay_within_two_threads() {
        for codec in [Codec::H264, Codec::Hevc, Codec::Av1] {
            let args = args_for(codec, 3000, 0);
            assert_eq!(
                args.iter().filter(|a| *a == "-threads").count(),
                2,
                "one input and one encoder thread cap for {codec:?}"
            );
            assert_eq!(value(&args, "-filter_threads"), Some("1"));
        }
    }

    #[test]
    fn native_asset_media_is_skipped_on_linux() {
        assert_eq!(native_asset_media_supported(), !cfg!(target_os = "linux"));
    }

    #[test]
    fn preview_proxy_is_a_two_threaded_webkit_safe_webm() {
        let args: Vec<String> = preview_args(Path::new("/tmp/in.mp4"), Path::new("/tmp/p.webm"))
            .into_iter()
            .map(|s| s.to_string_lossy().into_owned())
            .collect();
        assert_eq!(value(&args, "-c:v"), Some("libvpx"));
        assert_eq!(value(&args, "-c:a"), Some("libopus"));
        assert_eq!(value(&args, "-f"), Some("webm"));
        assert_eq!(value(&args, "-deadline"), Some("realtime"));
        assert_eq!(value(&args, "-cpu-used"), Some("8"));
        assert_eq!(value(&args, "-crf"), Some("32"));
        assert_eq!(value(&args, "-threads"), Some("2"));
        assert_eq!(args.iter().filter(|a| *a == "-threads").count(), 2);
        assert_eq!(value(&args, "-filter_threads"), Some("1"));
        assert_eq!(value(&args, "-map_metadata"), Some("-1"));
        assert_eq!(value(&args, "-pix_fmt"), Some("yuv420p"));
        assert!(value(&args, "-vf").unwrap().contains("min(ih,720)"));
        assert_eq!(
            args.last().map(String::as_str),
            Some("/tmp/p.webm")
        );
    }

    #[tokio::test]
    #[ignore = "needs a real clip in isolated FULLMOON_DATA_ROOT"]
    async fn real_preview_proxy() {
        let id = std::env::var("CLIP_ID").unwrap();
        let started = std::time::Instant::now();
        let output = preview_proxy(&id).await.unwrap();
        let encode_ms = started.elapsed().as_millis();
        let bytes = tokio::fs::read(&output).await.unwrap();
        assert!(
            bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]),
            "preview must be an EBML/WebM file"
        );
        let size = bytes.len();
        let modified = tokio::fs::metadata(&output).await.unwrap().modified().unwrap();
        let settings = clips::load_settings().await;
        let duration = clips::probe_duration(&settings, &output).await.unwrap();
        assert!(duration > 0.0);
        let cached_started = std::time::Instant::now();
        let cached = preview_proxy(&id).await.unwrap();
        let cache_ms = cached_started.elapsed().as_millis();
        assert_eq!(cached, output);
        assert_eq!(
            modified,
            tokio::fs::metadata(&cached).await.unwrap().modified().unwrap(),
            "a cache hit must not re-encode the preview"
        );
        let ipc_bytes = preview_proxy_bytes(&id).await.unwrap();
        assert_eq!(ipc_bytes.len(), size, "IPC must serve the cached bytes");
        assert!(ipc_bytes.starts_with(&[0x1a, 0x45, 0xdf, 0xa3]));
        println!(
            "preview id={id} bytes={size} duration={duration:.3} encode_ms={encode_ms} cache_ms={cache_ms} path={}",
            output.display()
        );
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

    #[tokio::test]
    #[ignore = "needs real recording in isolated FULLMOON_DATA_ROOT"]
    async fn real_codecs() {
        let id = std::env::var("CLIP_ID").unwrap();
        let (_, path) = master(&id).await.unwrap();
        let original = tokio::fs::read(&path).await.unwrap();
        let length = crate::clips::find_clip(&id)
            .await
            .unwrap()
            .duration_sec
            .unwrap();
        let caps: Vec<u32> = std::env::var("CODEC_CAPS")
            .unwrap_or_else(|_| "8,25,300".into())
            .split(',')
            .map(|s| s.trim().parse().unwrap())
            .collect();
        for codec in [Codec::Hevc, Codec::Av1] {
            for &cap in &caps {
                let started = std::time::Instant::now();
                let out = clips_export(Edit {
                    id: id.clone(),
                    start: 0.5,
                    end: length - 0.5,
                    cap,
                    codec,
                })
                .await
                .unwrap();
                assert!(
                    out.size_bytes <= u64::from(cap) * 1_000_000,
                    "{codec:?} {cap} MB overflowed: {} bytes",
                    out.size_bytes
                );
                assert!(
                    (out.duration_sec.unwrap() - (length - 1.0)).abs() < 0.1,
                    "{codec:?} {cap} MB kept the wrong range: {:?}",
                    out.duration_sec
                );
                assert!(out.thumbnail_path.is_some(), "{codec:?} {cap} MB has no cover");
                println!(
                    "codec={codec:?} cap={cap} bytes={} duration={:?} elapsed_ms={} path={}",
                    out.size_bytes,
                    out.duration_sec,
                    started.elapsed().as_millis(),
                    out.path
                );
            }
        }
        assert_eq!(
            original,
            tokio::fs::read(path).await.unwrap(),
            "the master must stay untouched"
        );
    }
}
