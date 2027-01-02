//! Precise, non-destructive event excerpts. A failed encoder never replaces or
//! unregisters the master. Extraction is serialized and repeat calls reuse IDs.
use crate::{
    clips,
    error::{Error, Result},
    model::{Clip, ClipSettings, Marker},
    paths, share,
};
use std::{ffi::OsString, path::Path};
use tauri::Emitter;
static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();
pub fn init(app: tauri::AppHandle) {
    let _ = APP.set(app);
}
pub fn automatic(settings: ClipSettings, clip: Clip) {
    let lease = crate::clip_storage::hold(&clip.id);
    tauri::async_runtime::spawn(async move {
        let _lease = lease;
        if let Err(error) = extract_with(&settings, &clip).await {
            eprintln!("[clips] event extraction skipped; original kept: {error}");
        }
        crate::clip_storage::automatic().await;
        if let Some(app) = APP.get() {
            let _ = app.emit("clips://updated", ());
        }
    });
}
static EXTRACT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn window(offset: f64, duration: f64) -> Option<(f64, f64)> {
    if !offset.is_finite()
        || !duration.is_finite()
        || duration <= 0.
        || offset < 0.
        || offset > duration
    {
        return None;
    }
    let start = (offset - 8.).max(0.);
    let end = (offset + 5.).min(duration);
    (end > start).then_some((start, end))
}
fn event_args(input: &Path, output: &Path, start: f64, end: f64) -> Vec<OsString> {
    [
        "-hide_banner",
        "-loglevel",
        "error",
        "-nostdin",
        "-y",
        "-threads",
        "1",
        "-ss",
        &start.to_string(),
        "-i",
        &input.to_string_lossy(),
        "-t",
        &(end - start).to_string(),
        "-map",
        "0:v:0",
        "-map",
        "0:a:0?",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-crf",
        "23",
        "-threads",
        "1",
        "-filter_threads",
        "1",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-movflags",
        "+faststart",
        "-f",
        "mp4",
        &output.to_string_lossy(),
    ]
    .iter()
    .map(|s| OsString::from(*s))
    .collect()
}
pub async fn extract(id: &str) -> Result<Vec<Clip>> {
    let _lease = crate::clip_storage::lease(id).await;
    let clip = clips::find_clip(id).await?;
    let settings = clips::load_settings().await;
    let result = extract_with(&settings, &clip).await;
    crate::clip_storage::automatic().await;
    result
}
pub(crate) async fn extract_with(settings: &ClipSettings, clip: &Clip) -> Result<Vec<Clip>> {
    let _extract = EXTRACT.lock().await;
    if clip.source_clip_id.is_some() || clip.events.is_empty() {
        return Ok(vec![]);
    }
    let input = clips::checked_path(&clip.path).await?;
    let duration = clips::probe_duration(settings, &input)
        .await
        .ok_or_else(|| Error::Invalid("unreadable video".into()))?;
    let dir = paths::clips_dir();
    let mut result = Vec::new();
    for (i, marker) in clip.events.iter().take(50).enumerate() {
        let Some((start, end)) = window(marker.offset_s, duration) else {
            continue;
        };
        // Source IDs from old/corrupt indexes are not allowed to form paths.
        let id = format!(
            "event-{}-{i}",
            clip.id
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '_'
                })
                .collect::<String>()
        );
        if let Some(existing) = clips::load_index().await.into_iter().find(|c| c.id == id) {
            result.push(existing);
            continue;
        }
        let output = dir.join(format!("{id}.mp4"));
        share::run_event_job(
            &clips::tool_for(settings, "ffmpeg"),
            &input,
            &output,
            &dir,
            |src, tmp| event_args(src, tmp, start, end),
        )
        .await?;
        let events = clip
            .events
            .iter()
            .filter(|m| m.offset_s.is_finite() && (start..=end).contains(&m.offset_s))
            .map(|m| Marker {
                kind: m.kind.clone(),
                offset_s: m.offset_s - start,
            })
            .collect();
        match clips::register_inner(
            settings,
            id,
            output.clone(),
            None,
            events,
            Some(clip.id.clone()),
            Some(clips::ClipSource {
                game: clip.game.clone(),
                ended_utc: None,
                clip_start_utc: excerpt_start_utc(clip.clip_start_utc.as_deref(), start),
                replay: clip.replay.clone(),
            }),
        )
        .await
        {
            Ok(excerpt) => result.push(excerpt),
            Err(error) => {
                let _ = tokio::fs::remove_file(output).await;
                return Err(error);
            }
        }
    }
    Ok(result)
}

/// Event excerpts keep their source game/replay and advance the first-frame
/// timestamp by the actual trim offset instead of adopting the active game.
fn excerpt_start_utc(source: Option<&str>, start: f64) -> Option<String> {
    let timestamp = time::OffsetDateTime::parse(source?, &time::format_description::well_known::Rfc3339).ok()?;
    (timestamp + time::Duration::milliseconds((start * 1000.0).round() as i64))
        .format(&time::format_description::well_known::Rfc3339).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn excerpt_timestamp_keeps_source_and_advances_trim_offset() {
        assert_eq!(excerpt_start_utc(Some("2027-01-02T00:00:00Z"), 12.5).as_deref(), Some("2027-01-02T00:00:12.5Z"));
        assert_eq!(excerpt_start_utc(None, 12.), None);
        assert_eq!(excerpt_start_utc(Some("invalid"), 12.), None);
    }
    #[test]
    fn windows_are_clamped_and_reject_invalid_markers() {
        assert_eq!(window(20., 60.), Some((12., 25.)));
        assert_eq!(window(2., 60.), Some((0., 7.)));
        assert_eq!(window(59., 60.), Some((51., 60.)));
        assert_eq!(window(0., 2.), Some((0., 2.)));
        assert_eq!(window(60., 60.), Some((52., 60.)));
        for offset in [-1., 61., f64::NAN, f64::INFINITY] {
            assert_eq!(window(offset, 60.), None);
        }
        assert_eq!(window(0., 0.), None);
    }
    #[test]
    fn ffmpeg_uses_precise_encode_optional_audio_and_explicit_mp4() {
        let args = event_args(Path::new("master.mkv"), Path::new("event.part"), 12., 25.);
        let args: Vec<_> = args.iter().map(|s| s.to_string_lossy()).collect();
        assert!(args.windows(2).any(|a| a == ["-t", "13"]));
        assert!(args.windows(2).any(|a| a == ["-c:v", "libx264"]));
        assert!(args.windows(2).any(|a| a == ["-map", "0:a:0?"]));
        assert!(args.windows(2).any(|a| a == ["-f", "mp4"]));
    }
    #[tokio::test]
    #[ignore = "requires FFmpeg and an isolated FULLMOON_DATA_ROOT"]
    async fn real_ffmpeg_extraction_is_precise_idempotent_and_failure_keeps_master() {
        assert!(
            std::env::var("FULLMOON_DATA_ROOT").is_ok(),
            "use an isolated data root"
        );
        let dir = paths::clips_dir();
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let source = dir.join("synthetic-events.mp4");
        let status = tokio::process::Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=size=160x90:rate=10",
                "-t",
                "20",
                "-an",
                "-c:v",
                "libx264",
                "-threads",
                "1",
            ])
            .arg(&source)
            .status()
            .await
            .unwrap();
        assert!(status.success());
        let original = tokio::fs::read(&source).await.unwrap();
        let settings = ClipSettings::default();
        let master = clips::register_inner(
            &settings,
            "synthetic-events".into(),
            source.clone(),
            None,
            vec![
                Marker {
                    kind: "kill".into(),
                    offset_s: 1.,
                },
                Marker {
                    kind: "death".into(),
                    offset_s: 10.,
                },
                Marker {
                    kind: "boss".into(),
                    offset_s: 19.,
                },
            ],
            None,
            Some(clips::ClipSource {
                game: "pubg".into(),
                ended_utc: None,
                clip_start_utc: Some("2027-01-02T00:00:00Z".into()),
                replay: Some(crate::pubg_replay::ReplayMeta {
                    map: Some("Erangel".into()),
                    match_id: Some("integration-pubg".into()),
                    ..Default::default()
                }),
            }),
        )
        .await
        .unwrap();
        let excerpts = extract(&master.id).await.unwrap();
        assert_eq!(excerpts.len(), 3);
        for (clip, expected) in excerpts.iter().zip([6., 13., 9.]) {
            assert_eq!(clip.source_clip_id.as_deref(), Some(master.id.as_str()));
            assert_eq!(clip.game, "pubg", "excerpts must not adopt the active capture game");
            assert_eq!(clip.replay, master.replay);
            assert!((clip.duration_sec.unwrap() - expected).abs() < 0.15);
            assert!(clip
                .events
                .iter()
                .all(|m| m.offset_s >= 0. && m.offset_s <= expected));
            assert!(clip.size_bytes > 0);
            assert!(clip.thumbnail_path.is_some());
        }
        assert_eq!(excerpts[0].clip_start_utc.as_deref(), Some("2027-01-02T00:00:00Z"));
        assert_eq!(excerpts[1].clip_start_utc.as_deref(), Some("2027-01-02T00:00:02Z"));
        assert_eq!(excerpts[2].clip_start_utc.as_deref(), Some("2027-01-02T00:00:11Z"));
        assert_eq!(excerpts[0].events[0].offset_s, 1.);
        assert_eq!(excerpts[1].events[0].offset_s, 8.);
        assert_eq!(excerpts[2].events[0].offset_s, 8.);
        assert_eq!(
            extract(&master.id)
                .await
                .unwrap()
                .iter()
                .map(|c| &c.id)
                .collect::<Vec<_>>(),
            excerpts.iter().map(|c| &c.id).collect::<Vec<_>>()
        );
        assert_eq!(clips::load_index().await.len(), 4);
        assert!(extract(&excerpts[0].id).await.unwrap().is_empty());
        assert_eq!(tokio::fs::read(&source).await.unwrap(), original);
        // Valid probe, deliberately broken encoder: exercise the production
        // ffmpeg failure path after reading the source, not just invalid input.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let bad = dir.join("broken-ffmpeg");
            tokio::fs::write(&bad, b"#!/bin/sh\nexit 9\n")
                .await
                .unwrap();
            std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o700)).unwrap();
            let mut failing = settings.clone();
            failing.ffmpeg_path = Some(bad.to_string_lossy().into_owned());
            let mut another = master.clone();
            another.id = "failed-events".into();
            assert!(extract_with(&failing, &another).await.is_err());
            assert_eq!(tokio::fs::read(&source).await.unwrap(), original);
            assert_eq!(clips::load_index().await.len(), 4);
            assert!(!dir.join("event-failed-events-0.mp4").exists());
            assert!(!std::fs::read_dir(&dir).unwrap().any(|e| e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".part-")));
        }
    }
}
