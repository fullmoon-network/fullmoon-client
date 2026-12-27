//! XComposite needs pixmap import, absent on software EGL. Capture only the
//! launched game's X11 window instead, plus the PulseAudio default sink
//! monitor when available, and store closed one-second GOPs in RAM.
use crate::{
    clips,
    error::{Error, Result},
    game::GameKind,
    paths, performance,
};
use std::{
    collections::VecDeque,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    sync::Mutex,
};
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConnectionExt},
};

fn text_property(conn: &impl Connection, window: u32, atom: u32, kind: AtomEnum) -> Option<String> {
    let prop = conn
        .get_property(false, window, atom, kind, 0, 100)
        .ok()?
        .reply()
        .ok()?;
    let text = String::from_utf8_lossy(&prop.value).to_string();
    (!text.trim().is_empty()).then_some(text)
}

/// Find an X11 window that belongs to `pid`. For Minecraft the WM_CLASS must
/// name the game (a JVM may own several helper windows). For PUBG under
/// Proton the class/title can vary, so any window owned by the game PID is a
/// fallback — still pure X server metadata, never the game's memory.
pub fn window_for(pid: u32, kind: GameKind) -> Option<u32> {
    let (conn, screen) = x11rb::connect(None).ok()?;
    let root = conn.setup().roots[screen].root;
    let atom = |name: &[u8]| {
        conn.intern_atom(true, name)
            .ok()?
            .reply()
            .ok()
            .map(|a| a.atom)
    };
    let list = conn
        .get_property(
            false,
            root,
            atom(b"_NET_CLIENT_LIST")?,
            AtomEnum::WINDOW,
            0,
            4096,
        )
        .ok()?
        .reply()
        .ok()?;
    let owner = atom(b"_NET_WM_PID")?;
    let net_name = atom(b"_NET_WM_NAME")?;
    let mut fallback = None;
    for id in list.value32()? {
        let prop = conn
            .get_property(false, id, owner, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        if prop.value32().and_then(|mut v| v.next()) != Some(pid) {
            continue;
        }
        let class = text_property(&conn, id, AtomEnum::WM_CLASS.into(), AtomEnum::STRING)
            .unwrap_or_default();
        let title = text_property(&conn, id, net_name, AtomEnum::ANY)
            .or_else(|| text_property(&conn, id, AtomEnum::WM_NAME.into(), AtomEnum::ANY))
            .unwrap_or_default();
        let haystack = format!("{class} {title}").to_ascii_lowercase();
        if kind.window_matches(&haystack) {
            return Some(id);
        }
        if kind == GameKind::Pubg && fallback.is_none() {
            fallback = Some(id);
        }
    }
    fallback
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
static GOP: Mutex<VecDeque<Arc<Vec<u8>>>> = Mutex::const_new(VecDeque::new());
pub async fn clear() {
    GOP.lock().await.clear();
}

async fn pactl(args: &[&str]) -> Option<String> {
    let output = tokio::process::Command::new("pactl")
        .args(args)
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8(output.stdout).ok()
}

fn parse_default_sink(info: &str) -> Option<String> {
    info.lines()
        .find_map(|line| line.strip_prefix("Default Sink:"))
        .map(str::trim)
        .filter(|sink| !sink.is_empty())
        .map(str::to_owned)
}

/// The machine-readable names are stable across PulseAudio and PipeWire's
/// pulse compatibility server; translated human output is deliberately avoided.
async fn default_pulse_sink() -> Option<String> {
    if let Some(raw) = pactl(&["get-default-sink"]).await {
        let sink = raw.trim();
        if !sink.is_empty() {
            return Some(sink.to_owned());
        }
    }
    // PulseAudio before 15 lacks `get-default-sink`; LC_ALL=C keeps this
    // fallback independent of the desktop locale.
    pactl(&["info"])
        .await
        .and_then(|info| parse_default_sink(&info))
}

async fn ffmpeg_has_pulse(ffmpeg: &Path) -> bool {
    let output = tokio::process::Command::new(ffmpeg)
        .args(["-hide_banner", "-h", "demuxer=pulse"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .await;
    output
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout).contains("Pulse audio input")
                || String::from_utf8_lossy(&o.stderr).contains("Pulse audio input")
        })
        .unwrap_or(false)
}

/// Capture the default output's monitor, never a microphone. Absence of a
/// PulseAudio/PipeWire server or a Pulse-capable FFmpeg degrades to video-only
/// just like the old Linux CPU path.
async fn pulse_monitor(ffmpeg: &Path) -> Option<String> {
    if !ffmpeg_has_pulse(ffmpeg).await {
        return None;
    }
    default_pulse_sink()
        .await
        .map(|sink| format!("{sink}.monitor"))
}

fn record_args(display: &str, window: u32, monitor: Option<&str>) -> Vec<String> {
    let window = window.to_string();
    let mut args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "x11grab".into(),
        "-framerate".into(),
        "30".into(),
        "-window_id".into(),
        window,
        "-i".into(),
        display.to_owned(),
    ];
    if let Some(monitor) = monitor {
        args.extend(["-f", "pulse", "-i", monitor].into_iter().map(String::from));
    }
    args.extend(
        ["-filter_threads", "1", "-map", "0:v:0"]
            .into_iter()
            .map(String::from),
    );
    if monitor.is_some() {
        args.extend(
            [
                "-map", "1:a:0", "-c:a", "aac", "-b:a", "128k", "-ar", "48000", "-ac", "2",
            ]
            .into_iter()
            .map(String::from),
        );
    } else {
        args.push("-an".into());
    }
    args.extend(
        [
            "-vf",
            "scale=1280:720:force_original_aspect_ratio=decrease:force_divisible_by=2",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            "libx264",
            "-threads",
            "2",
            "-preset",
            "ultrafast",
            "-g",
            "30",
            "-sc_threshold",
            "0",
            "-crf",
            "22",
            "-maxrate",
            "6M",
            "-bufsize",
            "6M",
            "-f",
            "segment",
            "-segment_time",
            "1",
            "-segment_list",
            "pipe:1",
            "-segment_list_type",
            "flat",
            "-segment_wrap",
            "4",
            "%d.ts",
        ]
        .into_iter()
        .map(String::from),
    );
    args
}

pub async fn record(pid: u32, kind: GameKind) -> Result<()> {
    let id = loop {
        if let Ok(Some(id)) = tokio::task::spawn_blocking(move || window_for(pid, kind)).await {
            break id;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    let display = std::env::var("DISPLAY").map_err(|_| Error::Invalid("X11 required".into()))?;
    let dir = PathBuf::from("/dev/shm").join(format!("fullmoon-{}", uuid::Uuid::new_v4()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let scratch = Scratch(dir);
    let exe = clips::tool_for(&clips::load_settings().await, "ffmpeg");
    let monitor = pulse_monitor(&exe).await;
    if monitor.is_none() {
        eprintln!("[clips] linux audio capture unavailable; recording video only");
    }
    let mut child = performance::background(&exe)
        .current_dir(&scratch.0)
        .args(record_args(&display, id, monitor.as_deref()))
        .stdout(Stdio::piped())
        .spawn()?;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    while let Some(name) = lines.next_line().await? {
        if !matches!(name.as_str(), "0.ts" | "1.ts" | "2.ts" | "3.ts") {
            break;
        }
        let data = tokio::fs::read(scratch.0.join(name)).await?;
        if data.is_empty() {
            continue;
        }
        let mut gop = GOP.lock().await;
        if gop.len() == 30 {
            gop.pop_front();
        }
        gop.push_back(Arc::new(data));
        super::STATE.store(2, super::SeqCst);
    }
    Err(Error::Invalid("window capture ended".into()))
}

pub async fn save() -> Result<Option<PathBuf>> {
    let segments = GOP.lock().await.clone();
    if segments.is_empty() {
        return Ok(None);
    }
    let dest = paths::obs_dir()
        .join("inbox")
        .join(format!("{}.mp4", uuid::Uuid::new_v4()));
    let exe = clips::tool_for(&clips::load_settings().await, "ffmpeg");
    let mut child = performance::background(&exe)
        .args([
            "-v",
            "error",
            "-f",
            "mpegts",
            "-i",
            "pipe:0",
            "-c",
            "copy",
            "-movflags",
            "+faststart",
        ])
        .arg(&dest)
        .stdin(Stdio::piped())
        .spawn()?;
    let mut pipe = child.stdin.take().unwrap();
    for segment in segments {
        pipe.write_all(&segment).await?;
    }
    drop(pipe);
    if !child.wait().await?.success() {
        return Err(Error::Invalid("remux failed".into()));
    }
    Ok(Some(dest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
        args.iter()
            .position(|arg| arg == flag)
            .and_then(|index| args.get(index + 1))
            .map(String::as_str)
    }

    #[test]
    fn pulse_info_fallback_finds_the_default_sink() {
        let info = "Server Name: pulseaudio\nDefault Sink: alsa_output.analog-stereo\nDefault Source: alsa_input.mic\n";
        assert_eq!(
            parse_default_sink(info).as_deref(),
            Some("alsa_output.analog-stereo")
        );
        assert_eq!(parse_default_sink("Server Name: pulseaudio\n"), None);
    }

    #[test]
    fn cpu_capture_without_a_pulse_monitor_stays_video_only() {
        let args = record_args(":99", 42, None);
        assert_eq!(value(&args, "-f"), Some("x11grab"));
        assert_eq!(value(&args, "-window_id"), Some("42"));
        assert_eq!(value(&args, "-segment_time"), Some("1"));
        assert!(args.iter().any(|arg| arg == "-an"));
        assert!(!args.iter().any(|arg| arg == "pulse"));
        assert!(!args.iter().any(|arg| arg == "aac"));
    }

    #[test]
    fn cpu_capture_muxes_the_pulse_monitor_as_aac() {
        let args = record_args(":99", 42, Some("fmnull.monitor"));
        assert!(args.windows(4).any(|w| {
            w[0] == "-f" && w[1] == "pulse" && w[2] == "-i" && w[3] == "fmnull.monitor"
        }));
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "0:v:0"));
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "1:a:0"));
        assert_eq!(value(&args, "-c:a"), Some("aac"));
        assert_eq!(value(&args, "-b:a"), Some("128k"));
        assert_eq!(value(&args, "-ar"), Some("48000"));
        assert_eq!(value(&args, "-ac"), Some("2"));
        assert!(!args.iter().any(|arg| arg == "-an"));
    }

    #[tokio::test]
    #[ignore = "needs an isolated data root, an X11 window and a PulseAudio monitor"]
    async fn real_linux_audio_capture() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(
            std::env::var_os("PULSE_SERVER").is_some(),
            "an isolated PULSE_SERVER is required"
        );
        let pid: u32 = std::env::var("CAPTURE_PID")
            .expect("CAPTURE_PID")
            .parse()
            .expect("numeric CAPTURE_PID");
        let audio = std::env::var("CAPTURE_AUDIO").expect("CAPTURE_AUDIO");
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let sink = default_pulse_sink().await.expect("PulseAudio default sink");
        let monitor = pulse_monitor(&ffmpeg).await.expect("PulseAudio monitor");
        assert_eq!(monitor, format!("{sink}.monitor"));

        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let idle_segments = GOP.lock().await.len();
        assert!(
            idle_segments >= 2,
            "capture stalled while the Pulse monitor was idle"
        );
        let mut player = performance::background(&ffmpeg)
            .args([
                "-v", "error", "-re", "-i", &audio, "-vn", "-t", "8", "-f", "pulse", "-device",
                &sink, "-",
            ])
            .spawn()
            .expect("start audio playback");
        let mut playback_ok = false;
        for _ in 0..80 {
            if !playback_ok {
                if let Some(status) = player.try_wait().unwrap() {
                    assert!(status.success(), "audio fixture playback failed: {status}");
                    playback_ok = true;
                }
            }
            if GOP.lock().await.len() >= 6 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        assert!(segments >= 6, "capture did not include enough audio");
        let saved = save().await.unwrap().unwrap();
        capture.abort();
        let _ = capture.await;
        let _ = player.kill().await;
        let _ = player.wait().await;
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args(["-vn", "-ac", "1", "-ar", "48000", "-f", "s16le", "-"])
            .output()
            .await
            .expect("decode captured audio");
        assert!(
            decoded.status.success(),
            "captured audio could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let samples: Vec<f64> = decoded
            .stdout
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f64)
            .collect();
        let rms = (samples.iter().map(|s| s * s).sum::<f64>() / samples.len().max(1) as f64).sqrt();
        assert!(rms > 100.0, "captured audio is silent (rms={rms:.1})");
        println!(
            "linux_audio_capture sink={sink} idle_segments={idle_segments} segments={segments} bytes={bytes} audio_rms={rms:.1} playback_finished={playback_ok} path={}",
            out.display()
        );
    }
}
