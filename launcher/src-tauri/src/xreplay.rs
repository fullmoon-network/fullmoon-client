//! XComposite needs pixmap import, absent on software EGL. Capture only the
//! launched JVM's X11 window instead. Store closed one-second GOPs in RAM.
use crate::{
    clips,
    error::{Error, Result},
    paths, performance,
};
use std::{
    collections::VecDeque, os::unix::fs::DirBuilderExt, path::{Path, PathBuf}, process::Stdio,
    sync::Arc, time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    process::Command,
    sync::Mutex,
};
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConnectionExt},
};

fn window(pid: u32) -> Option<u32> {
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
    for id in list.value32()? {
        let prop = conn
            .get_property(false, id, owner, AtomEnum::CARDINAL, 0, 1)
            .ok()?
            .reply()
            .ok()?;
        if prop.value32().and_then(|mut v| v.next()) != Some(pid) {
            continue;
        }
        let name = conn
            .get_property(false, id, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 100)
            .ok()?
            .reply()
            .ok()?;
        if String::from_utf8_lossy(&name.value)
            .to_lowercase()
            .contains("minecraft")
        {
            return Some(id);
        }
    }
    None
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

/// Audio for the CPU path. Linux desktops expose game audio on the default
/// sink's monitor source; ALSA's default capture device is the fallback. When
/// neither can be opened the replay stays video-only instead of failing.
struct AudioInput {
    format: &'static str,
    device: String,
}

/// `pactl get-default-sink` prints a sink such as
/// `alsa_output.pci-0000_00_1f.3.analog-stereo`; PulseAudio and PipeWire both
/// expose its monitor source as `<sink>.monitor`. When no default sink is set
/// (for example PipeWire without a session manager) it prints the symbolic
/// token `@DEFAULT_SINK@`, which is not a device name.
fn monitor_source(sink: &str) -> Option<String> {
    let sink = sink.trim();
    if sink.is_empty()
        || sink.starts_with('@')
        || sink.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return None;
    }
    if sink.ends_with(".monitor") {
        return Some(sink.to_owned());
    }
    Some(format!("{sink}.monitor"))
}

/// WirePlumber records the default sink in PipeWire's `default` metadata as
/// `default.audio.sink` with a JSON value such as `{"name":"<sink>"}`.
/// `pw-dump` prints that value either as an object or as a JSON string,
/// depending on the pw-dump version, so both shapes are accepted.
fn wireplumber_default_sink(dump: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(dump).ok()?;
    for object in value.as_array()? {
        if object.get("type").and_then(|t| t.as_str()) != Some("PipeWire:Interface:Metadata") {
            continue;
        }
        if object.pointer("/props/metadata.name").and_then(|n| n.as_str()) != Some("default") {
            continue;
        }
        let Some(entries) = object.get("metadata").and_then(|m| m.as_array()) else {
            continue;
        };
        for entry in entries {
            if entry.get("key").and_then(|k| k.as_str()) != Some("default.audio.sink") {
                continue;
            }
            let Some(raw) = entry.get("value") else { continue };
            let parsed: serde_json::Value = match raw {
                serde_json::Value::String(text) => match serde_json::from_str(text) {
                    Ok(value) => value,
                    Err(_) => continue,
                },
                other => other.clone(),
            };
            if let Some(sink) = parsed.get("name").and_then(|n| n.as_str()) {
                return Some(sink.to_owned());
            }
        }
    }
    None
}

/// Ask for the default sink of a PulseAudio-compatible server. `None` means no
/// such server is running (bare ALSA); `Some(...)` carries the default sink's
/// monitor source when one can be named.
async fn pulse_monitor() -> Option<Option<String>> {
    // `pactl` talks over a socket, so a wedged server must not stall capture.
    let query = tokio::time::timeout(
        Duration::from_secs(2),
        Command::new("pactl").arg("get-default-sink").output(),
    )
    .await;
    if let Ok(Ok(output)) = query {
        if output.status.success() {
            return Some(monitor_source(&String::from_utf8_lossy(&output.stdout)));
        }
    }
    // `pactl` belongs to pulseaudio-utils, which pipewire-pulse only suggests;
    // pure PipeWire desktops usually have WirePlumber and pw-dump instead.
    let dump = tokio::time::timeout(
        Duration::from_secs(2),
        Command::new("pw-dump").output(),
    )
    .await;
    if let Ok(Ok(output)) = dump {
        if output.status.success() {
            let sink = wireplumber_default_sink(&output.stdout);
            return Some(sink.as_deref().and_then(monitor_source));
        }
    }
    None
}

async fn audio_input(exe: &Path) -> Option<AudioInput> {
    // PulseAudio and PipeWire (pipewire-pulse) both answer this lookup, and on
    // a desktop their default *source* is normally the microphone. The only
    // game audio they expose is the default sink's monitor source. So once a
    // Pulse-compatible server answers, a monitor that cannot be opened must
    // leave the replay video-only: falling back to ALSA's `default` device on
    // such a desktop routes straight back to the default source (the mic).
    if let Some(monitor) = pulse_monitor().await {
        let device = monitor?;
        let candidate = AudioInput { format: "pulse", device };
        return probe_audio(exe, &candidate).await.then_some(candidate);
    }
    // No Pulse-compatible server: a bare ALSA device is all that is left.
    let candidate = AudioInput { format: "alsa", device: "default".into() };
    probe_audio(exe, &candidate).await.then_some(candidate)
}

/// Open the device briefly with the same ffmpeg build so a missing, busy or
/// permission-denied device is detected before the video capture starts.
async fn probe_audio(exe: &Path, input: &AudioInput) -> bool {
    let Ok(mut child) = Command::new(exe)
        .args([
            "-hide_banner",
            "-v",
            "error",
            "-f",
            input.format,
            "-i",
            &input.device,
            "-t",
            "0.25",
            "-f",
            "null",
            "-",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    match tokio::time::timeout(Duration::from_secs(5), child.wait()).await {
        Ok(Ok(status)) => status.success(),
        _ => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            false
        }
    }
}

fn capture_args(id: u32, display: &str, audio: Option<&AudioInput>) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-y".into(),
        "-f".into(),
        "x11grab".into(),
        "-framerate".into(),
        "30".into(),
        "-window_id".into(),
        id.to_string(),
        "-i".into(),
        display.to_owned(),
    ];
    if let Some(input) = audio {
        args.extend([
            "-f".into(),
            input.format.into(),
            "-i".into(),
            input.device.clone(),
        ]);
    }
    args.extend([
        "-filter_threads".into(),
        "1".into(),
        "-vf".into(),
        "scale=1280:720:force_original_aspect_ratio=decrease:force_divisible_by=2".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-c:v".into(),
        "libx264".into(),
        "-threads".into(),
        "2".into(),
        "-preset".into(),
        "ultrafast".into(),
        "-g".into(),
        "30".into(),
        "-sc_threshold".into(),
        "0".into(),
        "-crf".into(),
        "22".into(),
        "-maxrate".into(),
        "6M".into(),
        "-bufsize".into(),
        "6M".into(),
    ]);
    if audio.is_some() {
        args.extend([
            "-map".into(),
            "0:v:0".into(),
            "-map".into(),
            "1:a:0".into(),
            "-c:a".into(),
            "aac".into(),
            "-b:a".into(),
            "128k".into(),
            "-ar".into(),
            "48000".into(),
            "-ac".into(),
            "2".into(),
        ]);
    }
    args.extend([
        "-f".into(),
        "segment".into(),
        "-segment_time".into(),
        "1".into(),
        "-segment_list".into(),
        "pipe:1".into(),
        "-segment_list_type".into(),
        "flat".into(),
        "-segment_wrap".into(),
        "4".into(),
        "%d.ts".into(),
    ]);
    args
}

/// `x11grab`/XComposite need an X display. A Wayland-only session exposes
/// `WAYLAND_DISPLAY` and no `DISPLAY`; report that plainly instead of waiting
/// forever for an X11 window that can never appear.
fn wayland_only_display(display: Option<&str>, wayland_display: Option<&str>) -> bool {
    let no_x11 = display.map(str::trim).map_or(true, |d| d.is_empty());
    let has_wayland = wayland_display.is_some_and(|w| !w.trim().is_empty());
    no_x11 && has_wayland
}

/// True when the current session is Wayland-only (no X11 display). The clip
/// status surface uses this to explain the situation instead of suggesting a
/// network or permission problem.
pub fn wayland_only() -> bool {
    wayland_only_display(
        std::env::var("DISPLAY").ok().as_deref(),
        std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
    )
}

fn require_display(display: Option<&str>, wayland_display: Option<&str>) -> Result<String> {
    if let Some(display) = display.map(str::trim).filter(|d| !d.is_empty()) {
        return Ok(display.to_owned());
    }
    Err(Error::Invalid(if wayland_only_display(display, wayland_display) {
        "Wayland screen capture is not supported; X11 (XWayland) display required".into()
    } else {
        "X11 required".into()
    }))
}

pub async fn record(pid: u32) -> Result<()> {
    // Check the display before looking for the window: on a Wayland-only
    // session `x11rb::connect` fails and `window(pid)` would return None
    // forever, so the old order never reached this error.
    let display = require_display(
        std::env::var("DISPLAY").ok().as_deref(),
        std::env::var("WAYLAND_DISPLAY").ok().as_deref(),
    )?;
    let id = loop {
        if let Ok(Some(id)) = tokio::task::spawn_blocking(move || window(pid)).await {
            break id;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    let dir = PathBuf::from("/dev/shm").join(format!("fullmoon-{}", uuid::Uuid::new_v4()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let scratch = Scratch(dir);
    let exe = clips::tool_for(&clips::load_settings().await, "ffmpeg");
    let audio = audio_input(&exe).await;
    match &audio {
        Some(input) => eprintln!("[clips] capture audio: {}:{}", input.format, input.device),
        None => eprintln!("[clips] capture audio unavailable; video only"),
    }
    let first = capture(&exe, &scratch.0, id, &display, audio.as_ref()).await;
    if first.is_err() && audio.is_some() && super::state() != 2 {
        eprintln!("[clips] capture audio failed before any segment; retrying video only");
        return capture(&exe, &scratch.0, id, &display, None).await;
    }
    first
}

async fn capture(
    exe: &Path,
    cwd: &Path,
    id: u32,
    display: &str,
    audio: Option<&AudioInput>,
) -> Result<()> {
    let mut child = performance::background(exe)
        .current_dir(cwd)
        .args(capture_args(id, display, audio))
        .stdout(Stdio::piped())
        .spawn()?;
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    loop {
        let next = match tokio::time::timeout(Duration::from_secs(30), lines.next_line()).await {
            Ok(Ok(next)) => next,
            Ok(Err(error)) => {
                stop(&mut child).await;
                return Err(error.into());
            }
            Err(_) => {
                stop(&mut child).await;
                return Err(Error::Invalid("window capture stalled".into()));
            }
        };
        match next {
            Some(name) => {
                if !matches!(name.as_str(), "0.ts" | "1.ts" | "2.ts" | "3.ts") {
                    break;
                }
                let data = match tokio::fs::read(cwd.join(name)).await {
                    Ok(data) => data,
                    Err(error) => {
                        stop(&mut child).await;
                        return Err(error.into());
                    }
                };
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
            None => break,
        }
    }
    stop(&mut child).await;
    Err(Error::Invalid("window capture ended".into()))
}

async fn stop(child: &mut tokio::process::Child) {
    let _ = child.kill().await;
    let _ = child.wait().await;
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

    #[test]
    fn monitor_source_comes_from_the_default_sink() {
        assert_eq!(
            monitor_source("alsa_output.pci-0000_00_1f.3.analog-stereo\n").as_deref(),
            Some("alsa_output.pci-0000_00_1f.3.analog-stereo.monitor")
        );
        assert_eq!(
            monitor_source("  bluez_output.AA_BB_CC.1.monitor ").as_deref(),
            Some("bluez_output.AA_BB_CC.1.monitor")
        );
        assert_eq!(monitor_source(""), None);
        assert_eq!(monitor_source(" \n"), None);
        assert_eq!(monitor_source("sink with spaces"), None);
        assert_eq!(monitor_source("sink\nnext"), None);
        // PipeWire without a session manager answers with a symbolic token.
        assert_eq!(monitor_source("@DEFAULT_SINK@"), None);
        assert_eq!(monitor_source("@DEFAULT_SINK@\n"), None);
    }

    #[test]
    fn capture_args_add_audio_only_when_available() {
        let video = capture_args(7, ":0", None);
        assert!(video.windows(2).any(|w| w == ["-window_id", "7"]));
        assert!(video.windows(2).any(|w| w == ["-i", ":0"]));
        assert_eq!(video.iter().filter(|a| *a == "-i").count(), 1);
        assert!(!video.contains(&"-c:a".to_owned()));
        assert!(!video.contains(&"-map".to_owned()));
        assert_eq!(video.last().unwrap(), "%d.ts");

        let input = AudioInput {
            format: "alsa",
            device: "default".into(),
        };
        let with = capture_args(7, ":0", Some(&input));
        let device = with.iter().position(|a| a == "default").unwrap();
        assert_eq!(&with[device - 3..=device], ["-f", "alsa", "-i", "default"]);
        assert!(with.windows(2).any(|w| w == ["-map", "0:v:0"]));
        assert!(with.windows(2).any(|w| w == ["-map", "1:a:0"]));
        assert!(with.windows(2).any(|w| w == ["-c:a", "aac"]));
        assert!(with.windows(2).any(|w| w == ["-b:a", "128k"]));
        assert!(with.windows(2).any(|w| w == ["-ar", "48000"]));
        assert!(with.windows(2).any(|w| w == ["-ac", "2"]));
        assert_eq!(with.last().unwrap(), "%d.ts");
    }

    #[tokio::test]
    #[ignore = "needs an isolated PulseAudio server with a monitor source"]
    async fn real_pulse_monitor() {
        assert_eq!(
            std::env::var("FULLMOON_PULSE_ISOLATED").as_deref(),
            Ok("1"),
            "refusing to exercise the user's PulseAudio server outside the isolated harness"
        );
        let source = std::env::var("FULLMOON_PULSE_SOURCE").expect("FULLMOON_PULSE_SOURCE");
        let exe = PathBuf::from("ffmpeg");
        let input = audio_input(&exe).await.expect("no audio input discovered");
        assert_eq!(
            input.format, "pulse",
            "expected the pactl monitor source, got {}:{}",
            input.format, input.device
        );
        assert!(
            input.device.ends_with(".monitor"),
            "discovered source is not a monitor: {}",
            input.device
        );
        eprintln!("[pulse] discovered {}:{}", input.format, input.device);

        let mut player = Command::new(&exe)
            .args([
                "-hide_banner",
                "-v",
                "error",
                "-stream_loop",
                "2",
                "-i",
                &source,
                "-map",
                "0:a:0",
                "-f",
                "pulse",
                "default",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("pulse playback");
        tokio::time::sleep(Duration::from_millis(700)).await;

        let captured = Command::new(&exe)
            .args([
                "-hide_banner",
                "-nostats",
                "-f",
                "pulse",
                "-i",
                &input.device,
                "-t",
                "1.5",
                "-af",
                "volumedetect",
                "-f",
                "null",
                "-",
            ])
            .output()
            .await
            .expect("pulse capture");
        let _ = player.kill().await;
        let _ = player.wait().await;
        let report = String::from_utf8_lossy(&captured.stderr);
        eprintln!("[pulse] capture report:\n{report}");
        let peak = report
            .lines()
            .filter_map(|line| line.split("max_volume: ").nth(1))
            .filter_map(|rest| rest.trim().trim_end_matches(" dB").parse::<f64>().ok())
            .next_back()
            .expect("volumedetect did not report max_volume");
        let mean = report
            .lines()
            .filter_map(|line| line.split("mean_volume: ").nth(1))
            .filter_map(|rest| rest.trim().trim_end_matches(" dB").parse::<f64>().ok())
            .next_back()
            .expect("volumedetect did not report mean_volume");
        eprintln!("[pulse] mean_volume={mean} dB max_volume={peak} dB");
        assert!(peak > -60.0, "pulse monitor capture is silent (max {peak} dB)");
    }

    fn volume_db(report: &str, key: &str) -> f64 {
        report
            .lines()
            .filter_map(|line| line.split(key).nth(1))
            .filter_map(|rest| rest.trim().trim_end_matches(" dB").parse::<f64>().ok())
            .next_back()
            .unwrap_or_else(|| panic!("volumedetect did not report {key}"))
    }

    #[test]
    fn wayland_only_session_reports_x11_required() {
        assert_eq!(require_display(Some(":0"), Some("wayland-0")).unwrap(), ":0");
        assert_eq!(require_display(Some(" :1 "), None).unwrap(), ":1");
        let err = require_display(None, Some("wayland-0")).unwrap_err().to_string();
        assert!(err.contains("Wayland") && err.contains("X11"), "{err}");
        let err = require_display(Some("   "), Some("wayland-0")).unwrap_err().to_string();
        assert!(err.contains("Wayland"), "{err}");
        assert_eq!(require_display(None, Some(" ")).unwrap_err().to_string(), "X11 required");
        assert_eq!(require_display(None, None).unwrap_err().to_string(), "X11 required");
        assert!(wayland_only_display(None, Some("wayland-0")));
        assert!(wayland_only_display(Some("  "), Some("wayland-0")));
        assert!(!wayland_only_display(Some(":0"), Some("wayland-0")));
        assert!(!wayland_only_display(None, Some(" ")));
        assert!(!wayland_only_display(None, None));
    }

    #[test]
    fn wireplumber_default_sink_reads_the_default_audio_sink() {
        // Shape printed by pw-dump 1.4.2 on this host: the metadata value is a
        // JSON object, and an unrelated metadata store must be ignored.
        let dump = br#"[
          {"type":"PipeWire:Interface:Node","props":{"metadata.name":"default","node.name":"wrong"}},
          {"type":"PipeWire:Interface:Metadata","props":{"metadata.name":"default"},
           "metadata":[
             {"subject":0,"key":"default.audio.source","value":{"name":"fullmoon_mic"}},
             {"subject":0,"key":"default.audio.sink","value":{"name":"fullmoon_test"}}
           ]},
          {"type":"PipeWire:Interface:Metadata","props":{"metadata.name":"other"},
           "metadata":[{"subject":0,"key":"default.audio.sink","value":{"name":"wrong"}}]}
        ]"#;
        assert_eq!(
            wireplumber_default_sink(dump).as_deref(),
            Some("fullmoon_test")
        );
        let string_form = br#"[{"type":"PipeWire:Interface:Metadata",
          "props":{"metadata.name":"default"},
          "metadata":[{"key":"default.audio.sink","value":"{\"name\":\"alsa_output.pci\"}"}]}]"#;
        assert_eq!(
            wireplumber_default_sink(string_form).as_deref(),
            Some("alsa_output.pci")
        );
        assert_eq!(wireplumber_default_sink(b"not json"), None);
        assert_eq!(wireplumber_default_sink(b"[]"), None);
        assert_eq!(
            wireplumber_default_sink(
                br#"[{"type":"PipeWire:Interface:Metadata","props":{"metadata.name":"default"},"metadata":[]}]"#
            ),
            None
        );
    }

    #[tokio::test]
    #[ignore = "needs an isolated Wayland session with PipeWire + WirePlumber (default source = mic stand-in)"]
    async fn real_wayland_session_pipewire_monitor() {
        assert_eq!(
            std::env::var("FULLMOON_PULSE_ISOLATED").as_deref(),
            Ok("1"),
            "refusing to exercise the user's session outside the isolated harness"
        );
        let wayland = std::env::var("WAYLAND_DISPLAY").expect("WAYLAND_DISPLAY");
        assert!(!wayland.is_empty(), "run inside an isolated Wayland session");
        assert!(
            std::env::var("DISPLAY").is_err(),
            "a Wayland-only session must not expose DISPLAY"
        );
        assert_eq!(
            std::env::var("XDG_SESSION_TYPE").as_deref(),
            Ok("wayland"),
            "expected a Wayland session"
        );
        assert!(wayland_only(), "harness must look like a Wayland-only session");

        // X11 capture cannot run here; record() must say so instead of waiting
        // forever for a window that cannot exist.
        let err = record(std::process::id())
            .await
            .expect_err("Wayland-only session must not start X11 capture")
            .to_string();
        assert!(err.contains("Wayland") && err.contains("X11"), "{err}");
        eprintln!("[wayland] WAYLAND_DISPLAY={wayland} record() rejected: {err}");

        let input = audio_input(&PathBuf::from("ffmpeg"))
            .await
            .expect("Wayland session audio discovery found no input");
        assert_eq!(input.format, "pulse", "expected pulse, got {}", input.format);
        assert!(
            input.device.ends_with(".monitor"),
            "expected a sink monitor, got {}",
            input.device
        );
        eprintln!("[wayland] discovered {}:{}", input.format, input.device);

        let source = std::env::var("FULLMOON_PULSE_SOURCE").expect("FULLMOON_PULSE_SOURCE");
        let exe = PathBuf::from("ffmpeg");
        let mut player = Command::new(&exe)
            .args([
                "-hide_banner",
                "-v",
                "error",
                "-stream_loop",
                "2",
                "-i",
                &source,
                "-map",
                "0:a:0",
                "-f",
                "pulse",
                "default",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("pulse playback");
        tokio::time::sleep(Duration::from_millis(700)).await;
        let captured = Command::new(&exe)
            .args([
                "-hide_banner",
                "-nostats",
                "-f",
                "pulse",
                "-i",
                &input.device,
                "-t",
                "1.5",
                "-af",
                "volumedetect",
                "-f",
                "null",
                "-",
            ])
            .output()
            .await
            .expect("monitor capture");
        // The default source in this session is the microphone stand-in; the
        // production path must not have fallen back to it.
        let default_source = Command::new(&exe)
            .args([
                "-hide_banner",
                "-nostats",
                "-f",
                "pulse",
                "-i",
                "default",
                "-t",
                "1.0",
                "-af",
                "volumedetect",
                "-f",
                "null",
                "-",
            ])
            .output()
            .await
            .expect("default source capture");
        let _ = player.kill().await;
        let _ = player.wait().await;
        let report = String::from_utf8_lossy(&captured.stderr);
        let peak = volume_db(&report, "max_volume: ");
        let mean = volume_db(&report, "mean_volume: ");
        let mic = String::from_utf8_lossy(&default_source.stderr);
        let mic_peak = volume_db(&mic, "max_volume: ");
        let mic_mean = volume_db(&mic, "mean_volume: ");
        eprintln!("[wayland] monitor mean={mean} dB max={peak} dB");
        eprintln!("[wayland] pulse default source (mic stand-in) mean={mic_mean} dB max={mic_peak} dB");
        assert!(peak > -60.0, "monitor capture is silent (max {peak} dB)");
        assert!(
            mic_peak <= -80.0,
            "default pulse source is not the silent mic stand-in (max {mic_peak} dB)"
        );
    }

    #[tokio::test]
    #[ignore = "needs an isolated PipeWire server plus WirePlumber and pw-dump (no pactl)"]
    async fn real_wireplumber_without_pactl() {
        assert_eq!(
            std::env::var("FULLMOON_PULSE_ISOLATED").as_deref(),
            Ok("1"),
            "refusing to exercise the user's PipeWire server outside the isolated harness"
        );
        assert!(
            Command::new("pactl").arg("--version").output().await.is_err(),
            "this test must run with pactl absent from PATH"
        );
        let input = audio_input(&PathBuf::from("ffmpeg"))
            .await
            .expect("pw-dump discovery found no audio input");
        assert_eq!(input.format, "pulse", "expected pulse, got {}", input.format);
        assert!(
            input.device.ends_with(".monitor"),
            "expected a monitor source, got {}",
            input.device
        );
        eprintln!("[wp] discovered {}:{} without pactl", input.format, input.device);

        let source = std::env::var("FULLMOON_PULSE_SOURCE").expect("FULLMOON_PULSE_SOURCE");
        let exe = PathBuf::from("ffmpeg");
        let mut player = Command::new(&exe)
            .args([
                "-hide_banner",
                "-v",
                "error",
                "-stream_loop",
                "2",
                "-i",
                &source,
                "-map",
                "0:a:0",
                "-f",
                "pulse",
                "default",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("pulse playback");
        tokio::time::sleep(Duration::from_millis(700)).await;
        let captured = Command::new(&exe)
            .args([
                "-hide_banner",
                "-nostats",
                "-f",
                "pulse",
                "-i",
                &input.device,
                "-t",
                "1.5",
                "-af",
                "volumedetect",
                "-f",
                "null",
                "-",
            ])
            .output()
            .await
            .expect("monitor capture");
        let _ = player.kill().await;
        let _ = player.wait().await;
        let report = String::from_utf8_lossy(&captured.stderr);
        let peak = volume_db(&report, "max_volume: ");
        let mean = volume_db(&report, "mean_volume: ");
        eprintln!("[wp] monitor mean={mean} dB max={peak} dB");
        assert!(peak > -60.0, "monitor capture is silent (max {peak} dB)");
    }

    #[tokio::test]
    #[ignore = "needs an isolated PulseAudio server whose default source is a microphone stand-in"]
    async fn real_pulse_mic_default_source() {
        assert_eq!(
            std::env::var("FULLMOON_PULSE_ISOLATED").as_deref(),
            Ok("1"),
            "refusing to exercise the user's PulseAudio server outside the isolated harness"
        );
        let mic = std::env::var("FULLMOON_PULSE_MIC_SOURCE").expect("FULLMOON_PULSE_MIC_SOURCE");
        let exe = PathBuf::from("ffmpeg");
        if std::env::var("FULLMOON_PULSE_FAULT").as_deref() == Ok("1") {
            // `pactl` (stubbed) names a sink whose monitor cannot be opened. A
            // Pulse-compatible server is still answering, so the launcher must
            // stay video-only instead of falling back to ALSA default, which
            // on a Pulse desktop is the default source (the microphone).
            assert!(
                audio_input(&exe).await.is_none(),
                "a failing monitor must stay video-only, not capture the default source"
            );
            eprintln!("[mic] fault injection: monitor probe failed, audio_input stayed video-only");
            return;
        }
        let answer = Command::new("pactl")
            .arg("get-default-source")
            .output()
            .await
            .expect("pactl get-default-source");
        let default_source = String::from_utf8_lossy(&answer.stdout).trim().to_owned();
        assert_eq!(
            default_source, mic,
            "the desktop default source must be the microphone stand-in"
        );

        let input = audio_input(&exe).await.expect("no audio input discovered");
        assert_eq!(input.format, "pulse", "expected pulse, got {}", input.format);
        assert!(
            input.device.ends_with(".monitor") && !input.device.starts_with(&mic),
            "expected the sink monitor, got {}",
            input.device
        );
        eprintln!(
            "[mic] default source={} discovered {}:{}",
            default_source, input.format, input.device
        );

        let source = std::env::var("FULLMOON_PULSE_SOURCE").expect("FULLMOON_PULSE_SOURCE");
        let mut player = Command::new(&exe)
            .args([
                "-hide_banner",
                "-v",
                "error",
                "-stream_loop",
                "2",
                "-i",
                &source,
                "-map",
                "0:a:0",
                "-f",
                "pulse",
                "default",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("pulse playback");
        tokio::time::sleep(Duration::from_millis(700)).await;
        let captured = Command::new(&exe)
            .args([
                "-hide_banner",
                "-nostats",
                "-f",
                "pulse",
                "-i",
                &input.device,
                "-t",
                "1.5",
                "-af",
                "volumedetect",
                "-f",
                "null",
                "-",
            ])
            .output()
            .await
            .expect("monitor capture");
        let _ = player.kill().await;
        let _ = player.wait().await;
        let report = String::from_utf8_lossy(&captured.stderr);
        let peak = volume_db(&report, "max_volume: ");
        let mean = volume_db(&report, "mean_volume: ");
        eprintln!("[mic] monitor mean={mean} dB max={peak} dB");
        assert!(peak > -60.0, "monitor capture is silent (max {peak} dB)");

        // On a PulseAudio desktop the ALSA default routes to the default
        // source. Prove that path is silence here, so it would never have
        // carried game audio.
        let mic_capture = Command::new(&exe)
            .args([
                "-hide_banner",
                "-nostats",
                "-f",
                "alsa",
                "-i",
                "default",
                "-t",
                "0.8",
                "-af",
                "volumedetect",
                "-f",
                "null",
                "-",
            ])
            .output()
            .await
            .expect("alsa default capture");
        assert!(
            mic_capture.status.success(),
            "ALSA default should route to the PulseAudio default source: {}",
            String::from_utf8_lossy(&mic_capture.stderr)
        );
        let mic_peak = volume_db(&String::from_utf8_lossy(&mic_capture.stderr), "max_volume: ");
        eprintln!("[mic] ALSA default (pulse default source) max_volume={mic_peak} dB");
        assert!(
            mic_peak < -60.0,
            "the microphone stand-in should be silent, got {mic_peak} dB"
        );
    }

    #[tokio::test]
    #[ignore = "needs a live Minecraft client, an audio device and DISPLAY"]
    async fn real_audio_capture() {
        let dir = PathBuf::from(std::env::var("AUDIO_RUN_DIR").expect("AUDIO_RUN_DIR"));
        let seconds = std::env::var("AUDIO_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(12);
        let mut pid = 0_u32;
        for _ in 0..2400 {
            if tokio::fs::metadata(dir.join("game.ready")).await.is_ok() {
                if let Ok(text) = tokio::fs::read_to_string(dir.join("game.pid")).await {
                    if let Ok(parsed) = text.trim().parse() {
                        pid = parsed;
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert_ne!(pid, 0, "the harness never signalled game.ready/game.pid");
        assert_eq!(super::super::state(), 0);

        // When the harness pins the expected input (for example a PipeWire
        // desktop where the game plays into the default sink), prove the
        // production discovery picked that sink's monitor and not ALSA's
        // default capture device (which is the microphone on such a desktop).
        if let Ok(expected) = std::env::var("FULLMOON_EXPECT_AUDIO") {
            let chosen = audio_input(&PathBuf::from("ffmpeg"))
                .await
                .expect("no audio input discovered");
            let actual = format!("{}:{}", chosen.format, chosen.device);
            eprintln!("[audio] discovered {actual}");
            assert_eq!(actual, expected, "audio discovery picked the wrong input");
            assert!(
                chosen.device.ends_with(".monitor"),
                "expected the default sink's monitor, got {}",
                chosen.device
            );
        }

        super::super::started(pid);
        let mut state = super::super::state();
        for _ in 0..480 {
            state = super::super::state();
            if state == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert_eq!(state, 2, "Linux capture never reached the recording state");
        tokio::time::sleep(Duration::from_secs(seconds)).await;

        let clip = crate::clips::save_clip().await.expect("clip save");
        super::super::finished().await;
        assert_eq!(super::super::state(), 0, "capture did not stop cleanly");
        eprintln!(
            "[audio] clip {} duration={:?} size={}",
            clip.path, clip.duration_sec, clip.size_bytes
        );

        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=index,codec_type,codec_name,width,height,sample_rate,channels",
                "-of",
                "default=noprint_wrappers=1",
                &clip.path,
            ])
            .output()
            .await
            .expect("ffprobe");
        let streams = String::from_utf8_lossy(&probe.stdout).trim().to_owned();
        eprintln!("[audio] streams:\n{streams}");
        assert!(probe.status.success(), "ffprobe failed");
        assert!(
            streams.contains("codec_name=h264"),
            "no H.264 video stream: {streams}"
        );
        assert!(
            streams.contains("codec_name=aac"),
            "no AAC audio stream: {streams}"
        );
        assert!(
            streams.contains("sample_rate=48000"),
            "audio is not 48 kHz: {streams}"
        );
        assert!(
            streams.contains("channels=2"),
            "audio is not stereo: {streams}"
        );

        let volume = Command::new("ffmpeg")
            .args([
                "-hide_banner",
                "-nostats",
                "-i",
                &clip.path,
                "-map",
                "0:a:0",
                "-af",
                "volumedetect",
                "-f",
                "null",
                "-",
            ])
            .output()
            .await
            .expect("ffmpeg volumedetect");
        let report = String::from_utf8_lossy(&volume.stderr);
        let peak = report
            .lines()
            .filter_map(|line| line.split("max_volume: ").nth(1))
            .filter_map(|rest| rest.trim().trim_end_matches(" dB").parse::<f64>().ok())
            .next_back()
            .expect("volumedetect did not report max_volume");
        eprintln!("[audio] max_volume={peak} dB");
        assert!(
            peak > -60.0,
            "captured audio is silent (max_volume {peak} dB)"
        );
    }
}
