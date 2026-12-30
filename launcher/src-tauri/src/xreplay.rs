//! XComposite needs pixmap import, absent on software EGL. Capture only the
//! launched game's X11 window, or the compositor output through wlr-screencopy
//! on sway/wlroots Wayland (the xdg-desktop-portal ScreenCast elsewhere), plus
//! the PulseAudio default sink monitor when available, and store closed
//! one-second GOPs in RAM.
use crate::{
    clips,
    error::{Error, Result},
    game::GameKind,
    paths, performance,
};
use futures::StreamExt;
use std::{
    collections::{HashMap, VecDeque},
    os::fd::AsRawFd,
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering, Ordering::SeqCst},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdout, Command},
    sync::Mutex,
};
use x11rb::{
    connection::Connection,
    protocol::xproto::{AtomEnum, ConnectionExt, MapState},
};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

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
    let mut matched = None;
    let mut fallback = None;
    for id in list.value32()? {
        let prop = conn
            .get_property(false, id, owner, AtomEnum::CARDINAL, 0, 1)
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        if prop.and_then(|prop| prop.value32().and_then(|mut values| values.next())) != Some(pid) {
            continue;
        }
        let geometry = conn
            .get_geometry(id)
            .ok()
            .and_then(|cookie| cookie.reply().ok());
        let viewable = conn
            .get_window_attributes(id)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .is_some_and(|attrs| attrs.map_state == MapState::VIEWABLE);
        let area = geometry
            .map(|geometry| u64::from(geometry.width) * u64::from(geometry.height))
            .unwrap_or(0);
        let candidate = (area, viewable, id);
        let class = text_property(&conn, id, AtomEnum::WM_CLASS.into(), AtomEnum::STRING)
            .unwrap_or_default();
        let title = text_property(&conn, id, net_name, AtomEnum::ANY)
            .or_else(|| text_property(&conn, id, AtomEnum::WM_NAME.into(), AtomEnum::ANY))
            .unwrap_or_default();
        let haystack = format!("{class} {title}").to_ascii_lowercase();
        if kind.window_matches(&haystack) {
            if preferred_window(candidate, matched) {
                matched = Some(candidate);
            }
        } else if kind == GameKind::Pubg && preferred_window(candidate, fallback) {
            fallback = Some(candidate);
        }
    }
    matched.or(fallback).map(|(_, _, id)| id)
}

fn preferred_window(candidate: (u64, bool, u32), current: Option<(u64, bool, u32)>) -> bool {
    let Some(current) = current else {
        return true;
    };
    // A viewable window always beats a larger hidden/minimized window owned by
    // the same process; only then rank by area and finally by the lower id.
    (candidate.1 && !current.1)
        || (candidate.1 == current.1
            && (candidate.0 > current.0 || (candidate.0 == current.0 && candidate.2 < current.2)))
}

/// WM_CLASS stores `instance\0class\0`. Keep the two fields separate so a
/// duplicate title can be disambiguated against sway's window properties.
fn split_wm_class(raw: &str) -> (Option<&str>, Option<&str>) {
    let mut parts = raw.split('\0').filter(|part| !part.is_empty());
    (parts.next(), parts.next())
}

/// XWayland's X11 clients do not always publish `_NET_WM_PID`. Once sway
/// identifies the view as XWayland for the game PID, its title is a safe
/// fallback; when several X11 windows share that title, sway's WM_CLASS
/// instance/class narrow the choice and the same viewable-first ranking as
/// `window_for` selects one candidate deterministically.
pub(crate) fn window_by_match(
    title: &str,
    class: Option<&str>,
    instance: Option<&str>,
) -> Option<u32> {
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
    let net_name = atom(b"_NET_WM_NAME")?;
    let mut titled: Vec<(u32, Option<String>, Option<String>, (u64, bool, u32))> = Vec::new();
    for id in list.value32()? {
        let window_title = text_property(&conn, id, net_name, AtomEnum::ANY)
            .or_else(|| text_property(&conn, id, AtomEnum::WM_NAME.into(), AtomEnum::ANY))
            .unwrap_or_default();
        if window_title.trim_end_matches('\0') != title {
            continue;
        }
        let raw_class = text_property(&conn, id, AtomEnum::WM_CLASS.into(), AtomEnum::STRING)
            .unwrap_or_default();
        let (win_instance, win_class) = split_wm_class(&raw_class);
        // Identical title/WM_CLASS windows are common when XWayland clients
        // omit _NET_WM_PID (a hidden helper plus the main window). Rank the
        // candidates the same way as window_for: viewable first, then area,
        // then the lower id, so a minimized duplicate cannot shadow the main
        // window or force a fallback to whole-output capture.
        let area = conn
            .get_geometry(id)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|geometry| u64::from(geometry.width) * u64::from(geometry.height))
            .unwrap_or(0);
        let viewable = conn
            .get_window_attributes(id)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .is_some_and(|attrs| attrs.map_state == MapState::VIEWABLE);
        titled.push((
            id,
            win_instance.map(str::to_owned),
            win_class.map(str::to_owned),
            (area, viewable, id),
        ));
    }
    let same = |got: Option<&str>, want: Option<&str>| {
        want.is_some_and(|want| got.is_some_and(|got| got.eq_ignore_ascii_case(want)))
    };
    let pick =
        |filter: &dyn Fn(&(u32, Option<String>, Option<String>, (u64, bool, u32))) -> bool| {
            let mut best = None;
            for entry in titled.iter().filter(|entry| filter(entry)) {
                if preferred_window(entry.3, best) {
                    best = Some(entry.3);
                }
            }
            best.map(|(_, _, id)| id)
        };
    pick(&|(_, got_instance, got_class, _)| {
        same(got_instance.as_deref(), instance) && same(got_class.as_deref(), class)
    })
    .or_else(|| pick(&|(_, got_instance, _, _)| same(got_instance.as_deref(), instance)))
    .or_else(|| pick(&|(_, _, got_class, _)| same(got_class.as_deref(), class)))
    .or_else(|| pick(&|_| true))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct WindowState {
    pub(crate) size: (u16, u16),
    pub(crate) viewable: bool,
}

pub(crate) fn window_state(window: u32) -> Option<WindowState> {
    let (conn, _) = x11rb::connect(None).ok()?;
    let geometry = conn.get_geometry(window).ok()?.reply().ok()?;
    let attrs = conn.get_window_attributes(window).ok()?.reply().ok()?;
    Some(WindowState {
        size: (geometry.width, geometry.height),
        viewable: attrs.map_state == MapState::VIEWABLE,
    })
}

#[cfg(test)]
pub(crate) fn window_size(window: u32) -> Option<(u16, u16)> {
    window_state(window).map(|state| state.size)
}

/// ffmpeg's x11grab window capture keeps the geometry from startup: a growing
/// window is silently cropped to the old size and a shrinking one makes
/// XGetImage fail. Unmapping (minimising or hiding) the window also kills the
/// reader and loses its XGetImage connection. Reopen only the reader whenever
/// the geometry or map state changes, keeping the RAM replay buffer intact.
async fn wait_window_state_change(window: u32, initial: WindowState) -> Option<WindowState> {
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let current = tokio::task::spawn_blocking(move || window_state(window))
            .await
            .ok()
            .flatten();
        if current != Some(initial) {
            return current;
        }
    }
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
/// Closed one-second GOPs kept in RAM. Each entry carries the wall-clock
/// instant its media timeline ends on (from ffmpeg's CSV segment list), which
/// is where the saved clip really ends — not the moment `save()` is called,
/// because the still-open GOP is never part of a clip.
type Segment = (Arc<Vec<u8>>, Option<SystemTime>);
static GOP: Mutex<VecDeque<Segment>> = Mutex::const_new(VecDeque::new());
pub async fn clear() {
    GOP.lock().await.clear();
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

/// Open the device briefly with the same ffmpeg build so a missing, busy or
/// permission-denied device is detected before the video capture starts.
async fn probe_audio(exe: &Path, format: &str, device: &str) -> bool {
    let Ok(mut child) = Command::new(exe)
        .args([
            "-hide_banner",
            "-v",
            "error",
            "-f",
            format,
            "-i",
            device,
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

fn usable_sink(raw: &str) -> Option<&str> {
    let sink = raw.trim();
    (!sink.is_empty() && !sink.starts_with('@') && sink != "(null)").then_some(sink)
}

fn parse_default_sink(info: &str) -> Option<String> {
    info.lines()
        .find_map(|line| line.strip_prefix("Default Sink:"))
        .and_then(usable_sink)
        .map(str::to_owned)
}

/// The machine-readable names are stable across PulseAudio and PipeWire's
/// pulse compatibility server; translated human output is deliberately avoided.
async fn default_pulse_sink() -> Option<String> {
    if let Some(raw) = pactl(&["get-default-sink"]).await {
        if let Some(sink) = usable_sink(&raw) {
            return Some(sink.to_owned());
        }
    }
    // PulseAudio before 15 lacks `get-default-sink`; LC_ALL=C keeps this
    // fallback independent of the desktop locale.
    if let Some(sink) = pactl(&["info"])
        .await
        .and_then(|info| parse_default_sink(&info))
    {
        return Some(sink);
    }
    // `pactl` belongs to pulseaudio-utils, which pipewire-pulse only suggests;
    // pure PipeWire desktops usually have WirePlumber and pw-dump instead.
    let dump = tokio::time::timeout(Duration::from_secs(2), Command::new("pw-dump").output())
        .await
        .ok()?
        .ok()?;
    if !dump.status.success() {
        return None;
    }
    wireplumber_default_sink(&dump.stdout)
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

#[cfg(test)]
async fn current_pulse_monitor() -> Option<String> {
    default_pulse_sink()
        .await
        .map(|sink| format!("{sink}.monitor"))
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MonitorIdentity {
    device: String,
    sink_index: Option<u32>,
}

fn short_sink_index(listing: &str, name: &str) -> Option<u32> {
    listing.lines().find_map(|line| {
        let mut columns = line.split('\t');
        let index = columns.next()?.parse::<u32>().ok()?;
        (columns.next() == Some(name)).then_some(index)
    })
}

async fn current_pulse_monitor_identity() -> Option<MonitorIdentity> {
    let sink = default_pulse_sink().await?;
    let sink_index = pactl(&["list", "short", "sinks"])
        .await
        .and_then(|listing| short_sink_index(&listing, &sink));
    Some(MonitorIdentity {
        device: format!("{sink}.monitor"),
        sink_index,
    })
}

/// Capture the default output's monitor, never a microphone. PipeWire keeps a
/// monitor stream bound to the old sink when the default output changes, so
/// keep the selected device and watch for a different one while recording.
/// A removed default sink temporarily switches to video-only; a same-name
/// replacement is still detected by its sink index or the disappearance gap.
struct AudioMonitor {
    pulse: bool,
    /// `ffmpeg` input format for `device`: `pulse` (PulseAudio/PipeWire
    /// monitor) or `alsa` (bare ALSA `default`).
    format: &'static str,
    device: Option<String>,
    sink_index: Option<u32>,
    events: Option<PulseEventStream>,
    event_retry: Duration,
}

struct PulseEventStream {
    _child: Child,
    lines: Lines<BufReader<ChildStdout>>,
}

impl AudioMonitor {
    async fn discover(ffmpeg: &Path) -> Self {
        let pulse = ffmpeg_has_pulse(ffmpeg).await;
        let events = if pulse { pulse_event_stream() } else { None };
        let mut monitor = Self {
            pulse,
            format: "pulse",
            device: None,
            sink_index: None,
            events,
            event_retry: Duration::from_millis(200),
        };
        let sink = default_pulse_sink().await;
        if sink.is_some() || pactl(&["info"]).await.is_some() {
            // A Pulse-compatible server answered: only the default sink's
            // monitor is game audio. When it cannot be opened the replay stays
            // video-only instead of falling back to ALSA `default`, which on
            // such a desktop routes straight back to the microphone.
            if pulse {
                match sink.as_deref().and_then(monitor_source) {
                    Some(source) if probe_audio(ffmpeg, "pulse", &source).await => {
                        monitor.sink_index = current_pulse_monitor_identity()
                            .await
                            .filter(|identity| identity.device == source)
                            .and_then(|identity| identity.sink_index);
                        monitor.device = Some(source);
                    }
                    _ => {
                        monitor.pulse = false;
                        monitor.events = None;
                    }
                }
            }
            return monitor;
        }
        // No Pulse-compatible server (bare ALSA): `default` is all that is left.
        if probe_audio(ffmpeg, "alsa", "default").await {
            monitor.pulse = false;
            monitor.format = "alsa";
            monitor.events = None;
            monitor.device = Some("default".into());
        }
        monitor
    }

    fn device(&self) -> Option<&str> {
        self.device.as_deref()
    }

    fn format(&self) -> &'static str {
        self.format
    }

    #[cfg(test)]
    fn pulse_event_subscription_alive(&mut self) -> bool {
        self.events
            .as_mut()
            .is_some_and(|stream| matches!(stream._child.try_wait(), Ok(None)))
    }

    async fn wait_for_change(&mut self) {
        if !self.pulse {
            std::future::pending::<()>().await;
        }
        loop {
            // A PulseAudio server restart closes the `pactl subscribe` pipe.
            // Recreate the subscription instead of falling back to the 1 s
            // poll forever; keep trying with a capped backoff while the
            // server is down, and keep the 1 s poll in between.
            if self.events.is_none() {
                tokio::time::sleep(self.event_retry.min(Duration::from_secs(1))).await;
                self.events = pulse_event_stream();
                if self.events.is_none() {
                    self.event_retry = (self.event_retry * 2).min(Duration::from_secs(1));
                } else {
                    self.event_retry = Duration::from_millis(200);
                }
            }
            if self.events.is_some() {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_secs(1)) => {}
                    received = wait_for_pulse_event(&mut self.events) => {
                        if received {
                            self.event_retry = Duration::from_millis(200);
                        } else {
                            self.event_retry = (self.event_retry * 2).min(Duration::from_secs(1));
                        }
                    }
                }
            }
            match current_pulse_monitor_identity().await {
                Some(current) => {
                    let same_device = self.device.as_deref() == Some(current.device.as_str());
                    let same_sink = match (self.sink_index, current.sink_index) {
                        (Some(previous), Some(current)) => previous == current,
                        _ => true,
                    };
                    if !same_device || !same_sink {
                        self.device = Some(current.device);
                        self.sink_index = current.sink_index;
                        return;
                    }
                    if self.sink_index.is_none() {
                        self.sink_index = current.sink_index;
                    }
                }
                None if self.device.is_some() => {
                    // Reopen video-only immediately instead of keeping a
                    // dead monitor input; the next default sink will restore
                    // audio even when its name is the same as before.
                    self.device = None;
                    self.sink_index = None;
                    return;
                }
                None => {}
            }
        }
    }
}

/// `pactl subscribe` emits a server event on default-sink changes. The
/// subscription is optional; the 1 s fallback still catches changes on servers
/// where the event stream is unavailable.
fn pulse_event_stream() -> Option<PulseEventStream> {
    let mut child = tokio::process::Command::new("pactl")
        .arg("subscribe")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    Some(PulseEventStream {
        _child: child,
        lines: BufReader::new(stdout).lines(),
    })
}

async fn wait_for_pulse_event(events: &mut Option<PulseEventStream>) -> bool {
    let received = match events.as_mut() {
        Some(stream) => matches!(stream.lines.next_line().await, Ok(Some(_))),
        None => false,
    };
    if !received {
        // EOF or read error: drop the dead child and let the caller recreate
        // the subscription after its backoff.
        *events = None;
    }
    received
}

fn append_audio_and_output_args(args: &mut Vec<String>, monitor: Option<&str>, format: &str) {
    if let Some(monitor) = monitor {
        args.extend(
            [
                "-use_wallclock_as_timestamps",
                "1",
                "-f",
                format,
                "-i",
                monitor,
            ]
            .into_iter()
            .map(String::from),
        );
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
            "csv",
            "-segment_wrap",
            "4",
            "%d.ts",
        ]
        .into_iter()
        .map(String::from),
    );
}

fn record_args(display: &str, window: u32, monitor: Option<&str>, format: &str) -> Vec<String> {
    let window = window.to_string();
    let mut args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-y".into(),
        // Keep the capture's own wall clock in the segment timestamps (and in
        // the CSV segment list), so a clip can be anchored to the last frame
        // actually saved rather than to the save call.
        "-copyts".into(),
        "-use_wallclock_as_timestamps".into(),
        "1".into(),
        "-f".into(),
        "x11grab".into(),
        "-framerate".into(),
        "30".into(),
        "-window_id".into(),
        window,
        "-i".into(),
        display.to_owned(),
    ];
    append_audio_and_output_args(&mut args, monitor, format);
    args
}

fn record_args_wayland(
    info: crate::wayland_capture::FrameInfo,
    monitor: Option<&str>,
    format: &str,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-v".into(),
        "error".into(),
        "-y".into(),
        "-copyts".into(),
        "-use_wallclock_as_timestamps".into(),
        "1".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        info.format.ffmpeg_name().into(),
        "-s".into(),
        format!("{}x{}", info.width, info.height),
        "-framerate".into(),
        WAYLAND_FPS.to_string(),
        "-i".into(),
        "pipe:0".into(),
    ];
    append_audio_and_output_args(&mut args, monitor, format);
    args
}

const X11_WINDOW_WAIT: Duration = Duration::from_secs(8);
const WAYLAND_FPS: u32 = 30;
const WAYLAND_OUTPUT_CHECK: Duration = Duration::from_secs(1);

enum RecordBackend {
    X11 { display: String, window: u32 },
    Wayland,
    /// Wayland without wlr-screencopy (GNOME, KDE, …): the whole output
    /// through the xdg-desktop-portal ScreenCast.
    Portal,
}

async fn sway_view_for_pid(pid: u32) -> crate::wayland_capture::SwayView {
    tokio::task::spawn_blocking(move || crate::wayland_capture::sway_view_for_pid(pid))
        .await
        .unwrap_or(crate::wayland_capture::SwayView::Unavailable)
}

pub(crate) async fn sway_x11_window_for_pid(pid: u32) -> Option<u32> {
    tokio::task::spawn_blocking(move || {
        let mut best = None;
        for window in crate::wayland_capture::sway_x11_windows_for_pid(pid) {
            let Some(state) = window_state(window) else {
                continue;
            };
            let candidate = (
                u64::from(state.size.0) * u64::from(state.size.1),
                state.viewable,
                window,
            );
            if preferred_window(candidate, best) {
                best = Some(candidate);
            }
        }
        best.map(|(_, _, window)| window)
    })
    .await
    .ok()
    .flatten()
}

/// Resolve the current X11 window for a still-running game process. A game
/// may destroy and recreate its top-level window when switching display
/// modes; the PID (or sway's XWayland view metadata) lets capture follow the
/// replacement instead of ending the recording session.
pub(crate) async fn resolve_window(pid: u32, kind: GameKind) -> Option<u32> {
    if let Ok(Some(window)) = tokio::task::spawn_blocking(move || window_for(pid, kind)).await {
        return Some(window);
    }
    if std::env::var_os("WAYLAND_DISPLAY").is_none() {
        return None;
    }
    let view = sway_view_for_pid(pid).await;
    if let crate::wayland_capture::SwayView::Found {
        native: false,
        title,
        class,
        instance,
        ..
    } = view
    {
        if let Some(window) = sway_x11_window_for_pid(pid).await {
            return Some(window);
        }
        if let Some(title) = title {
            if let Ok(Some(window)) = tokio::task::spawn_blocking(move || {
                window_by_match(&title, class.as_deref(), instance.as_deref())
            })
            .await
            {
                return Some(window);
            }
        }
    }
    None
}

async fn select_backend(pid: u32, kind: GameKind) -> Result<RecordBackend> {
    let wayland_env = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    let display = std::env::var("DISPLAY").ok().filter(|d| !d.trim().is_empty());
    if !wayland_env {
        require_display(display.as_deref(), None)?;
    }
    let deadline = Instant::now() + X11_WINDOW_WAIT;
    let mut next_wayland_probe = Instant::now();
    loop {
        if let Some(display) = &display {
            if let Ok(Some(window)) =
                tokio::task::spawn_blocking(move || window_for(pid, kind)).await
            {
                return Ok(RecordBackend::X11 {
                    display: display.clone(),
                    window,
                });
            }
        }
        if wayland_env && Instant::now() >= next_wayland_probe {
            let view = sway_view_for_pid(pid).await;
            if let crate::wayland_capture::SwayView::Found {
                native: false,
                title,
                class,
                instance,
                ..
            } = &view
            {
                if let Some(window) = sway_x11_window_for_pid(pid).await {
                    if let Some(display) = &display {
                        return Ok(RecordBackend::X11 {
                            display: display.clone(),
                            window,
                        });
                    }
                }
                if let (Some(display), Some(title)) = (&display, title) {
                    let title = title.clone();
                    let class = class.clone();
                    let instance = instance.clone();
                    if let Ok(Some(window)) = tokio::task::spawn_blocking(move || {
                        window_by_match(&title, class.as_deref(), instance.as_deref())
                    })
                    .await
                    {
                        return Ok(RecordBackend::X11 {
                            display: display.clone(),
                            window,
                        });
                    }
                }
            }
            let wlr = crate::wayland_capture::WaylandCapture::available();
            let ready = view.capture_ready(display.is_some());
            if ready && wlr {
                return Ok(RecordBackend::Wayland);
            }
            // A Wayland-only session without wlr-screencopy (GNOME, KDE, …)
            // can still capture the compositor output through the desktop
            // portal, so there is no X11 window to wait for.
            if display.is_none() && !wlr {
                return Ok(RecordBackend::Portal);
            }
            next_wayland_probe = Instant::now() + Duration::from_millis(500);
        }
        if Instant::now() >= deadline {
            if wayland_env {
                if crate::wayland_capture::WaylandCapture::available() {
                    return Ok(RecordBackend::Wayland);
                }
                return Ok(RecordBackend::Portal);
            }
            return Err(Error::Invalid("X11 window required".into()));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// The segment list is CSV (`name,start,end`). With `-copyts` and
/// `-use_wallclock_as_timestamps`, `end` is the wall-clock second the closed
/// segment's media timeline ends on. A relative list (e.g. 1.4, 2.4) or a
/// malformed line is rejected so a capture without wall-clock timestamps
/// falls back to the save-call time instead of anchoring a clip in 1970.
fn parse_segment_end(line: &str, now: SystemTime) -> Option<SystemTime> {
    let mut fields = line.split(',');
    fields.next()?;
    fields.next()?;
    let secs: f64 = fields.next()?.trim().parse().ok()?;
    if !secs.is_finite() || secs < 0.0 {
        return None;
    }
    let end = UNIX_EPOCH.checked_add(Duration::try_from_secs_f64(secs).ok()?)?;
    let behind = match now.duration_since(end) {
        Ok(elapsed) => elapsed.as_secs_f64(),
        Err(ahead) => -ahead.duration().as_secs_f64(),
    };
    // A clip can only end within the replay buffer (~30 s) of now; allow a
    // little clock skew on top.
    (behind >= -5.0 && behind <= 300.0).then_some(end)
}

/// Kill a child and reap it, so a stopped capture leaves no zombie behind.
async fn stop(child: &mut Child) {
    let _ = child.kill().await;
    let _ = child.wait().await;
}

async fn collect_segments(child: &mut Child, dir: &Path) -> Result<usize> {
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::Invalid("segment list pipe".into()))?;
    let mut lines = BufReader::new(stdout).lines();
    let mut count = 0usize;
    while let Some(line) = lines.next_line().await? {
        let name = line.split(',').next().unwrap_or_default().trim();
        if !matches!(name, "0.ts" | "1.ts" | "2.ts" | "3.ts") {
            break;
        }
        let ended = parse_segment_end(&line, SystemTime::now());
        let data = tokio::fs::read(dir.join(name)).await?;
        if data.is_empty() {
            continue;
        }
        let mut gop = GOP.lock().await;
        if gop.len() == 30 {
            gop.pop_front();
        }
        gop.push_back((Arc::new(data), ended));
        count += 1;
        super::STATE.store(2, super::SeqCst);
    }
    Ok(count)
}

// ── Wayland screen capture: xdg-desktop-portal ScreenCast ─────

/// The GStreamer stage pins the portal stream to this size and frame rate, so
/// ffmpeg can read the pipe as rawvideo without trusting the compositor.
const PORTAL_SIZE: &str = "1280x720";
const PORTAL_FPS: &str = "30";

/// The PipeWire remote fd from the portal is re-numbered to this descriptor
/// inside the gst-launch-1.0 child only.
const GST_FD: i32 = 9;

/// `pipewiresrc` connects with the portal's PipeWire remote fd (the permission
/// grant) and the node id from the ScreenCast `Start` response.
fn gst_args(node: u32) -> Vec<String> {
    vec![
        "-q".into(),
        "pipewiresrc".into(),
        format!("fd={GST_FD}"),
        format!("target-object={node}"),
        "client-name=fullmoon-capture".into(),
        "!".into(),
        "videoconvert".into(),
        "!".into(),
        "videoscale".into(),
        "add-borders=true".into(),
        "!".into(),
        "videorate".into(),
        "!".into(),
        "video/x-raw,format=I420,width=1280,height=720,framerate=30/1".into(),
        "!".into(),
        "fdsink".into(),
        "fd=1".into(),
        "sync=false".into(),
    ]
}

fn portal_capture_args(monitor: Option<&str>, format: &str) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-v".into(),
        "warning".into(),
        "-y".into(),
        "-copyts".into(),
        "-use_wallclock_as_timestamps".into(),
        "1".into(),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "yuv420p".into(),
        "-video_size".into(),
        PORTAL_SIZE.into(),
        "-framerate".into(),
        PORTAL_FPS.into(),
        "-i".into(),
        "pipe:0".into(),
    ];
    append_audio_and_output_args(&mut args, monitor, format);
    args
}

/// Set when the user dismissed the desktop portal's screen-sharing prompt.
/// The recorder stops retrying then, because every retry re-opens the prompt.
static PORTAL_CANCELLED: AtomicBool = AtomicBool::new(false);

/// True when the last portal request was cancelled by the user.
pub fn portal_cancelled() -> bool {
    PORTAL_CANCELLED.load(SeqCst)
}

const PORTAL_DEST: &str = "org.freedesktop.portal.Desktop";
const PORTAL_PATH: &str = "/org/freedesktop/portal/desktop";
const PORTAL_SCREENCAST: &str = "org.freedesktop.portal.ScreenCast";

fn portal_failed(context: &str, error: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("Wayland screen capture portal: {context}: {error}"))
}

/// The portal derives the request object path from the caller's unique bus
/// name (`:1.42` -> `1_42`) and the `handle_token` option, and emits
/// `org.freedesktop.portal.Request.Response` on that path. The match rule is
/// registered before the method call so the reply cannot race past it.
fn request_path(unique: &str, token: &str) -> String {
    let sender = unique.trim_start_matches(':').replace('.', "_");
    format!("/org/freedesktop/portal/desktop/request/{sender}/{token}")
}

/// Call one request-based ScreenCast method and wait for its `Response`
/// signal. Returns the results vardict of a successful (response 0) answer.
async fn portal_request<B>(
    conn: &zbus::Connection,
    method: &str,
    token: &str,
    body: &B,
    timeout: Duration,
) -> Result<HashMap<String, OwnedValue>>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    let unique = conn
        .unique_name()
        .map(|name| name.to_string())
        .ok_or_else(|| portal_failed(method, "session bus has no unique name"))?;
    let expected = request_path(&unique, token);
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .map_err(|e| portal_failed(method, e))?
        .member("Response")
        .map_err(|e| portal_failed(method, e))?
        .path(expected.as_str())
        .map_err(|e| portal_failed(method, e))?
        .build();
    let mut stream = zbus::MessageStream::for_match_rule(rule, conn, Some(8))
        .await
        .map_err(|e| portal_failed(method, e))?;
    let reply = tokio::time::timeout(
        timeout,
        conn.call_method(
            Some(PORTAL_DEST),
            PORTAL_PATH,
            Some(PORTAL_SCREENCAST),
            method,
            body,
        ),
    )
    .await
    .map_err(|_| portal_failed(method, "call timed out"))?
    .map_err(|e| portal_failed(method, e))?;
    let handle: OwnedObjectPath = reply
        .body()
        .deserialize()
        .map_err(|e| portal_failed(method, e))?;
    if handle.as_str() != expected {
        return Err(portal_failed(
            method,
            format!("unexpected request handle {handle}"),
        ));
    }
    let message = tokio::time::timeout(timeout, stream.next())
        .await
        .map_err(|_| portal_failed(method, "no response"))?
        .ok_or_else(|| portal_failed(method, "response stream closed"))?
        .map_err(|e| portal_failed(method, e))?;
    let (code, results): (u32, HashMap<String, OwnedValue>) = message
        .body()
        .deserialize()
        .map_err(|e| portal_failed(method, e))?;
    match code {
        0 => Ok(results),
        1 => {
            PORTAL_CANCELLED.store(true, SeqCst);
            Err(Error::Invalid(
                "Wayland screen capture was cancelled in the desktop portal".into(),
            ))
        }
        other => Err(portal_failed(method, format!("portal response {other}"))),
    }
}

/// `a{sv}` entries are variants; depending on how deep the response was
/// deserialized, a variant may still be wrapped in `Value::Value`.
fn unwrap_value<'a, 'b>(mut value: &'a Value<'b>) -> &'a Value<'b> {
    while let Value::Value(inner) = value {
        value = inner;
    }
    value
}

/// `CreateSession` returns the session handle as a variant; releases have used
/// both `s` and `o` for it, so accept either.
fn session_handle(results: &HashMap<String, OwnedValue>) -> Option<OwnedObjectPath> {
    match unwrap_value(results.get("session_handle")?) {
        Value::ObjectPath(path) => Some(OwnedObjectPath::from(path.clone())),
        Value::Str(text) => OwnedObjectPath::try_from(text.as_str().to_owned()).ok(),
        _ => None,
    }
}

/// `streams` in a ScreenCast `Start` response is `a(ua{sv})`: the `u` is the
/// PipeWire node id that pipewiresrc connects to.
fn first_stream_node(results: &HashMap<String, OwnedValue>) -> Option<u32> {
    let Value::Array(streams) = unwrap_value(results.get("streams")?) else {
        return None;
    };
    streams.inner().iter().find_map(|stream| match unwrap_value(stream) {
        Value::Structure(entry) => match entry.fields().first() {
            Some(Value::U32(node)) => Some(*node),
            _ => None,
        },
        _ => None,
    })
}

/// A live ScreenCast session. The portal connection must stay open for the
/// session (and its PipeWire node) to exist, so it is held here.
struct PortalStream {
    _conn: zbus::Connection,
    node: u32,
    remote: std::os::fd::OwnedFd,
}

async fn portal_stream() -> Result<PortalStream> {
    let conn = tokio::time::timeout(Duration::from_secs(10), zbus::Connection::session())
        .await
        .map_err(|_| portal_failed("session bus", "connect timed out"))?
        .map_err(|e| portal_failed("session bus", e))?;
    let id = uuid::Uuid::new_v4().simple().to_string();

    let token = format!("fullmoon_create_{id}");
    let session_token = format!("fullmoon_session_{id}");
    let mut options: HashMap<&str, Value> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("session_handle_token", Value::from(session_token.as_str()));
    let created = portal_request(
        &conn,
        "CreateSession",
        &token,
        &(options,),
        Duration::from_secs(30),
    )
    .await?;
    let session = session_handle(&created)
        .ok_or_else(|| portal_failed("CreateSession", format!("no session_handle in {created:?}")))?;

    // types 1 = monitors only, cursor_mode 2 = embed the cursor, one stream.
    // Each request-based method carries its own `handle_token`: without it the
    // portal invents a handle and the Response arrives on an unexpected path.
    let token = format!("fullmoon_select_{id}");
    let mut options: HashMap<&str, Value> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("types", Value::from(1u32));
    options.insert("multiple", Value::from(false));
    options.insert("cursor_mode", Value::from(2u32));
    portal_request(
        &conn,
        "SelectSources",
        &token,
        &(session.clone(), options),
        Duration::from_secs(30),
    )
    .await?;

    // Start is where a desktop portal may put its consent dialog in front of
    // the user, so it gets a generous deadline.
    let token = format!("fullmoon_start_{id}");
    let mut options: HashMap<&str, Value> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    let started = portal_request(
        &conn,
        "Start",
        &token,
        &(session.clone(), "", options),
        Duration::from_secs(120),
    )
    .await?;
    let node = first_stream_node(&started)
        .ok_or_else(|| portal_failed("Start", format!("no stream node in {started:?}")))?;

    let reply = tokio::time::timeout(
        Duration::from_secs(10),
        conn.call_method(
            Some(PORTAL_DEST),
            PORTAL_PATH,
            Some(PORTAL_SCREENCAST),
            "OpenPipeWireRemote",
            &(session.clone(), HashMap::<&str, Value>::new()),
        ),
    )
    .await
    .map_err(|_| portal_failed("OpenPipeWireRemote", "call timed out"))?
    .map_err(|e| portal_failed("OpenPipeWireRemote", e))?;
    let remote: zbus::zvariant::OwnedFd = reply
        .body()
        .deserialize()
        .map_err(|e| portal_failed("OpenPipeWireRemote", e))?;

    Ok(PortalStream {
        _conn: conn,
        node,
        remote: std::os::fd::OwnedFd::from(remote),
    })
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

/// Wayland: gst-launch-1.0 reads the portal's PipeWire node with the remote
/// fd the portal granted, pins it to 1280x720 I420 at 30 fps and writes raw
/// frames to stdout; ffmpeg encodes and segments that pipe exactly like the
/// x11grab input, so the GOP ring and `save()` are shared.
async fn capture_portal(
    exe: &Path,
    cwd: &Path,
    stream: &PortalStream,
    monitor: Option<&str>,
    format: &str,
) -> Result<()> {
    let raw = stream.remote.as_raw_fd();
    let mut gst = Command::new("gst-launch-1.0");
    gst.args(gst_args(stream.node))
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // recorder::stop() aborts the capture task, and a pipewiresrc blocked
        // on a silent portal stream never notices its stdout pipe is gone, so
        // the child has to die with the handle like the ffmpeg child does.
        .kill_on_drop(true);
    // Re-number the portal's PipeWire remote fd to a fixed descriptor in the
    // child only, so pipewiresrc connects with the portal's permission grant.
    unsafe {
        gst.pre_exec(move || {
            if libc::dup2(raw, GST_FD) < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
    let mut gst_child = gst
        .spawn()
        .map_err(|e| portal_failed("gst-launch-1.0", e))?;
    let gst_out = gst_child
        .stdout
        .take()
        .ok_or_else(|| portal_failed("gst-launch-1.0", "no stdout pipe"))?;
    let gst_stdio: Stdio = gst_out
        .try_into()
        .map_err(|e| portal_failed("gst-launch-1.0", e))?;
    let errlog = cwd.join("ffmpeg.log");
    let stderr = std::fs::File::create(&errlog)?;
    let mut child = match performance::background(exe)
        .current_dir(cwd)
        .args(portal_capture_args(monitor, format))
        .stdin(gst_stdio)
        .stdout(Stdio::piped())
        .stderr(Stdio::from(stderr))
        .spawn()
    {
        Ok(child) => child,
        Err(error) => {
            stop(&mut gst_child).await;
            return Err(error.into());
        }
    };
    let outcome = collect_segments(&mut child, cwd).await;
    stop(&mut child).await;
    stop(&mut gst_child).await;
    if let Ok(text) = tokio::fs::read_to_string(&errlog).await {
        let text = text.trim();
        if !text.is_empty() {
            let tail: String = text
                .chars()
                .rev()
                .take(2000)
                .collect::<String>()
                .chars()
                .rev()
                .collect();
            eprintln!("[clips] ffmpeg: {tail}");
        }
    }
    if let Some(mut err) = gst_child.stderr.take() {
        let mut text = String::new();
        let _ = tokio::time::timeout(
            Duration::from_secs(2),
            tokio::io::AsyncReadExt::read_to_string(&mut err, &mut text),
        )
        .await;
        if !text.trim().is_empty() {
            eprintln!("[clips] gst-launch: {}", text.trim());
        }
    }
    outcome?;
    Err(Error::Invalid("screen capture ended".into()))
}

async fn record_portal(exe: &Path, audio: &mut AudioMonitor) -> Result<()> {
    PORTAL_CANCELLED.store(false, SeqCst);
    let dir = PathBuf::from("/dev/shm").join(format!("fullmoon-{}", uuid::Uuid::new_v4()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let _scratch = Scratch(dir.clone());
    let stream = portal_stream().await?;
    eprintln!("[clips] Wayland portal ScreenCast node={}", stream.node);
    let mut attempt =
        capture_portal(exe, &dir, &stream, audio.device(), audio.format()).await;
    if let Err(error) = &attempt {
        eprintln!("[clips] Wayland portal capture attempt ended: {error}");
    }
    if attempt.is_err() && audio.device().is_some() && super::state() != 2 {
        // A screencast can stall before its first frame for reasons that have
        // nothing to do with audio (the compositor produced no new frame to
        // copy), so give the same stream one more chance with audio before
        // falling back to a silent clip.
        eprintln!("[clips] portal capture stalled before any segment; retrying with audio");
        attempt = capture_portal(exe, &dir, &stream, audio.device(), audio.format()).await;
        if let Err(error) = &attempt {
            eprintln!("[clips] Wayland portal capture attempt ended: {error}");
        }
        if attempt.is_err() && super::state() != 2 {
            eprintln!("[clips] capture audio failed before any segment; retrying video only");
            return capture_portal(exe, &dir, &stream, None, audio.format()).await;
        }
    }
    attempt
}

pub async fn record(pid: u32, kind: GameKind) -> Result<()> {
    let exe = clips::tool_for(&clips::load_settings().await, "ffmpeg");
    let mut audio = AudioMonitor::discover(&exe).await;
    if audio.device().is_none() {
        eprintln!("[clips] linux audio capture unavailable; recording video only");
    }
    match select_backend(pid, kind).await? {
        RecordBackend::X11 { display, window } => {
            record_x11(&exe, &display, window, pid, kind, &mut audio).await
        }
        RecordBackend::Wayland => record_wayland(&exe, pid, &mut audio).await,
        RecordBackend::Portal => record_portal(&exe, &mut audio).await,
    }
}

async fn record_x11(
    exe: &Path,
    display: &str,
    initial_window: u32,
    pid: u32,
    kind: GameKind,
    audio: &mut AudioMonitor,
) -> Result<()> {
    let dir = PathBuf::from("/dev/shm").join(format!("fullmoon-{}", uuid::Uuid::new_v4()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let _scratch = Scratch(dir.clone());
    let mut window = initial_window;
    let mut state = tokio::task::spawn_blocking(move || window_state(window))
        .await
        .ok()
        .flatten();
    // Consecutive reader attempts that closed no segment at all. An attempt
    // that served segments before the reader vanished was healthy; its end is
    // a transient interruption, not a reason to drop the replay buffer.
    let mut empty_attempts = 0u32;
    loop {
        let Some(current) = state else {
            // A display-mode toggle can destroy and recreate the game's
            // top-level X11 window. Rebind to the same process's new window
            // while keeping the RAM replay buffer and scratch directory.
            eprintln!("[clips] X11 window disappeared; waiting to resume capture");
            let replacement = loop {
                if let Some(window) = resolve_window(pid, kind).await {
                    break window;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            };
            eprintln!("[clips] X11 window replacement: {replacement:#x}");
            window = replacement;
            empty_attempts = 0;
            state = tokio::task::spawn_blocking(move || window_state(window))
                .await
                .ok()
                .flatten();
            continue;
        };
        if !current.viewable {
            eprintln!("[clips] X11 window is not viewable; waiting to resume capture");
            state = wait_window_state_change(window, current).await;
            empty_attempts = 0;
            continue;
        }
        for name in ["0.ts", "1.ts", "2.ts", "3.ts"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        let mut child = performance::background(exe)
            .current_dir(&dir)
            .args(record_args(display, window, audio.device(), audio.format()))
            .stdout(Stdio::piped())
            .spawn()?;
        let (collected, changed, audio_changed) = tokio::select! {
            result = collect_segments(&mut child, &dir) => (Some(result), false, false),
            _ = wait_window_state_change(window, current) => (None, true, false),
            _ = audio.wait_for_change() => (None, false, true),
        };
        let _ = child.kill().await;
        let _ = child.wait().await;
        let next = tokio::task::spawn_blocking(move || window_state(window))
            .await
            .ok()
            .flatten();
        if audio_changed {
            eprintln!("[clips] Pulse default sink changed; reopening the encoder");
            empty_attempts = 0;
            state = next;
            continue;
        }
        if changed || next != Some(current) {
            // An intentional reopen (resize, unmap/remap, display-mode
            // change) starts a fresh reader generation, so do not carry the
            // transient-exit budget across it.
            empty_attempts = 0;
            if let Some(next) = next {
                if next.viewable && next.size != current.size {
                    eprintln!("[clips] X11 window changed size; reopening the encoder");
                } else if next.viewable {
                    eprintln!("[clips] X11 window state changed; reopening the encoder");
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
            state = next;
            continue;
        }
        // The window is still viewable in the very state this reader started
        // with, yet the encoder exited on its own. x11grab drops its XGetImage
        // connection when a brief unmap/remap or resize/aspect blip (minimize
        // and restore, a display-mode toggle that settles back to the same
        // geometry) resolves between the 250 ms window polls, and can also
        // fail transiently. Reopen the encoder and keep the RAM replay buffer
        // instead of ending the recording session and discarding 30 s of play.
        let served = match collected {
            Some(Ok(served)) => served,
            Some(Err(e)) => {
                eprintln!("[clips] X11 segment reader failed: {e}");
                0
            }
            None => 0,
        };
        if served > 0 {
            empty_attempts = 0;
        } else {
            empty_attempts = empty_attempts.saturating_add(1);
        }
        if empty_attempts >= 5 {
            return Err(Error::Invalid("window capture ended".into()));
        }
        eprintln!("[clips] X11 screen reader exited; reopening the encoder");
        tokio::time::sleep(Duration::from_millis(200)).await;
        state = next;
        continue;
    }
}

enum WaylandPumpExit {
    Resized(crate::wayland_capture::WaylandCapture),
    OutputChanged,
    Unavailable(String),
    Stopped(crate::wayland_capture::WaylandCapture),
}

#[cfg(test)]
static WAYLAND_CAPTURE_CONNECTS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

fn note_wayland_connect() {
    #[cfg(test)]
    WAYLAND_CAPTURE_CONNECTS.fetch_add(1, Ordering::Relaxed);
}

async fn reconnect_wayland(
    pid: u32,
) -> Result<(
    crate::wayland_capture::WaylandCapture,
    crate::wayland_capture::OwnedFrame,
)> {
    let mut backoff = Duration::from_millis(200);
    loop {
        tokio::time::sleep(backoff).await;
        match tokio::task::spawn_blocking(move || {
            crate::wayland_capture::WaylandCapture::connect_and_capture(pid)
        })
        .await
        {
            Ok(Ok(pair)) => {
                note_wayland_connect();
                return Ok(pair);
            }
            Ok(Err(e)) => {
                eprintln!("[clips] Wayland output unavailable; waiting to reconnect: {e}");
            }
            Err(e) => return Err(Error::Invalid(format!("Wayland reconnect worker: {e}"))),
        }
        backoff = (backoff * 2).min(Duration::from_secs(1));
    }
}

async fn record_wayland(exe: &Path, pid: u32, audio: &mut AudioMonitor) -> Result<()> {
    let initial_capture = crate::wayland_capture::WaylandCapture::connect_for_pid(pid)?;
    note_wayland_connect();
    let mut next_capture = Some(initial_capture);
    let dir = PathBuf::from("/dev/shm").join(format!("fullmoon-{}", uuid::Uuid::new_v4()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let _scratch = Scratch(dir.clone());
    // An output mode change swaps the screencopy frame size. Disabling an
    // output makes the current screencopy connection permanently unusable.
    // Rebuild the capture connection and encoder, but keep the RAM replay
    // buffer and scratch directory intact across both events.
    loop {
        let (mut capture, first) = match next_capture.take() {
            Some(mut capture) => match capture.capture_owned() {
                Ok(first) => (capture, first),
                Err(e) => {
                    eprintln!("[clips] Wayland output unavailable; waiting to reconnect: {e}");
                    reconnect_wayland(pid).await?
                }
            },
            None => reconnect_wayland(pid).await?,
        };
        if let Some(output) = capture.output_name() {
            eprintln!("[clips] Wayland capture output: {output}");
        }
        let info = first.info;
        for name in ["0.ts", "1.ts", "2.ts", "3.ts"] {
            let _ = std::fs::remove_file(dir.join(name));
        }
        let mut child = performance::background(exe)
            .current_dir(&dir)
            .args(record_args_wayland(info, audio.device(), audio.format()))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or_else(|| Error::Invalid("Wayland video pipe".into()))?;
        crate::wayland_capture::write_packed_async(&mut stdin, info, &first.data).await?;
        let handle = tokio::runtime::Handle::current();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = stop.clone();
        let pump = tokio::task::spawn_blocking(move || -> Result<WaylandPumpExit> {
            let mut sink = stdin;
            let interval = Duration::from_nanos(1_000_000_000 / WAYLAND_FPS as u64);
            let mut next = Instant::now() + interval;
            let mut next_output_check = Instant::now() + WAYLAND_OUTPUT_CHECK;
            loop {
                let now = Instant::now();
                if next > now {
                    std::thread::sleep(next - now);
                }
                if stop_worker.load(Ordering::Relaxed) {
                    return Ok(WaylandPumpExit::Stopped(capture));
                }
                if Instant::now() >= next_output_check {
                    next_output_check = Instant::now() + WAYLAND_OUTPUT_CHECK;
                    if !capture.output_matches_pid(pid) {
                        return Ok(WaylandPumpExit::OutputChanged);
                    }
                }
                let frame = match capture.capture() {
                    Ok(frame) => frame,
                    Err(_) if stop_worker.load(Ordering::Relaxed) => {
                        return Ok(WaylandPumpExit::Stopped(capture));
                    }
                    Err(e) => return Ok(WaylandPumpExit::Unavailable(e.to_string())),
                };
                if frame.info != info {
                    return Ok(WaylandPumpExit::Resized(capture));
                }
                if let Err(e) = handle.block_on(crate::wayland_capture::write_packed_async(
                    &mut sink,
                    frame.info,
                    frame.data(),
                )) {
                    if stop_worker.load(Ordering::Relaxed) {
                        return Ok(WaylandPumpExit::Stopped(capture));
                    }
                    return Err(Error::Invalid(format!("Wayland video pipe: {e}")));
                }
                next += interval;
                if next < Instant::now() {
                    next = Instant::now();
                }
            }
        });
        let (collected, audio_changed) = tokio::select! {
            result = collect_segments(&mut child, &dir) => (result, false),
            _ = audio.wait_for_change() => (Ok(0), true),
        };
        stop.store(true, Ordering::Relaxed);
        let _ = child.kill().await;
        let _ = child.wait().await;
        let outcome = match pump.await {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(e)) => return Err(e),
            Err(e) => return Err(Error::Invalid(format!("Wayland capture worker: {e}"))),
        };
        let _ = collected?;
        if audio_changed {
            match outcome {
                WaylandPumpExit::Resized(capture) | WaylandPumpExit::Stopped(capture) => {
                    next_capture = Some(capture);
                }
                _ => {}
            }
            eprintln!("[clips] Pulse default sink changed; reopening the encoder");
            continue;
        }
        match outcome {
            WaylandPumpExit::Resized(capture) => {
                eprintln!("[clips] Wayland output changed; reopening the encoder at the new size");
                next_capture = Some(capture);
            }
            WaylandPumpExit::OutputChanged => {
                eprintln!(
                    "[clips] Wayland game view moved to another output; reconnecting capture"
                );
            }
            WaylandPumpExit::Unavailable(reason) => {
                eprintln!("[clips] Wayland output unavailable; waiting to reconnect: {reason}");
            }
            WaylandPumpExit::Stopped(_) => {
                return Err(Error::Invalid("Wayland screen capture ended".into()));
            }
        }
    }
}

/// Remux the closed GOPs in the RAM replay buffer and report the wall-clock
/// instant the newest segment's media timeline ends on. That is the real end
/// of the saved clip: the buffer never includes the still-open GOP, and the
/// timestamp comes from the capture's own wall clock, so encoder, muxer and
/// audio interleaving latency cannot shift the event markers.
pub async fn save_anchored() -> Result<Option<(PathBuf, Option<SystemTime>)>> {
    let (segments, ended) = {
        let buffer = GOP.lock().await;
        let Some((_, ended)) = buffer.back() else {
            return Ok(None);
        };
        let ended = *ended;
        let segments: Vec<_> = buffer.iter().map(|(data, _)| data.clone()).collect();
        (segments, ended)
    };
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
    Ok(Some((dest, ended)))
}

pub async fn save() -> Result<Option<PathBuf>> {
    Ok(save_anchored().await?.map(|(path, _)| path))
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

    #[test]
    fn alsa_capture_args_mux_the_default_device_as_aac() {
        let video = record_args(":0", 7, None, "alsa");
        assert_eq!(value(&video, "-window_id"), Some("7"));
        assert_eq!(value(&video, "-i"), Some(":0"));
        assert_eq!(video.iter().filter(|a| *a == "-i").count(), 1);
        assert!(!video.iter().any(|a| a == "-c:a"));
        assert!(video.iter().any(|a| a == "-an"));

        let with = record_args(":0", 7, Some("default"), "alsa");
        assert!(with.windows(4).any(|w| {
            w[0] == "-f" && w[1] == "alsa" && w[2] == "-i" && w[3] == "default"
        }));
        assert!(with.windows(2).any(|w| w[0] == "-map" && w[1] == "0:v:0"));
        assert!(with.windows(2).any(|w| w[0] == "-map" && w[1] == "1:a:0"));
        assert_eq!(value(&with, "-c:a"), Some("aac"));
        assert_eq!(value(&with, "-b:a"), Some("128k"));
        assert_eq!(value(&with, "-ar"), Some("48000"));
        assert_eq!(value(&with, "-ac"), Some("2"));
        assert!(!with.iter().any(|a| a == "-an"));
        assert_eq!(with.last().unwrap(), "%d.ts");
    }

    #[test]
    fn portal_request_path_derives_from_the_unique_bus_name() {
        assert_eq!(
            request_path(":1.42", "fullmoon_create_abc"),
            "/org/freedesktop/portal/desktop/request/1_42/fullmoon_create_abc"
        );
        assert_eq!(
            request_path(":1.7", "tok"),
            "/org/freedesktop/portal/desktop/request/1_7/tok"
        );
    }

    #[test]
    fn portal_responses_yield_the_session_and_pipewire_node() {
        // CreateSession has carried `session_handle` as both `s` and `o`.
        let mut created = HashMap::new();
        created.insert(
            "session_handle".to_owned(),
            OwnedValue::try_from(Value::from(
                "/org/freedesktop/portal/desktop/session/1_42/fullmoon",
            ))
            .unwrap(),
        );
        assert_eq!(
            session_handle(&created).unwrap().as_str(),
            "/org/freedesktop/portal/desktop/session/1_42/fullmoon"
        );
        let mut created = HashMap::new();
        created.insert(
            "session_handle".to_owned(),
            OwnedValue::try_from(Value::ObjectPath(
                zbus::zvariant::ObjectPath::try_from(
                    "/org/freedesktop/portal/desktop/session/1_42/obj",
                )
                .unwrap(),
            ))
            .unwrap(),
        );
        assert_eq!(
            session_handle(&created).unwrap().as_str(),
            "/org/freedesktop/portal/desktop/session/1_42/obj"
        );
        assert_eq!(session_handle(&HashMap::new()), None);

        // Start: `streams` is a(ua{sv}); the first u is the PipeWire node id.
        let mut props: HashMap<&str, Value> = HashMap::new();
        props.insert("position", Value::from((0i32, 0i32)));
        let entry = zbus::zvariant::Structure::from((42u32, props));
        let array = zbus::zvariant::Array::from(vec![Value::from(entry)]);
        let mut started = HashMap::new();
        started.insert(
            "streams".to_owned(),
            OwnedValue::try_from(Value::from(array)).unwrap(),
        );
        assert_eq!(first_stream_node(&started), Some(42));
        assert_eq!(first_stream_node(&HashMap::new()), None);
        let mut empty = HashMap::new();
        empty.insert(
            "streams".to_owned(),
            OwnedValue::try_from(Value::from(zbus::zvariant::Array::from(
                Vec::<Value>::new(),
            )))
            .unwrap(),
        );
        assert_eq!(first_stream_node(&empty), None);
    }

    #[test]
    fn gst_and_ffmpeg_args_pin_the_portal_stream() {
        let gst = gst_args(42);
        assert!(gst.windows(2).any(|w| w == ["pipewiresrc", "fd=9"]));
        assert!(gst.contains(&"target-object=42".to_owned()));
        assert!(gst.contains(
            &"video/x-raw,format=I420,width=1280,height=720,framerate=30/1".to_owned()
        ));
        assert_eq!(gst.last().unwrap(), "sync=false");

        let video = portal_capture_args(None, "pulse");
        assert!(video.windows(2).any(|w| w == ["-f", "rawvideo"]));
        assert!(video.windows(2).any(|w| w == ["-video_size", "1280x720"]));
        assert!(video.windows(2).any(|w| w == ["-framerate", "30"]));
        assert!(video.windows(2).any(|w| w == ["-i", "pipe:0"]));
        assert_eq!(video.iter().filter(|a| *a == "-i").count(), 1);
        assert!(!video.contains(&"-c:a".to_owned()));
        assert_eq!(value(&video, "-segment_list_type"), Some("csv"));
        assert_eq!(video.last().unwrap(), "%d.ts");

        let with = portal_capture_args(Some("fullmoon_test.monitor"), "pulse");
        assert_eq!(with.iter().filter(|a| *a == "-i").count(), 2);
        assert!(with.windows(2).any(|w| w == ["-c:a", "aac"]));
        assert_eq!(with.last().unwrap(), "%d.ts");

        let alsa = portal_capture_args(Some("default"), "alsa");
        assert!(alsa.windows(4).any(|w| {
            w[0] == "-f" && w[1] == "alsa" && w[2] == "-i" && w[3] == "default"
        }));
    }

    #[test]
    fn wayland_only_session_reports_x11_required() {
        assert_eq!(require_display(Some(":0"), Some("wayland-0")).unwrap(), ":0");
        assert_eq!(require_display(Some(" :1 "), None).unwrap(), ":1");
        let err = require_display(None, Some("wayland-0"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("Wayland") && err.contains("X11"), "{err}");
        let err = require_display(Some("   "), Some("wayland-0"))
            .unwrap_err()
            .to_string();
        assert!(err.contains("Wayland"), "{err}");
        assert_eq!(
            require_display(None, Some(" ")).unwrap_err().to_string(),
            "X11 required"
        );
        assert_eq!(
            require_display(None, None).unwrap_err().to_string(),
            "X11 required"
        );
        assert!(wayland_only_display(None, Some("wayland-0")));
        assert!(wayland_only_display(Some("  "), Some("wayland-0")));
        assert!(!wayland_only_display(Some(":0"), Some("wayland-0")));
        assert!(!wayland_only_display(None, Some(" ")));
        assert!(!wayland_only_display(None, None));
    }

    fn x11_client_list_ids() -> Option<Vec<u32>> {
        let (conn, screen) = x11rb::connect(None).ok()?;
        let root = conn.setup().roots[screen].root;
        let atom = conn
            .intern_atom(true, b"_NET_CLIENT_LIST")
            .ok()?
            .reply()
            .ok()?
            .atom;
        let list = conn
            .get_property(false, root, atom, AtomEnum::WINDOW, 0, 4096)
            .ok()?
            .reply()
            .ok()?;
        let ids: Vec<u32> = list.value32()?.collect();
        Some(ids)
    }

    fn no_net_wm_pid(window: u32) -> bool {
        let Ok((conn, _)) = x11rb::connect(None) else {
            return false;
        };
        let Some(atom) = conn
            .intern_atom(true, b"_NET_WM_PID")
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|reply| reply.atom)
        else {
            return false;
        };
        conn.get_property(false, window, atom, AtomEnum::ANY, 0, 1)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .map(|prop| {
                prop.value32()
                    .and_then(|mut values| values.next())
                    .is_none()
            })
            .unwrap_or(false)
    }

    fn sway_x11_entries_for_pid(pid: u32) -> Option<Vec<(u32, u64)>> {
        fn collect(node: &serde_json::Value, pid: u32, out: &mut Vec<(u32, u64)>) {
            if node.get("pid").and_then(serde_json::Value::as_u64) == Some(pid as u64) {
                let window = node
                    .get("window")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|value| u32::try_from(value).ok());
                let id = node.get("id").and_then(serde_json::Value::as_u64);
                if let (Some(window), Some(id)) = (window, id) {
                    if window != 0 && !out.iter().any(|(known, _)| *known == window) {
                        out.push((window, id));
                    }
                }
            }
            for key in ["nodes", "floating_nodes"] {
                if let Some(children) = node.get(key).and_then(serde_json::Value::as_array) {
                    for child in children {
                        collect(child, pid, out);
                    }
                }
            }
        }
        let output = std::process::Command::new("swaymsg")
            .args(["-t", "get_tree", "-r"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let tree = serde_json::from_slice::<serde_json::Value>(&output.stdout).ok()?;
        let mut entries = Vec::new();
        collect(&tree, pid, &mut entries);
        Some(entries)
    }

    fn move_sway_window(con_id: u64, x: i32, y: i32) -> bool {
        for command in [
            format!("[con_id={con_id}] floating enable"),
            format!("[con_id={con_id}] move position {x} {y}"),
        ] {
            let ok = std::process::Command::new("swaymsg")
                .arg(&command)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|status| status.success())
                .unwrap_or(false);
            if !ok {
                return false;
            }
        }
        true
    }

    async fn decoded_clip_background(ffmpeg: &Path, out: &Path) -> (u8, u8, u8) {
        let rgb = tokio::process::Command::new(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(out)
            .args([
                "-frames:v",
                "1",
                "-vf",
                "scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-",
            ])
            .output()
            .await
            .expect("decode Wayland RGB frame");
        assert!(
            rgb.status.success() && rgb.stdout.len() == 160 * 90 * 3,
            "Wayland clip RGB frame unavailable: {}",
            String::from_utf8_lossy(&rgb.stderr)
        );
        let edge = 16usize;
        let mut sums = [0u64; 3];
        for y in (90 - edge)..90 {
            for x in (160 - edge)..160 {
                let offset = (y * 160 + x) * 3;
                for channel in 0..3 {
                    sums[channel] += rgb.stdout[offset + channel] as u64;
                }
            }
        }
        let count = (edge * edge) as u64;
        (
            (sums[0] / count) as u8,
            (sums[1] / count) as u8,
            (sums[2] / count) as u8,
        )
    }

    async fn decoded_clip_backgrounds(ffmpeg: &Path, out: &Path) -> Vec<(u8, u8, u8)> {
        let rgb = tokio::process::Command::new(ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(out)
            .args([
                "-vf",
                "fps=1,scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgb24",
                "-",
            ])
            .output()
            .await
            .expect("decode Wayland RGB frames");
        assert!(
            rgb.status.success(),
            "Wayland RGB frames unavailable: {}",
            String::from_utf8_lossy(&rgb.stderr)
        );
        let frame_len = 160 * 90 * 3;
        let edge = 16usize;
        let count = (edge * edge) as u64;
        let mut frames = Vec::new();
        for frame in rgb.stdout.chunks_exact(frame_len) {
            let mut sums = [0u64; 3];
            for y in (90 - edge)..90 {
                for x in (160 - edge)..160 {
                    let offset = (y * 160 + x) * 3;
                    for channel in 0..3 {
                        sums[channel] += frame[offset + channel] as u64;
                    }
                }
            }
            frames.push((
                (sums[0] / count) as u8,
                (sums[1] / count) as u8,
                (sums[2] / count) as u8,
            ));
        }
        frames
    }

    fn assert_clip_background(background: &str, r: u8, g: u8, b: u8) {
        match background {
            "red" => assert!(r > b + 40, "Wayland clip is not red: r={r} g={g} b={b}"),
            "blue" => assert!(b > r + 40, "Wayland clip is not blue: r={r} g={g} b={b}"),
            other => panic!("unknown CAPTURE_BACKGROUND {other}"),
        }
    }

    #[test]
    fn preferred_window_prefers_viewable_then_area_then_id() {
        assert!(preferred_window((400, true, 2), None));
        assert!(!preferred_window((500, false, 3), Some((400, true, 2))));
        assert!(!preferred_window((800, false, 1), Some((400, true, 2))));
        assert!(preferred_window((400, true, 1), Some((400, false, 2))));
        assert!(preferred_window((500, false, 3), Some((400, false, 2))));
        assert!(!preferred_window((300, false, 1), Some((400, false, 2))));
        assert!(preferred_window((400, true, 5), Some((400, true, 7))));
        assert!(!preferred_window((400, true, 9), Some((400, true, 7))));
    }

    #[test]
    fn pulse_info_fallback_finds_the_default_sink() {
        let info = "Server Name: pulseaudio\nDefault Sink: alsa_output.analog-stereo\nDefault Source: alsa_input.mic\n";
        assert_eq!(
            parse_default_sink(info).as_deref(),
            Some("alsa_output.analog-stereo")
        );
        assert_eq!(parse_default_sink("Server Name: pulseaudio\n"), None);
        assert_eq!(parse_default_sink("Default Sink: @DEFAULT_SINK@\n"), None);
        assert_eq!(parse_default_sink("Default Sink: (null)\n"), None);
        assert_eq!(usable_sink("(null)"), None);
    }

    #[test]
    fn short_sink_listing_tracks_the_default_sink_index() {
        let listing = "51\tfma\tPipeWire\tfloat32le 2ch 48000Hz\tSUSPENDED\n54\tfmb\tPipeWire\tfloat32le 2ch 48000Hz\tIDLE\n";
        assert_eq!(short_sink_index(listing, "fma"), Some(51));
        assert_eq!(short_sink_index(listing, "fmb"), Some(54));
        assert_eq!(short_sink_index(listing, "missing"), None);
        assert_eq!(short_sink_index("not-an-index\tfma\tPipeWire", "fma"), None);
    }

    #[test]
    fn cpu_capture_without_a_pulse_monitor_stays_video_only() {
        let args = record_args(":99", 42, None, "pulse");
        assert_eq!(value(&args, "-f"), Some("x11grab"));
        assert_eq!(value(&args, "-window_id"), Some("42"));
        assert_eq!(value(&args, "-segment_time"), Some("1"));
        assert_eq!(value(&args, "-segment_list_type"), Some("csv"));
        assert!(args.iter().any(|arg| arg == "-copyts"));
        assert!(args.windows(2).any(|w| {
            w[0] == "-use_wallclock_as_timestamps" && w[1] == "1"
        }));
        assert!(args.iter().any(|arg| arg == "-an"));
        assert!(!args.iter().any(|arg| arg == "pulse"));
        assert!(!args.iter().any(|arg| arg == "aac"));
    }

    #[test]
    fn segment_list_end_anchors_only_to_recent_wall_clock_times() {
        let now = SystemTime::now();
        let end = now - Duration::from_millis(1450);
        let secs = end.duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
        let line = format!("2.ts,{:.6},{secs:.6}", secs - 1.0);
        let parsed = parse_segment_end(&line, now).expect("epoch segment end");
        let drift = parsed
            .duration_since(end)
            .or_else(|e| Ok::<_, std::time::SystemTimeError>(e.duration()))
            .unwrap();
        assert!(drift < Duration::from_millis(1));
        // A relative timeline (no -copyts) must never become a 1970 anchor.
        assert_eq!(parse_segment_end("2.ts,1.400000,2.400000", now), None);
        assert_eq!(parse_segment_end("2.ts", now), None);
        assert_eq!(parse_segment_end("2.ts,0,NaN", now), None);
        assert_eq!(parse_segment_end("2.ts,0,-5", now), None);
        assert_eq!(parse_segment_end("2.ts,0,1e300", now), None);
        let future = now + Duration::from_secs(60);
        let future_secs = future.duration_since(UNIX_EPOCH).unwrap().as_secs_f64();
        assert_eq!(
            parse_segment_end(&format!("1.ts,0,{future_secs}"), now),
            None
        );
    }

    #[test]
    fn cpu_capture_muxes_the_pulse_monitor_as_aac() {
        let args = record_args(":99", 42, Some("fmnull.monitor"), "pulse");
        assert!(args.windows(4).any(|w| {
            w[0] == "-f" && w[1] == "pulse" && w[2] == "-i" && w[3] == "fmnull.monitor"
        }));
        // Both inputs carry wall-clock timestamps so audio stays in the same
        // clock domain as the video.
        assert_eq!(
            args.iter()
                .filter(|arg| arg.as_str() == "-use_wallclock_as_timestamps")
                .count(),
            2
        );
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "0:v:0"));
        assert!(args.windows(2).any(|w| w[0] == "-map" && w[1] == "1:a:0"));
        assert_eq!(value(&args, "-c:a"), Some("aac"));
        assert_eq!(value(&args, "-b:a"), Some("128k"));
        assert_eq!(value(&args, "-ar"), Some("48000"));
        assert_eq!(value(&args, "-ac"), Some("2"));
        assert!(!args.iter().any(|arg| arg == "-an"));
    }

    #[test]
    fn wayland_capture_uses_rawvideo_and_stays_video_only_without_pulse() {
        let args = record_args_wayland(
            crate::wayland_capture::FrameInfo {
                width: 1280,
                height: 720,
                stride: 5120,
                format: crate::wayland_capture::PixelFormat::Bgr0,
            },
            None,
            "pulse",
        );
        assert_eq!(value(&args, "-f"), Some("rawvideo"));
        assert_eq!(value(&args, "-pix_fmt"), Some("bgr0"));
        assert_eq!(value(&args, "-s"), Some("1280x720"));
        assert_eq!(value(&args, "-framerate"), Some("30"));
        assert_eq!(value(&args, "-i"), Some("pipe:0"));
        assert_eq!(value(&args, "-segment_list_type"), Some("csv"));
        assert!(args.iter().any(|arg| arg == "-copyts"));
        assert!(args.windows(2).any(|w| {
            w[0] == "-use_wallclock_as_timestamps" && w[1] == "1"
        }));
        assert!(args.iter().any(|arg| arg == "-an"));
        assert!(!args.iter().any(|arg| arg == "x11grab"));
    }

    #[test]
    fn wayland_capture_muxes_the_pulse_monitor_as_aac() {
        let args = record_args_wayland(
            crate::wayland_capture::FrameInfo {
                width: 1280,
                height: 720,
                stride: 5120,
                format: crate::wayland_capture::PixelFormat::Bgr0,
            },
            Some("fmnull.monitor"),
            "pulse",
        );
        assert!(args.windows(4).any(|w| {
            w[0] == "-f" && w[1] == "pulse" && w[2] == "-i" && w[3] == "fmnull.monitor"
        }));
        assert_eq!(value(&args, "-c:a"), Some("aac"));
        assert_eq!(value(&args, "-b:a"), Some("128k"));
        assert_eq!(value(&args, "-ar"), Some("48000"));
        assert_eq!(value(&args, "-ac"), Some("2"));
        assert!(!args.iter().any(|arg| arg == "-an"));
    }

    #[tokio::test]
    #[ignore = "needs a running sway/Wayland session and weston-simple-shm"]
    async fn real_wayland_capture() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("weston-simple-shm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("weston-simple-shm");
        tokio::time::sleep(Duration::from_millis(700)).await;

        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let pid = client.id().unwrap_or(0);
        if let Ok(expected_output) = std::env::var("CAPTURE_OUTPUT") {
            crate::wayland_capture::place_test_client_on_output(pid, &expected_output).await;
        }
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 6 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        assert!(
            segments >= 6,
            "Wayland capture produced only {segments} closed segments"
        );
        let saved = save().await.unwrap().unwrap();
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args([
                "-vf",
                "fps=4,scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-",
            ])
            .output()
            .await
            .expect("decode Wayland clip");
        assert!(
            decoded.status.success(),
            "Wayland clip could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frame_len = 160 * 90;
        let frames: Vec<&[u8]> = decoded.stdout.chunks_exact(frame_len).collect();
        assert!(
            frames.len() >= 4,
            "too few decoded frames: {}",
            frames.len()
        );
        let mean = decoded.stdout.iter().map(|&b| b as u64).sum::<u64>() as f64
            / decoded.stdout.len() as f64;
        let max_diff = frames
            .windows(2)
            .map(|pair| {
                pair[0]
                    .iter()
                    .zip(pair[1])
                    .map(|(&a, &b)| (a as i32 - b as i32).unsigned_abs())
                    .sum::<u32>() as f64
                    / frame_len as f64
            })
            .fold(0.0f64, f64::max);
        assert!(mean > 1.0, "Wayland clip is black (mean={mean:.2})");
        assert!(
            max_diff > 0.5,
            "Wayland clip has no moving frames (max_diff={max_diff:.2})"
        );
        if let Ok(background) = std::env::var("CAPTURE_BACKGROUND") {
            let (r, g, b) = decoded_clip_background(&ffmpeg, &out).await;
            assert_clip_background(&background, r, g, b);
            println!("wayland_clip_background={background} r={r} g={g} b={b} edge=16");
        }
        println!(
            "wayland_capture bytes={bytes} segments={segments} frames={} mean_luma={mean:.2} max_frame_diff={max_diff:.2} path={}",
            frames.len(),
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a 2-output sway/Wayland session and a delayed weston-simple-shm"]
    async fn real_wayland_delayed_window() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let background = std::env::var("CAPTURE_BACKGROUND").expect("CAPTURE_BACKGROUND");
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let mut client = tokio::process::Command::new("sh")
            .args(["-c", "sleep 1.5; exec weston-simple-shm"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("delayed weston-simple-shm");
        let pid = client.id().unwrap_or(0);
        let started = Instant::now();
        let backend = select_backend(pid, GameKind::Pubg)
            .await
            .expect("Wayland backend for delayed view");
        let ready_ms = started.elapsed().as_millis();
        assert!(
            matches!(backend, RecordBackend::Wayland),
            "expected Wayland backend for delayed native view"
        );
        assert!(
            ready_ms < 6000,
            "Wayland backend waited too long for a native view: {ready_ms}ms"
        );
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..120 {
            if GOP.lock().await.len() >= 6 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        assert!(
            segments >= 6,
            "delayed Wayland capture produced only {segments} closed segments"
        );
        let saved = save().await.unwrap().unwrap();
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let (r, g, b) = decoded_clip_background(&ffmpeg, &out).await;
        assert_clip_background(&background, r, g, b);
        println!(
            "wayland_delayed_clip bytes={bytes} segments={segments} ready_ms={ready_ms} background={background} r={r} g={g} b={b}"
        );
    }

    #[test]
    fn wm_class_is_split_into_instance_and_class() {
        assert_eq!(
            split_wm_class("fullmoon-target\0Xmessage\0"),
            (Some("fullmoon-target"), Some("Xmessage"))
        );
        assert_eq!(
            split_wm_class("only-instance"),
            (Some("only-instance"), None)
        );
        assert_eq!(split_wm_class(""), (None, None));
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a real XWayland session and an X11 client without _NET_WM_PID"]
    async fn real_xwayland_window_without_pid() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("xmessage")
            .args([
                "-name",
                "fullmoon-x11",
                "-title",
                "PUBG XWayland",
                "-geometry",
                "400x200+60+60",
                "hello",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("xmessage");
        let pid = client.id().unwrap_or(0);
        let started = Instant::now();
        let selected = select_backend(pid, GameKind::Pubg).await;
        let ready_ms = started.elapsed().as_millis();
        let (display, window) = match selected {
            Ok(RecordBackend::X11 { display, window }) => (display, window),
            _ => {
                let _ = client.kill().await;
                let _ = client.wait().await;
                panic!("expected X11 window capture for XWayland client");
            }
        };
        assert!(
            ready_ms < 4000,
            "XWayland title fallback waited too long: {ready_ms}ms"
        );
        let (conn, _) = x11rb::connect(None).expect("X11 connection");
        let pid_atom = conn
            .intern_atom(false, b"_NET_WM_PID")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let property = conn
            .get_property(false, window, pid_atom, AtomEnum::ANY, 0, 1)
            .unwrap()
            .reply()
            .unwrap();
        assert!(
            property.value32().and_then(|mut v| v.next()).is_none(),
            "xmessage unexpectedly has _NET_WM_PID"
        );

        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 6 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        if segments < 6 {
            capture.abort();
            let _ = capture.await;
            let _ = client.kill().await;
            let _ = client.wait().await;
            panic!("X11 window capture produced only {segments} closed segments");
        }
        let saved = save().await.unwrap().unwrap();
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args([
                "-vf",
                "fps=4,scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-",
            ])
            .output()
            .await
            .expect("decode XWayland clip");
        assert!(
            decoded.status.success(),
            "XWayland clip could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frame_len = 160 * 90;
        let frames: Vec<&[u8]> = decoded.stdout.chunks_exact(frame_len).collect();
        assert!(
            frames.len() >= 4,
            "too few decoded frames: {}",
            frames.len()
        );
        let mean = decoded.stdout.iter().map(|&b| b as u64).sum::<u64>() as f64
            / decoded.stdout.len() as f64;
        assert!(mean > 1.0, "XWayland window clip is black (mean={mean:.2})");
        println!(
            "xwayland_window ready_ms={ready_ms} display={display} window={window:#x} pid_property=false bytes={bytes} segments={segments} frames={} mean_luma={mean:.2} path={}",
            frames.len(),
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a real XWayland session with duplicate-titled X11 clients without _NET_WM_PID"]
    async fn real_xwayland_duplicate_title_window() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let spawn = |name: &str, geometry: &str, text: &str| {
            tokio::process::Command::new("xmessage")
                .args([
                    "-name",
                    name,
                    "-title",
                    "PUBG Duplicate",
                    "-geometry",
                    geometry,
                    text,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .expect("xmessage")
        };
        let mut decoy = spawn("fullmoon-decoy", "400x200+40+40", "decoy");
        let mut client = spawn("fullmoon-target", "400x200+480+40", "target");
        let pid = client.id().unwrap_or(0);
        let started = Instant::now();
        let selected = select_backend(pid, GameKind::Pubg).await;
        let ready_ms = started.elapsed().as_millis();
        let (display, window) = match selected {
            Ok(RecordBackend::X11 { display, window }) => (display, window),
            _ => {
                let _ = decoy.kill().await;
                let _ = client.kill().await;
                let _ = decoy.wait().await;
                let _ = client.wait().await;
                panic!("expected X11 window capture for duplicate-titled XWayland client");
            }
        };
        assert!(
            ready_ms < 4000,
            "duplicate-title XWayland fallback waited too long: {ready_ms}ms"
        );
        let (conn, _) = x11rb::connect(None).expect("X11 connection");
        let pid_atom = conn
            .intern_atom(false, b"_NET_WM_PID")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let property = conn
            .get_property(false, window, pid_atom, AtomEnum::ANY, 0, 1)
            .unwrap()
            .reply()
            .unwrap();
        assert!(
            property.value32().and_then(|mut v| v.next()).is_none(),
            "xmessage unexpectedly has _NET_WM_PID"
        );
        let class = text_property(&conn, window, AtomEnum::WM_CLASS.into(), AtomEnum::STRING)
            .unwrap_or_default();
        assert!(
            class.contains("fullmoon-target"),
            "selected the wrong duplicate-titled window: WM_CLASS={class:?}"
        );
        let client_list = conn
            .get_property(
                false,
                conn.setup().roots[0].root,
                conn.intern_atom(false, b"_NET_CLIENT_LIST")
                    .unwrap()
                    .reply()
                    .unwrap()
                    .atom,
                AtomEnum::WINDOW,
                0,
                4096,
            )
            .unwrap()
            .reply()
            .unwrap();
        let net_name = conn
            .intern_atom(false, b"_NET_WM_NAME")
            .unwrap()
            .reply()
            .unwrap()
            .atom;
        let duplicate_titles = client_list
            .value32()
            .unwrap()
            .filter(|id| {
                let title = text_property(&conn, *id, net_name, AtomEnum::ANY)
                    .or_else(|| text_property(&conn, *id, AtomEnum::WM_NAME.into(), AtomEnum::ANY))
                    .unwrap_or_default();
                title.trim_end_matches('\0') == "PUBG Duplicate"
            })
            .count();
        assert_eq!(
            duplicate_titles, 2,
            "expected two duplicate-titled X11 windows, saw {duplicate_titles}"
        );

        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 6 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        if segments < 6 {
            capture.abort();
            let _ = capture.await;
            let _ = decoy.kill().await;
            let _ = client.kill().await;
            let _ = decoy.wait().await;
            let _ = client.wait().await;
            panic!("duplicate-title X11 capture produced only {segments} closed segments");
        }
        let saved = save().await.unwrap().unwrap();
        capture.abort();
        let _ = capture.await;
        let _ = decoy.kill().await;
        let _ = client.kill().await;
        let _ = decoy.wait().await;
        let _ = client.wait().await;
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args([
                "-vf",
                "fps=4,scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-",
            ])
            .output()
            .await
            .expect("decode duplicate-title clip");
        assert!(
            decoded.status.success(),
            "duplicate-title clip could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frame_len = 160 * 90;
        let frames: Vec<&[u8]> = decoded.stdout.chunks_exact(frame_len).collect();
        assert!(
            frames.len() >= 4,
            "too few decoded frames: {}",
            frames.len()
        );
        let mean = decoded.stdout.iter().map(|&b| b as u64).sum::<u64>() as f64
            / decoded.stdout.len() as f64;
        assert!(mean > 1.0, "duplicate-title clip is black (mean={mean:.2})");
        println!(
            "xwayland_dup_title ready_ms={ready_ms} display={display} window={window:#x} class=fullmoon-target pid_property=false duplicate_titles={duplicate_titles} bytes={bytes} segments={segments} frames={} mean_luma={mean:.2} path={}",
            frames.len(),
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a sway headless output that can be resized at runtime"]
    async fn real_wayland_output_resize_keeps_recording() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let output = std::env::var("CAPTURE_OUTPUT").unwrap_or_else(|_| "HEADLESS-1".to_string());
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("weston-simple-shm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("weston-simple-shm");
        tokio::time::sleep(Duration::from_millis(700)).await;
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let pid = client.id().unwrap_or(0);

        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let before = GOP.lock().await.len();
        if before < 3 || capture.is_finished() {
            capture.abort();
            let _ = capture.await;
            let _ = client.kill().await;
            let _ = client.wait().await;
            panic!("Wayland capture did not start before resize (segments={before})");
        }
        let status = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "mode", "--custom", "800x600"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("swaymsg resize");
        assert!(status.success(), "swaymsg output resize failed");
        let mut after = before;
        for _ in 0..80 {
            after = GOP.lock().await.len();
            if capture.is_finished() || after >= before + 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let alive = !capture.is_finished();
        let saved = if alive { save().await.unwrap() } else { None };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        let _ = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "mode", "--custom", "1024x576"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        assert!(
            alive,
            "Wayland capture stopped on output resize (segments {before} -> {after})"
        );
        assert!(
            after >= before + 3,
            "Wayland capture stopped adding segments after resize ({before} -> {after})"
        );
        let saved = saved.expect("resized clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args([
                "-vf",
                "fps=4,scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-",
            ])
            .output()
            .await
            .expect("decode resized Wayland clip");
        assert!(
            decoded.status.success(),
            "resized clip could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frame_len = 160 * 90;
        let frames: Vec<&[u8]> = decoded.stdout.chunks_exact(frame_len).collect();
        assert!(
            frames.len() >= 4,
            "too few decoded frames: {}",
            frames.len()
        );
        let mean = decoded.stdout.iter().map(|&b| b as u64).sum::<u64>() as f64
            / decoded.stdout.len() as f64;
        assert!(mean > 1.0, "resized Wayland clip is black (mean={mean:.2})");
        println!(
            "wayland_resize before_segments={before} after_segments={after} bytes={bytes} frames={} mean_luma={mean:.2} path={}",
            frames.len(),
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a 2-output sway/Wayland session where a view can move at runtime"]
    async fn real_wayland_output_move_keeps_recording() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let initial_output = std::env::var("CAPTURE_OUTPUT").expect("CAPTURE_OUTPUT");
        let next_output = std::env::var("CAPTURE_NEXT_OUTPUT").expect("CAPTURE_NEXT_OUTPUT");
        let initial_background = std::env::var("CAPTURE_BACKGROUND").expect("CAPTURE_BACKGROUND");
        let next_background =
            std::env::var("CAPTURE_NEXT_BACKGROUND").expect("CAPTURE_NEXT_BACKGROUND");
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("weston-simple-shm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("weston-simple-shm");
        tokio::time::sleep(Duration::from_millis(700)).await;
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let pid = client.id().unwrap_or(0);
        crate::wayland_capture::place_test_client_on_output(pid, &initial_output).await;

        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let before = GOP.lock().await.len();
        if before < 3 || capture.is_finished() {
            capture.abort();
            let _ = capture.await;
            let _ = client.kill().await;
            let _ = client.wait().await;
            panic!("Wayland capture did not start before output move (segments={before})");
        }
        crate::wayland_capture::move_test_client_to_output(pid, &next_output).await;
        let mut after = before;
        for _ in 0..80 {
            after = GOP.lock().await.len();
            if capture.is_finished() || after >= before + 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let alive = !capture.is_finished();
        let saved = if alive { save().await.unwrap() } else { None };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive,
            "Wayland capture stopped on output move (segments {before} -> {after})"
        );
        assert!(
            after >= before + 3,
            "Wayland capture did not add segments after output move ({before} -> {after})"
        );
        let saved = saved.expect("moved output clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let backgrounds = decoded_clip_backgrounds(&ffmpeg, &out).await;
        assert!(
            backgrounds.len() >= 4,
            "too few decoded Wayland output samples: {}",
            backgrounds.len()
        );
        let first = backgrounds[0];
        let last = *backgrounds.last().expect("last Wayland output sample");
        assert_clip_background(&initial_background, first.0, first.1, first.2);
        assert_clip_background(&next_background, last.0, last.1, last.2);
        println!(
            "wayland_move before_segments={before} after_segments={after} initial_output={initial_output} next_output={next_output} initial_rgb={},{},{} next_rgb={},{},{} bytes={bytes} samples={} path={}",
            first.0,
            first.1,
            first.2,
            last.0,
            last.1,
            last.2,
            backgrounds.len(),
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a sway headless output that can be disabled at runtime"]
    async fn real_wayland_output_disable_resume_keeps_recording() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let output = std::env::var("CAPTURE_OUTPUT").unwrap_or_else(|_| "HEADLESS-1".to_string());
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("weston-simple-shm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("weston-simple-shm");
        tokio::time::sleep(Duration::from_millis(700)).await;
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let pid = client.id().unwrap_or(0);

        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let before = GOP.lock().await.len();
        if before < 3 || capture.is_finished() {
            capture.abort();
            let _ = capture.await;
            let _ = client.kill().await;
            let _ = client.wait().await;
            panic!("Wayland capture did not start before output disable (segments={before})");
        }
        let disabled = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "disable"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("swaymsg disable");
        let disabled_ok = disabled.success();
        tokio::time::sleep(Duration::from_millis(3500)).await;
        let alive_disabled = !capture.is_finished();
        let enabled = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "enable"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("swaymsg enable");
        let enabled_ok = enabled.success();
        let mut after = before;
        for _ in 0..80 {
            after = GOP.lock().await.len();
            if capture.is_finished() || after >= before + 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let alive_resumed = !capture.is_finished();
        let saved = if alive_resumed {
            save().await.unwrap()
        } else {
            None
        };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        let _ = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "mode", "--custom", "1024x576"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        assert!(disabled_ok, "swaymsg output disable failed");
        assert!(enabled_ok, "swaymsg output enable failed");
        assert!(
            alive_disabled,
            "Wayland capture stopped while output was disabled (segments {before} -> {after})"
        );
        assert!(
            alive_resumed,
            "Wayland capture stopped after output was re-enabled (segments {before} -> {after})"
        );
        assert!(
            after >= before + 3,
            "Wayland capture did not add segments after output re-enable ({before} -> {after})"
        );
        let saved = saved.expect("resumed clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args([
                "-vf",
                "fps=4,scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-",
            ])
            .output()
            .await
            .expect("decode resumed Wayland clip");
        assert!(
            decoded.status.success(),
            "resumed clip could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frame_len = 160 * 90;
        let frames: Vec<&[u8]> = decoded.stdout.chunks_exact(frame_len).collect();
        assert!(
            frames.len() >= 4,
            "too few decoded frames: {}",
            frames.len()
        );
        let mean = decoded.stdout.iter().map(|&b| b as u64).sum::<u64>() as f64
            / decoded.stdout.len() as f64;
        assert!(mean > 1.0, "resumed Wayland clip is black (mean={mean:.2})");
        println!(
            "wayland_disable before_segments={before} after_segments={after} alive_disabled={alive_disabled} alive_resumed={alive_resumed} bytes={bytes} frames={} mean_luma={mean:.2} path={}",
            frames.len(),
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an XWayland session whose X11 window can be resized at runtime"]
    async fn real_x11_window_resize_keeps_recording() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("xmessage")
            .args([
                "-name",
                "fullmoon-resize",
                "-title",
                "PUBG Resize",
                "-geometry",
                "400x200+40+40",
                "hello",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("xmessage");
        let pid = client.id().unwrap_or(0);
        tokio::time::sleep(Duration::from_millis(700)).await;
        let mut found = None;
        for _ in 0..30 {
            found = tokio::task::spawn_blocking(|| window_by_match("PUBG Resize", None, None))
                .await
                .unwrap();
            if found.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let window = found.expect("X11 resize window");
        let before_size = tokio::task::spawn_blocking(move || window_size(window))
            .await
            .unwrap()
            .expect("window size");
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let before = GOP.lock().await.len();
        if before < 3 || capture.is_finished() {
            capture.abort();
            let _ = capture.await;
            let _ = client.kill().await;
            let _ = client.wait().await;
            panic!("X11 capture did not start before resize (segments={before})");
        }
        let status = tokio::process::Command::new("swaymsg")
            .arg(format!("[pid={pid}] resize set 600 300"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("swaymsg resize");
        assert!(status.success(), "swaymsg window resize failed");
        let mut after_size = before_size;
        for _ in 0..40 {
            if let Some(size) = tokio::task::spawn_blocking(move || window_size(window))
                .await
                .unwrap()
            {
                if size != before_size {
                    after_size = size;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_ne!(after_size, before_size, "X11 window did not resize");
        let mut after = before;
        for _ in 0..80 {
            after = GOP.lock().await.len();
            if capture.is_finished() || after >= before + 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let alive = !capture.is_finished();
        let saved = if alive { save().await.unwrap() } else { None };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive,
            "X11 capture stopped on window resize (segments {before} -> {after})"
        );
        assert!(
            after >= before + 3,
            "X11 capture stopped adding segments after resize ({before} -> {after})"
        );
        let saved = saved.expect("resized clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let probe = tokio::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "frame=width,height",
                "-of",
                "csv=p=0",
            ])
            .arg(&out)
            .output()
            .await
            .expect("ffprobe resized clip");
        assert!(
            probe.status.success(),
            "ffprobe failed: {}",
            String::from_utf8_lossy(&probe.stderr)
        );
        let mut sizes: std::collections::BTreeMap<String, usize> =
            std::collections::BTreeMap::new();
        for line in String::from_utf8_lossy(&probe.stdout).lines() {
            let line = line.trim().trim_end_matches(',').to_string();
            if !line.is_empty() {
                *sizes.entry(line).or_default() += 1;
            }
        }
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args([
                "-vf",
                "fps=4,scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-",
            ])
            .output()
            .await
            .expect("decode resized X11 clip");
        assert!(
            decoded.status.success(),
            "resized X11 clip could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frame_len = 160 * 90;
        let frames: Vec<&[u8]> = decoded.stdout.chunks_exact(frame_len).collect();
        assert!(
            frames.len() >= 4,
            "too few decoded frames: {}",
            frames.len()
        );
        let mean = decoded.stdout.iter().map(|&b| b as u64).sum::<u64>() as f64
            / decoded.stdout.len() as f64;
        assert!(mean > 1.0, "resized X11 clip is black (mean={mean:.2})");
        assert!(
            sizes.len() >= 2,
            "clip kept a single geometry after window resize: {sizes:?}"
        );
        println!(
            "x11_resize size_before={before_size:?} size_after={after_size:?} before_segments={before} after_segments={after} bytes={bytes} frame_sizes={sizes:?} frames={} mean_luma={mean:.2} path={}",
            frames.len(),
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an XWayland session whose X11 window can be unmapped at runtime"]
    async fn real_x11_window_unmap_resume_keeps_recording() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("xmessage")
            .args([
                "-name",
                "fullmoon-unmap",
                "-title",
                "PUBG Unmap",
                "-geometry",
                "400x200+40+40",
                "hello",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("xmessage");
        let pid = client.id().unwrap_or(0);
        tokio::time::sleep(Duration::from_millis(700)).await;
        let mut found = None;
        for _ in 0..30 {
            found = tokio::task::spawn_blocking(|| window_by_match("PUBG Unmap", None, None))
                .await
                .unwrap();
            if found.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let window = found.expect("X11 unmap window");
        let initial = tokio::task::spawn_blocking(move || window_state(window))
            .await
            .unwrap()
            .expect("window state");
        assert!(initial.viewable, "X11 window was not viewable before unmap");
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let before = GOP.lock().await.len();
        if before < 3 || capture.is_finished() {
            capture.abort();
            let _ = capture.await;
            let _ = client.kill().await;
            let _ = client.wait().await;
            panic!("X11 capture did not start before unmap (segments={before})");
        }
        let window_arg = format!("{window:#x}");
        let unmap = tokio::process::Command::new("xdotool")
            .args(["windowunmap", &window_arg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("xdotool windowunmap");
        assert!(unmap.success(), "xdotool windowunmap failed");
        let mut unmapped = false;
        for _ in 0..40 {
            if tokio::task::spawn_blocking(move || window_state(window))
                .await
                .unwrap()
                .is_some_and(|state| !state.viewable)
            {
                unmapped = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(unmapped, "X11 window did not become unviewable");
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let alive_unmapped = !capture.is_finished();
        let map = tokio::process::Command::new("xdotool")
            .args(["windowmap", &window_arg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("xdotool windowmap");
        assert!(map.success(), "xdotool windowmap failed");
        let mut remapped = false;
        for _ in 0..40 {
            if tokio::task::spawn_blocking(move || window_state(window))
                .await
                .unwrap()
                .is_some_and(|state| state.viewable)
            {
                remapped = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(remapped, "X11 window did not become viewable again");
        let mut after = before;
        for _ in 0..80 {
            after = GOP.lock().await.len();
            if capture.is_finished() || after >= before + 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let alive_remapped = !capture.is_finished();
        let saved = if alive_remapped {
            save().await.unwrap()
        } else {
            None
        };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive_unmapped,
            "X11 capture stopped while window was unmapped (segments={before})"
        );
        assert!(
            alive_remapped,
            "X11 capture did not resume after remap (segments {before} -> {after})"
        );
        assert!(
            after >= before + 3,
            "X11 capture stopped adding segments after remap ({before} -> {after})"
        );
        let saved = saved.expect("resumed clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let probe = tokio::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height,nb_frames",
                "-of",
                "json",
            ])
            .arg(&out)
            .output()
            .await
            .expect("ffprobe resumed clip");
        assert!(
            probe.status.success(),
            "ffprobe failed: {}",
            String::from_utf8_lossy(&probe.stderr)
        );
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args([
                "-vf",
                "fps=4,scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-",
            ])
            .output()
            .await
            .expect("decode resumed X11 clip");
        assert!(
            decoded.status.success(),
            "resumed X11 clip could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frame_len = 160 * 90;
        let frames: Vec<&[u8]> = decoded.stdout.chunks_exact(frame_len).collect();
        assert!(
            frames.len() >= 4,
            "too few decoded frames: {}",
            frames.len()
        );
        let mean = decoded.stdout.iter().map(|&b| b as u64).sum::<u64>() as f64
            / decoded.stdout.len() as f64;
        assert!(mean > 1.0, "resumed X11 clip is black (mean={mean:.2})");
        println!(
            "x11_unmap before_segments={before} after_segments={after} bytes={bytes} alive_unmapped={alive_unmapped} alive_remapped={alive_remapped} viewable_before={} viewable_unmapped={unmapped} viewable_remapped={remapped} frames={} mean_luma={mean:.2} path={}",
            initial.viewable,
            frames.len(),
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an XWayland session whose X11 window can be recreated at runtime"]
    async fn real_x11_window_recreate_resume_keeps_recording() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let helper = std::env::var("CAPTURE_X11_RECREATE_BIN").expect("CAPTURE_X11_RECREATE_BIN");
        let id_file =
            PathBuf::from(std::env::var("CAPTURE_WINDOW_ID_FILE").expect("CAPTURE_WINDOW_ID_FILE"));
        let _ = tokio::fs::remove_file(&id_file).await;
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new(&helper)
            .arg(&id_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("X11 window recreate helper");
        let pid = client.id().unwrap_or(0);
        let mut initial_window = None;
        for _ in 0..60 {
            if let Ok(text) = tokio::fs::read_to_string(&id_file).await {
                if let Ok(id) = text.trim().parse::<u32>() {
                    initial_window = Some(id);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let window = initial_window.expect("initial X11 window id");
        let mut viewable = false;
        for _ in 0..50 {
            if tokio::task::spawn_blocking(move || window_state(window))
                .await
                .unwrap()
                .is_some_and(|state| state.viewable)
            {
                viewable = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(viewable, "initial recreate-test window was not viewable");
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let before = GOP.lock().await.len();
        if before < 3 || capture.is_finished() {
            capture.abort();
            let _ = capture.await;
            let _ = client.kill().await;
            let _ = client.wait().await;
            panic!("X11 capture did not start before recreate (segments={before})");
        }
        let status = tokio::process::Command::new("/usr/bin/kill")
            .args(["-USR1", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("kill -USR1");
        assert!(status.success(), "kill -USR1 failed");
        let mut replacement = window;
        for _ in 0..60 {
            if let Ok(text) = tokio::fs::read_to_string(&id_file).await {
                if let Ok(id) = text.trim().parse::<u32>() {
                    if id != window {
                        replacement = id;
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_ne!(
            replacement, window,
            "X11 helper did not recreate its window"
        );
        let mut replacement_viewable = false;
        for _ in 0..50 {
            if tokio::task::spawn_blocking(move || window_state(replacement))
                .await
                .unwrap()
                .is_some_and(|state| state.viewable)
            {
                replacement_viewable = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            replacement_viewable,
            "recreated X11 window was not viewable"
        );
        let base_after_recreate = GOP.lock().await.len();
        let mut after = base_after_recreate;
        for _ in 0..80 {
            after = GOP.lock().await.len();
            if capture.is_finished() || after >= base_after_recreate + 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let alive_recreated = !capture.is_finished();
        let saved = if alive_recreated {
            save().await.unwrap()
        } else {
            None
        };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive_recreated,
            "X11 capture stopped on window recreate (segments {base_after_recreate} -> {after})"
        );
        assert!(
            after >= base_after_recreate + 3,
            "X11 capture did not add segments after window recreate ({base_after_recreate} -> {after})"
        );
        let saved = saved.expect("recreated clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let probe = tokio::process::Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height,nb_frames",
                "-of",
                "json",
            ])
            .arg(&out)
            .output()
            .await
            .expect("ffprobe recreated clip");
        assert!(
            probe.status.success(),
            "ffprobe failed: {}",
            String::from_utf8_lossy(&probe.stderr)
        );
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-i"])
            .arg(&out)
            .args([
                "-vf",
                "fps=4,scale=160:90",
                "-f",
                "rawvideo",
                "-pix_fmt",
                "gray",
                "-",
            ])
            .output()
            .await
            .expect("decode recreated X11 clip");
        assert!(
            decoded.status.success(),
            "recreated X11 clip could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frame_len = 160 * 90;
        let frames: Vec<&[u8]> = decoded.stdout.chunks_exact(frame_len).collect();
        assert!(
            frames.len() >= 4,
            "too few decoded frames: {}",
            frames.len()
        );
        let mean = decoded.stdout.iter().map(|&b| b as u64).sum::<u64>() as f64
            / decoded.stdout.len() as f64;
        assert!(mean > 1.0, "recreated X11 clip is black (mean={mean:.2})");
        println!(
            "x11_recreate before_segments={before} after_segments={after} window_before={window:#x} window_after={replacement:#x} bytes={bytes} frames={} mean_luma={mean:.2} path={}",
            frames.len(),
            out.display()
        );
    }

    /// The recorder's x11grab + segment ffmpeg among this process's children
    /// (not the PUBG event detector's rawvideo reader or codec probes).
    #[cfg(target_os = "linux")]
    fn recorder_ffmpeg_pid() -> Option<u32> {
        let me = std::process::id();
        for entry in std::fs::read_dir("/proc").ok()?.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            let Ok(status) = std::fs::read_to_string(entry.path().join("status")) else {
                continue;
            };
            let parent = status
                .lines()
                .find_map(|line| line.strip_prefix("PPid:"))
                .and_then(|value| value.trim().parse::<u32>().ok());
            if parent != Some(me) {
                continue;
            }
            let Ok(raw) = std::fs::read(entry.path().join("cmdline")) else {
                continue;
            };
            let cmd = String::from_utf8_lossy(&raw).replace('\0', " ");
            if cmd.contains("x11grab") && cmd.contains("segment_list") {
                return Some(pid);
            }
        }
        None
    }

    #[cfg(target_os = "linux")]
    async fn wait_for_recorder_ffmpeg(limit: Duration) -> Option<u32> {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if let Some(pid) = tokio::task::spawn_blocking(recorder_ffmpeg_pid)
                .await
                .unwrap_or(None)
            {
                return Some(pid);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        None
    }

    #[cfg(target_os = "linux")]
    async fn xdotool(args: &[String]) -> bool {
        tokio::process::Command::new("xdotool")
            .args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .is_ok_and(|status| status.success())
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs Xvfb + a window manager and x11grab for a transient reader interruption"]
    async fn real_x11_brief_unmap_keeps_replay_buffer() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        let clock = ClockWindow::spawn();
        let pid = std::process::id();
        let mut found = None;
        for _ in 0..60 {
            found = tokio::task::spawn_blocking(move || window_for(pid, GameKind::Pubg))
                .await
                .unwrap();
            if found.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let window = found.expect("test clock window");
        let win = format!("{window}");
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();

        crate::recorder::started_game(pid, GameKind::Pubg);
        let mut ready = false;
        for _ in 0..250 {
            if crate::recorder::state() == 2 && GOP.lock().await.len() >= 3 {
                ready = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        if !ready {
            crate::recorder::finished().await;
            clock.shutdown();
            panic!("PUBG replay buffer did not start (window={window:#x})");
        }
        let before = GOP.lock().await.len();
        let first_ffmpeg = wait_for_recorder_ffmpeg(Duration::from_secs(3)).await;
        let original = tokio::task::spawn_blocking(move || window_state(window))
            .await
            .unwrap()
            .expect("initial X11 window state");
        assert!(original.viewable, "test window must start viewable");

        // Real trigger: rapid minimize/restore (unmap/remap) blips shorter
        // than the 250 ms window watcher poll. ffmpeg x11grab can observe the
        // unmapped state and exit after the window is already mapped again in
        // its original viewable geometry.
        let mut blip: Vec<String> =
            vec!["windowunmap".into(), win.clone(), "sleep".into(), "0.008".into()];
        blip.extend(["windowmap".into(), win.clone(), "sleep".into(), "0.012".into()]);
        blip.extend(["windowunmap".into(), win.clone(), "sleep".into(), "0.008".into()]);
        blip.extend(["windowmap".into(), win.clone(), "sleep".into(), "0.012".into()]);
        blip.extend(["windowunmap".into(), win.clone(), "sleep".into(), "0.008".into()]);
        blip.extend(["windowmap".into(), win.clone()]);
        let mut script: Vec<String> = Vec::new();
        for _ in 0..25 {
            script.extend(blip.iter().cloned());
        }
        let blip_ok = xdotool(&script).await;
        assert!(blip_ok, "xdotool unmap/remap blips failed");
        tokio::time::sleep(Duration::from_millis(1500)).await;

        // Aspect-ratio blip: 16:9 -> 4:3 -> 16:9. A reader that catches the
        // shrink must reopen at the restored geometry without dropping the
        // session or the replay buffer.
        let small = xdotool(&[
            "windowsize".into(),
            win.clone(),
            "480".into(),
            "360".into(),
        ])
        .await;
        tokio::time::sleep(Duration::from_millis(70)).await;
        let back = xdotool(&[
            "windowsize".into(),
            win.clone(),
            "640".into(),
            "360".into(),
        ])
        .await;
        assert!(small && back, "xdotool aspect resize failed");
        tokio::time::sleep(Duration::from_millis(1300)).await;

        let restored = tokio::task::spawn_blocking(move || window_state(window))
            .await
            .unwrap();
        let mid = GOP.lock().await.len();
        let state_mid = crate::recorder::state();
        assert_eq!(
            restored,
            Some(original),
            "window did not return to its original viewable geometry"
        );
        assert_eq!(
            state_mid, 2,
            "recorder session dropped after rapid unmap/aspect blips (segments {before}->{mid})"
        );

        // Blip timing is scheduler-dependent. Also force the same-state
        // reader-exit branch deterministically by terminating the recorder's
        // own x11grab ffmpeg (a child of this test, never the game) while the
        // window remains viewable in the original geometry.
        let ffmpeg = wait_for_recorder_ffmpeg(Duration::from_secs(3))
            .await
            .expect("recorder ffmpeg child");
        unsafe {
            libc::kill(ffmpeg as i32, libc::SIGKILL);
        }

        let mut after = mid;
        let mut interrupted_at = None;
        for _ in 0..120 {
            let state = crate::recorder::state();
            let len = GOP.lock().await.len();
            after = len;
            if state != 2 || len < mid {
                interrupted_at = Some((state, len));
                break;
            }
            if len >= mid + 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let saved = crate::recorder::save().await.ok().map(|(path, _)| path);
        crate::recorder::finished().await;
        let saved_bytes = match &saved {
            Some(path) => tokio::fs::metadata(path).await.map(|m| m.len()).unwrap_or(0),
            None => 0,
        };
        clock.shutdown();
        clear().await;

        assert!(
            interrupted_at.is_none(),
            "recorder session dropped or RAM replay buffer cleared after a transient reader exit: {interrupted_at:?} (segments {before}->{mid}->{after})"
        );
        assert!(
            after >= mid + 2,
            "replay buffer stopped growing after the transient reader exit ({mid}->{after})"
        );
        assert!(
            saved_bytes > 0,
            "could not save a clip from the preserved replay buffer"
        );
        println!(
            "x11_transient_reader window={window:#x} first_ffmpeg={first_ffmpeg:?} killed_ffmpeg={ffmpeg} before_segments={before} mid_segments={mid} after_segments={after} state_mid={state_mid} saved_bytes={saved_bytes}"
        );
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
        assert!(ffmpeg_has_pulse(&ffmpeg).await, "ffmpeg pulse demuxer");
        let monitor = current_pulse_monitor().await.expect("PulseAudio monitor");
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

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an isolated data root, an X11 window and two PulseAudio sinks"]
    async fn real_linux_audio_capture_follows_default_sink_change() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("PULSE_SERVER").is_some());
        let pid: u32 = std::env::var("CAPTURE_PID")
            .expect("CAPTURE_PID")
            .parse()
            .expect("numeric CAPTURE_PID");
        let audio = std::env::var("CAPTURE_AUDIO").expect("CAPTURE_AUDIO");
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let next_sink = std::env::var("CAPTURE_SINK_B").expect("CAPTURE_SINK_B");
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let initial = default_pulse_sink()
            .await
            .expect("initial PulseAudio default sink");
        assert_ne!(
            initial, next_sink,
            "second sink must differ from the initial one"
        );
        assert!(ffmpeg_has_pulse(&ffmpeg).await, "ffmpeg pulse demuxer");
        let monitor = current_pulse_monitor().await.expect("PulseAudio monitor");
        assert_eq!(monitor, format!("{initial}.monitor"));

        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 2 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let idle_segments = GOP.lock().await.len();
        assert!(
            idle_segments >= 2 && !capture.is_finished(),
            "capture stalled before the sink switch (segments={idle_segments})"
        );

        let status = tokio::process::Command::new("pactl")
            .args(["set-default-sink", next_sink.as_str()])
            .status()
            .await
            .expect("switch default sink");
        assert!(status.success(), "pactl set-default-sink failed: {status}");
        let switched = default_pulse_sink().await.expect("switched default sink");
        assert_eq!(switched, next_sink, "default sink did not change");
        // Give the recorder's 1 s monitor poll time to reopen its encoder.
        tokio::time::sleep(Duration::from_millis(2500)).await;
        // Measure only audio written after the switch.
        clear().await;

        let mut player = performance::background(&ffmpeg)
            .args([
                "-v",
                "error",
                "-re",
                "-i",
                &audio,
                "-vn",
                "-t",
                "6",
                "-f",
                "pulse",
                "-device",
                next_sink.as_str(),
                "-",
            ])
            .spawn()
            .expect("start audio playback on the new sink");
        let mut playback_ok = false;
        for _ in 0..80 {
            if !playback_ok {
                if let Some(status) = player.try_wait().unwrap() {
                    assert!(status.success(), "audio fixture playback failed: {status}");
                    playback_ok = true;
                }
            }
            if GOP.lock().await.len() >= 5 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        assert!(
            !capture.is_finished() && segments >= 5,
            "capture stopped after the sink switch (segments={segments})"
        );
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
        println!(
            "linux_audio_sink_switch initial_sink={initial} next_sink={next_sink} idle_segments={idle_segments} segments={segments} bytes={bytes} audio_rms={rms:.1} playback_finished={playback_ok} path={}",
            out.display()
        );
        assert!(
            rms > 100.0,
            "audio played to the new default sink was not captured (rms={rms:.1})"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an isolated data root, an X11 window and a recreatable PulseAudio sink"]
    async fn real_linux_audio_capture_resumes_after_default_sink_recreate() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("PULSE_SERVER").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        let pid: u32 = std::env::var("CAPTURE_PID")
            .expect("CAPTURE_PID")
            .parse()
            .expect("numeric CAPTURE_PID");
        let audio = std::env::var("CAPTURE_AUDIO").expect("CAPTURE_AUDIO");
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let module: u32 = std::env::var("CAPTURE_SINK_MODULE")
            .expect("CAPTURE_SINK_MODULE")
            .parse()
            .expect("numeric CAPTURE_SINK_MODULE");
        let id_file =
            PathBuf::from(std::env::var("CAPTURE_WINDOW_ID_FILE").expect("CAPTURE_WINDOW_ID_FILE"));
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let initial = default_pulse_sink()
            .await
            .expect("initial PulseAudio default sink");
        assert_eq!(initial, "fma");
        assert!(ffmpeg_has_pulse(&ffmpeg).await, "ffmpeg pulse demuxer");

        let mut initial_window = None;
        for _ in 0..60 {
            if let Ok(text) = tokio::fs::read_to_string(&id_file).await {
                if let Ok(id) = text.trim().parse::<u32>() {
                    initial_window = Some(id);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let window = initial_window.expect("initial X11 window id");
        let mut viewable = false;
        for _ in 0..50 {
            if tokio::task::spawn_blocking(move || window_state(window))
                .await
                .unwrap()
                .is_some_and(|state| state.viewable)
            {
                viewable = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(viewable, "audio recreate-test window was not viewable");

        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 2 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let idle_segments = GOP.lock().await.len();
        assert!(
            idle_segments >= 2 && !capture.is_finished(),
            "capture stalled before the sink removal (segments={idle_segments})"
        );
        let initial_listing = pactl(&["list", "short", "sinks"]).await.unwrap_or_default();
        let initial_index = short_sink_index(&initial_listing, "fma");

        let status = tokio::process::Command::new("pactl")
            .args(["unload-module", &module.to_string()])
            .status()
            .await
            .expect("unload default sink");
        assert!(status.success(), "pactl unload-module failed: {status}");
        let mut removed = false;
        for _ in 0..20 {
            let listing = pactl(&["list", "short", "sinks"]).await.unwrap_or_default();
            if short_sink_index(&listing, "fma").is_none() {
                removed = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(
            removed,
            "sink {initial} stayed available after unloading module {module}"
        );

        let status = tokio::process::Command::new("pactl")
            .args([
                "load-module",
                "module-null-sink",
                "sink_name=fma",
                "sink_properties=device.description=FmA",
            ])
            .status()
            .await
            .expect("recreate default sink");
        assert!(status.success(), "pactl load-module failed: {status}");
        let status = tokio::process::Command::new("pactl")
            .args(["set-default-sink", "fma"])
            .status()
            .await
            .expect("restore default sink");
        assert!(status.success(), "pactl set-default-sink failed: {status}");
        let mut recreated = false;
        for _ in 0..40 {
            if default_pulse_sink().await.as_deref() == Some("fma") {
                recreated = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(recreated, "recreated default sink was not selected");
        let recreated_listing = pactl(&["list", "short", "sinks"]).await.unwrap_or_default();
        let recreated_index = short_sink_index(&recreated_listing, "fma");
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert!(
            !capture.is_finished(),
            "capture stopped before audio resumed after sink recreation"
        );
        clear().await;

        let mut player = performance::background(&ffmpeg)
            .args([
                "-v", "error", "-re", "-i", &audio, "-vn", "-t", "6", "-f", "pulse", "-device",
                "fma", "-",
            ])
            .spawn()
            .expect("start audio playback on recreated sink");
        let mut playback_ok = false;
        for _ in 0..80 {
            if !playback_ok {
                if let Some(status) = player.try_wait().unwrap() {
                    assert!(status.success(), "audio fixture playback failed: {status}");
                    playback_ok = true;
                }
            }
            if GOP.lock().await.len() >= 5 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        let alive_after = !capture.is_finished();
        let saved = if alive_after && segments > 0 {
            save().await.unwrap()
        } else {
            None
        };
        capture.abort();
        let _ = capture.await;
        let _ = player.kill().await;
        let _ = player.wait().await;
        assert!(
            alive_after && segments >= 5,
            "capture did not continue after sink recreation (segments={segments})"
        );
        let saved = saved.expect("resumed clip");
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
            .expect("decode recreated-sink audio");
        assert!(
            decoded.status.success(),
            "recreated-sink audio could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let samples: Vec<f64> = decoded
            .stdout
            .chunks_exact(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]) as f64)
            .collect();
        let rms = (samples.iter().map(|s| s * s).sum::<f64>() / samples.len().max(1) as f64).sqrt();
        println!(
            "linux_audio_sink_recreate sink={initial} initial_index={initial_index:?} recreated_index={recreated_index:?} idle_segments={idle_segments} segments={segments} bytes={bytes} audio_rms={rms:.1} alive_after={alive_after} playback_finished={playback_ok} path={}",
            out.display()
        );
        assert!(
            rms > 100.0,
            "audio played to the recreated same-name sink was not captured (rms={rms:.1})"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a sway/Wayland session and two PipeWire/PulseAudio sinks"]
    async fn real_wayland_audio_capture_follows_default_sink_change() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        assert!(std::env::var_os("PULSE_SERVER").is_some());
        let audio = std::env::var("CAPTURE_AUDIO").expect("CAPTURE_AUDIO");
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let next_sink = std::env::var("CAPTURE_SINK_B").expect("CAPTURE_SINK_B");
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let initial = default_pulse_sink()
            .await
            .expect("initial PulseAudio default sink");
        assert_ne!(
            initial, next_sink,
            "second sink must differ from the initial one"
        );
        assert!(ffmpeg_has_pulse(&ffmpeg).await, "ffmpeg pulse demuxer");
        let monitor = current_pulse_monitor().await.expect("PulseAudio monitor");
        assert_eq!(monitor, format!("{initial}.monitor"));

        let mut client = tokio::process::Command::new("weston-simple-shm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("weston-simple-shm");
        tokio::time::sleep(Duration::from_millis(700)).await;
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let pid = client.id().unwrap_or(0);
        WAYLAND_CAPTURE_CONNECTS.store(0, Ordering::Relaxed);
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 2 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let idle_segments = GOP.lock().await.len();
        if idle_segments < 2 || capture.is_finished() {
            capture.abort();
            let _ = capture.await;
            let _ = client.kill().await;
            let _ = client.wait().await;
            panic!("Wayland audio capture stalled before sink switch (segments={idle_segments})");
        }

        let status = tokio::process::Command::new("pactl")
            .args(["set-default-sink", next_sink.as_str()])
            .status()
            .await
            .expect("switch default sink");
        assert!(status.success(), "pactl set-default-sink failed: {status}");
        let switched = default_pulse_sink().await.expect("switched default sink");
        assert_eq!(switched, next_sink, "default sink did not change");
        tokio::time::sleep(Duration::from_millis(2500)).await;
        clear().await;

        let mut player = performance::background(&ffmpeg)
            .args([
                "-v",
                "error",
                "-re",
                "-i",
                &audio,
                "-vn",
                "-t",
                "6",
                "-f",
                "pulse",
                "-device",
                next_sink.as_str(),
                "-",
            ])
            .spawn()
            .expect("start audio playback on the new sink");
        let mut playback_ok = false;
        for _ in 0..80 {
            if !playback_ok {
                if let Some(status) = player.try_wait().unwrap() {
                    assert!(status.success(), "audio fixture playback failed: {status}");
                    playback_ok = true;
                }
            }
            if GOP.lock().await.len() >= 5 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        let connections = WAYLAND_CAPTURE_CONNECTS.load(Ordering::Relaxed);
        let alive = !capture.is_finished();
        let saved = if alive { save().await.unwrap() } else { None };
        capture.abort();
        let _ = capture.await;
        let _ = player.kill().await;
        let _ = player.wait().await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive && segments >= 5,
            "Wayland capture stopped after sink switch (segments={segments})"
        );
        let saved = saved.expect("Wayland sink switch clip");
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
        println!(
            "wayland_audio_sink_switch initial_sink={initial} next_sink={next_sink} idle_segments={idle_segments} segments={segments} connections={connections} bytes={bytes} audio_rms={rms:.1} playback_finished={playback_ok} path={}",
            out.display()
        );
        assert_eq!(
            connections, 1,
            "audio sink change reopened the Wayland capture connection"
        );
        assert!(
            rms > 100.0,
            "audio played to the new default sink was not captured over Wayland (rms={rms:.1})"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs two PipeWire/PulseAudio sinks"]
    async fn real_linux_audio_monitor_reacts_to_default_sink_change() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("PULSE_SERVER").is_some());
        let next_sink = std::env::var("CAPTURE_SINK_B").expect("CAPTURE_SINK_B");
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let initial = default_pulse_sink()
            .await
            .expect("initial PulseAudio default sink");
        assert_ne!(
            initial, next_sink,
            "second sink must differ from the initial one"
        );
        let initial_monitor = format!("{initial}.monitor");
        let next_monitor = format!("{next_sink}.monitor");
        assert_eq!(
            current_pulse_monitor().await.as_deref(),
            Some(initial_monitor.as_str())
        );
        let mut monitor = AudioMonitor::discover(&ffmpeg).await;
        assert!(monitor.pulse, "ffmpeg pulse demuxer");
        assert_eq!(monitor.device(), Some(initial_monitor.as_str()));

        let waiter = tokio::spawn(async move {
            let started = Instant::now();
            monitor.wait_for_change().await;
            (started.elapsed(), monitor.device().map(str::to_owned))
        });
        tokio::time::sleep(Duration::from_millis(250)).await;
        let switch_started = Instant::now();
        let status = tokio::process::Command::new("pactl")
            .args(["set-default-sink", next_sink.as_str()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("switch default sink");
        assert!(status.success(), "pactl set-default-sink failed: {status}");
        let (waited, device) = waiter.await.expect("audio monitor wait task");
        let switch_to_wake = switch_started.elapsed();
        assert_eq!(device.as_deref(), Some(next_monitor.as_str()));
        println!(
            "linux_audio_monitor_change initial_sink={initial} next_sink={next_sink} switch_to_wake_ms={} wait_total_ms={} device={}",
            switch_to_wake.as_millis(),
            waited.as_millis(),
            device.as_deref().unwrap_or("none")
        );
        assert!(
            switch_to_wake < Duration::from_millis(500),
            "audio monitor took {}ms to follow the default sink",
            switch_to_wake.as_millis()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an isolated restartable PulseAudio server and two null sinks"]
    async fn real_linux_audio_monitor_recovers_after_pulse_server_restart() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("PULSE_SERVER").is_some());
        let server_pid: u32 = std::env::var("CAPTURE_PULSE_SERVER_PID")
            .expect("CAPTURE_PULSE_SERVER_PID")
            .parse()
            .expect("numeric CAPTURE_PULSE_SERVER_PID");
        let restart =
            std::env::var("CAPTURE_PULSE_SERVER_RESTART").expect("CAPTURE_PULSE_SERVER_RESTART");
        let next_sink = std::env::var("CAPTURE_SINK_B").expect("CAPTURE_SINK_B");
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let initial = default_pulse_sink()
            .await
            .expect("initial PulseAudio default sink");
        assert_ne!(
            initial, next_sink,
            "second sink must differ from the initial one"
        );
        let initial_monitor = format!("{initial}.monitor");
        let next_monitor = format!("{next_sink}.monitor");
        let mut monitor = AudioMonitor::discover(&ffmpeg).await;
        assert!(monitor.pulse, "ffmpeg pulse demuxer");
        assert_eq!(monitor.device(), Some(initial_monitor.as_str()));
        assert!(
            monitor.pulse_event_subscription_alive(),
            "pactl subscribe did not start before the server restart"
        );

        let waiter = tokio::spawn(async move {
            let started = Instant::now();
            monitor.wait_for_change().await;
            (started.elapsed(), monitor)
        });
        tokio::time::sleep(Duration::from_millis(250)).await;
        let kill_started = Instant::now();
        let status = tokio::process::Command::new("kill")
            .args(["-9", &server_pid.to_string()])
            .status()
            .await
            .expect("kill isolated PulseAudio server");
        assert!(status.success(), "kill failed: {status}");
        let mut down = false;
        for _ in 0..60 {
            if pactl(&["info"]).await.is_none() {
                down = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(down, "isolated PulseAudio server did not stop");
        let (fallback_waited, mut monitor) = waiter.await.expect("audio monitor wait task");
        let fallback_ms = kill_started.elapsed().as_millis();
        assert_eq!(
            monitor.device(),
            None,
            "monitor kept a dead sink after server shutdown"
        );
        println!(
            "linux_audio_server_restart phase=down fallback_ms={} fallback_wait_total_ms={}",
            fallback_ms,
            fallback_waited.as_millis()
        );

        let restart_status = tokio::process::Command::new("bash")
            .arg(&restart)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("restart PulseAudio server");
        assert!(
            restart_status.success(),
            "restart script failed: {restart_status}"
        );
        let mut up = false;
        for _ in 0..100 {
            if pactl(&["info"]).await.is_some() {
                up = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(up, "restarted PulseAudio server did not accept commands");
        for sink in [&initial, &next_sink] {
            let status = tokio::process::Command::new("pactl")
                .args(["load-module", "module-null-sink"])
                .arg(format!("sink_name={sink}"))
                .arg(format!("sink_properties=device.description={sink}"))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await
                .expect("recreate null sink");
            assert!(status.success(), "pactl load-module failed: {status}");
        }
        let status = tokio::process::Command::new("pactl")
            .args(["set-default-sink", initial.as_str()])
            .status()
            .await
            .expect("restore default sink");
        assert!(status.success(), "pactl set-default-sink failed: {status}");
        let mut resynced_sink = false;
        for _ in 0..40 {
            if default_pulse_sink().await.as_deref() == Some(initial.as_str()) {
                resynced_sink = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(resynced_sink, "restarted default sink was not selected");

        let waiter = tokio::spawn(async move {
            let started = Instant::now();
            monitor.wait_for_change().await;
            (started.elapsed(), monitor)
        });
        let (resync_waited, mut monitor) = waiter.await.expect("audio monitor resync task");
        assert_eq!(
            monitor.device(),
            Some(initial_monitor.as_str()),
            "monitor did not rebind to the restarted server"
        );
        let subscription_alive = monitor.pulse_event_subscription_alive();
        assert!(
            subscription_alive,
            "pactl subscribe was not re-established after the PulseAudio restart"
        );
        println!(
            "linux_audio_server_restart phase=up resync_wait_total_ms={} subscription_alive={}",
            resync_waited.as_millis(),
            subscription_alive
        );

        let waiter = tokio::spawn(async move {
            let started = Instant::now();
            monitor.wait_for_change().await;
            (started.elapsed(), monitor.device().map(str::to_owned))
        });
        tokio::time::sleep(Duration::from_millis(250)).await;
        let switch_started = Instant::now();
        let status = tokio::process::Command::new("pactl")
            .args(["set-default-sink", next_sink.as_str()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("switch default sink after restart");
        assert!(status.success(), "pactl set-default-sink failed: {status}");
        let (waited, device) = waiter.await.expect("audio monitor wait task");
        let switch_to_wake = switch_started.elapsed();
        assert_eq!(device.as_deref(), Some(next_monitor.as_str()));
        println!(
            "linux_audio_server_restart phase=switch initial_sink={initial} next_sink={next_sink} switch_to_wake_ms={} wait_total_ms={} device={}",
            switch_to_wake.as_millis(),
            waited.as_millis(),
            device.as_deref().unwrap_or("none")
        );
        assert!(
            switch_to_wake < Duration::from_millis(500),
            "audio monitor took {}ms to follow the default sink after a server restart",
            switch_to_wake.as_millis()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs XWayland and a helper with two same-PID PUBG windows"]
    async fn real_x11_multi_window_records_main() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let helper = std::env::var("CAPTURE_MULTI_BIN").expect("CAPTURE_MULTI_BIN");
        let id_file =
            PathBuf::from(std::env::var("CAPTURE_MULTI_ID_FILE").expect("CAPTURE_MULTI_ID_FILE"));
        let _ = tokio::fs::remove_file(&id_file).await;
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new(&helper)
            .arg(&id_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("X11 multi-window helper");
        let pid = client.id().unwrap_or(0);
        let mut ids = None;
        for _ in 0..80 {
            if let Ok(text) = tokio::fs::read_to_string(&id_file).await {
                let values: Vec<u32> = text
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                if values.len() == 2 {
                    ids = Some((values[0], values[1]));
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (overlay, main_window) = ids.expect("two X11 window ids");
        let mut both_registered = false;
        for _ in 0..80 {
            let ready = tokio::task::spawn_blocking(move || {
                let overlay_state = window_state(overlay)?;
                let main_state = window_state(main_window)?;
                let ids = x11_client_list_ids()?;
                Some(
                    overlay_state.viewable
                        && main_state.viewable
                        && ids.contains(&overlay)
                        && ids.contains(&main_window),
                )
            })
            .await
            .ok()
            .flatten()
            .unwrap_or(false);
            if ready {
                both_registered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            both_registered,
            "both same-PID X11 windows were not registered as viewable"
        );
        let (overlay_state, main_state) =
            tokio::task::spawn_blocking(move || (window_state(overlay), window_state(main_window)))
                .await
                .unwrap();
        let overlay_state = overlay_state.expect("overlay window state");
        let main_state = main_state.expect("main window state");
        assert!(
            main_state.size.0 > overlay_state.size.0 && main_state.size.1 > overlay_state.size.1,
            "main window is not larger than overlay"
        );
        let selected = tokio::task::spawn_blocking(move || window_for(pid, GameKind::Pubg))
            .await
            .unwrap()
            .expect("selected PUBG window");
        println!(
            "x11_multi_window selected={selected:#x} overlay={overlay:#x}:{}x{} main={main_window:#x}:{}x{}",
            overlay_state.size.0,
            overlay_state.size.1,
            main_state.size.0,
            main_state.size.1
        );
        assert_eq!(
            selected, main_window,
            "selected the overlay instead of the largest game window"
        );
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let before = GOP.lock().await.len();
        let alive = !capture.is_finished();
        let saved = if alive { save().await.unwrap() } else { None };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive && before >= 3,
            "multi-window capture did not start (segments={before})"
        );
        let saved = saved.expect("multi-window clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let (r, g, b) = decoded_clip_background(&ffmpeg, &out).await;
        assert_clip_background("blue", r, g, b);
        println!(
            "x11_multi_window_record selected={selected:#x} segments={before} bytes={bytes} rgb={r},{g},{b} path={}",
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs X11 and a helper with identical-title PID-less windows"]
    async fn real_x11_pidless_minimized_duplicate_selects_viewable() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let helper = std::env::var("CAPTURE_MULTI_BIN").expect("CAPTURE_MULTI_BIN");
        let id_file =
            PathBuf::from(std::env::var("CAPTURE_MULTI_ID_FILE").expect("CAPTURE_MULTI_ID_FILE"));
        let _ = tokio::fs::remove_file(&id_file).await;
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new(&helper)
            .arg(&id_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("PID-less duplicate-window helper");
        let pid = client.id().unwrap_or(0);
        let mut ids = None;
        for _ in 0..80 {
            if let Ok(text) = tokio::fs::read_to_string(&id_file).await {
                let values: Vec<u32> = text
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                if values.len() == 2 {
                    ids = Some((values[0], values[1]));
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (big, main_window) = ids.expect("two X11 window ids");
        let mut registered = false;
        for _ in 0..80 {
            let ready = tokio::task::spawn_blocking(move || {
                let big_state = window_state(big)?;
                let main_state = window_state(main_window)?;
                let ids = x11_client_list_ids()?;
                Some(
                    big_state.viewable
                        && main_state.viewable
                        && ids.contains(&big)
                        && ids.contains(&main_window),
                )
            })
            .await
            .ok()
            .flatten()
            .unwrap_or(false);
            if ready {
                registered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            registered,
            "both PID-less duplicate X11 windows were not registered as viewable"
        );
        let pid_lookup = tokio::task::spawn_blocking(move || window_for(pid, GameKind::Pubg))
            .await
            .unwrap();
        assert!(
            pid_lookup.is_none(),
            "helper unexpectedly exposed _NET_WM_PID"
        );
        let (big_state, main_state) =
            tokio::task::spawn_blocking(move || (window_state(big), window_state(main_window)))
                .await
                .unwrap();
        let big_state = big_state.expect("larger window state");
        let main_state = main_state.expect("main window state");
        assert!(
            big_state.size.0 > main_state.size.0 && big_state.size.1 > main_state.size.1,
            "hidden duplicate is not larger than the main window"
        );

        let big_arg = big.to_string();
        let minimize = tokio::process::Command::new("xdotool")
            .args(["windowminimize", &big_arg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("xdotool windowminimize");
        assert!(minimize.success(), "xdotool windowminimize failed");
        let mut minimized = false;
        for _ in 0..60 {
            let state = tokio::task::spawn_blocking(move || {
                let big_state = window_state(big)?;
                let main_state = window_state(main_window)?;
                let ids = x11_client_list_ids()?;
                Some((
                    !big_state.viewable && main_state.viewable,
                    ids.contains(&big),
                ))
            })
            .await
            .ok()
            .flatten();
            if let Some((hidden, listed)) = state {
                if hidden && listed {
                    minimized = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            minimized,
            "larger duplicate did not stay listed in _NET_CLIENT_LIST while minimized"
        );

        let selected = tokio::task::spawn_blocking(|| {
            window_by_match(
                "PUBG Duplicate",
                Some("fullmoon-target"),
                Some("fullmoon-target"),
            )
        })
        .await
        .unwrap();
        println!(
            "x11_pidless_duplicate big={big:#x}:{}x{} main={main_window:#x}:{}x{} selected={selected:?}",
            big_state.size.0, big_state.size.1, main_state.size.0, main_state.size.1
        );
        let selected = selected.expect("PID-less viewable duplicate window");
        assert_eq!(
            selected, main_window,
            "selected the minimized duplicate instead of the viewable main window"
        );

        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let display = std::env::var("DISPLAY").expect("DISPLAY");
        let ffmpeg_for_capture = ffmpeg.clone();
        let capture = tokio::spawn(async move {
            let mut audio = AudioMonitor::discover(&ffmpeg_for_capture).await;
            record_x11(
                &ffmpeg_for_capture,
                &display,
                selected,
                pid,
                GameKind::Pubg,
                &mut audio,
            )
            .await
        });
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        let alive = !capture.is_finished();
        let saved = if alive { save().await.unwrap() } else { None };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive && segments >= 3,
            "PID-less duplicate capture did not start (segments={segments})"
        );
        let saved = saved.expect("PID-less duplicate clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let (r, g, b) = decoded_clip_background(&ffmpeg, &out).await;
        assert_clip_background("blue", r, g, b);
        println!(
            "x11_pidless_duplicate selected={selected:#x} segments={segments} bytes={bytes} rgb={r},{g},{b} path={}",
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs XWayland, one PID with two PID-less windows, and a cross-PID decoy"]
    async fn real_xwayland_multi_window_cross_pid_decoy_selects_own_main() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let helper = std::env::var("CAPTURE_HELPER_BIN").expect("CAPTURE_HELPER_BIN");
        let ids_dir = PathBuf::from(std::env::var("CAPTURE_IDS_DIR").expect("CAPTURE_IDS_DIR"));
        paths::ensure_dir(&ids_dir).await.unwrap();
        let decoy_file = ids_dir.join("decoy.id");
        let target_file = ids_dir.join("target.id");

        let mut decoy = tokio::process::Command::new(&helper)
            .args([
                decoy_file.to_str().expect("decoy id path"),
                "720",
                "405",
                "0",
                "0",
                "#c02020",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("cross-PID decoy helper");
        let mut target = tokio::process::Command::new(&helper)
            .args([
                target_file.to_str().expect("target id path"),
                "480",
                "270",
                "760",
                "0",
                "#2020c0",
                "240",
                "135",
                "0",
                "450",
                "#20c020",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("same-PID two-window helper");
        let decoy_pid = decoy.id().unwrap_or(0);
        let target_pid = target.id().unwrap_or(0);

        let mut ready = None;
        for _ in 0..80 {
            let decoy_file = decoy_file.clone();
            let target_file = target_file.clone();
            let ids = tokio::task::spawn_blocking(move || {
                let decoy_ids: Vec<u32> = std::fs::read_to_string(&decoy_file)
                    .ok()?
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                let target_ids: Vec<u32> = std::fs::read_to_string(&target_file)
                    .ok()?
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                if decoy_ids.len() != 1 || target_ids.len() != 2 {
                    return None;
                }
                let decoy_window = decoy_ids[0];
                let main_window = target_ids[0];
                let overlay_window = target_ids[1];
                let decoy_entries = sway_x11_entries_for_pid(decoy_pid)?;
                let target_entries = sway_x11_entries_for_pid(target_pid)?;
                if decoy_entries.len() != 1 || target_entries.len() != 2 {
                    return None;
                }
                if decoy_entries[0].0 != decoy_window
                    || !target_entries
                        .iter()
                        .any(|(window, _)| *window == main_window)
                    || !target_entries
                        .iter()
                        .any(|(window, _)| *window == overlay_window)
                {
                    return None;
                }
                let listed = x11_client_list_ids()?;
                for window in [decoy_window, main_window, overlay_window] {
                    let state = window_state(window)?;
                    if !state.viewable || !listed.contains(&window) || !no_net_wm_pid(window) {
                        return None;
                    }
                }
                let decoy_state = window_state(decoy_window)?;
                let main_state = window_state(main_window)?;
                let overlay_state = window_state(overlay_window)?;
                if decoy_state.size.0 <= main_state.size.0
                    || decoy_state.size.1 <= main_state.size.1
                    || main_state.size.0 <= overlay_state.size.0
                    || main_state.size.1 <= overlay_state.size.1
                {
                    return None;
                }
                let decoy_con = decoy_entries[0].1;
                let main_con = target_entries
                    .iter()
                    .find(|(window, _)| *window == main_window)?
                    .1;
                let overlay_con = target_entries
                    .iter()
                    .find(|(window, _)| *window == overlay_window)?
                    .1;
                if !move_sway_window(decoy_con, 0, 0)
                    || !move_sway_window(overlay_con, 0, 450)
                    || !move_sway_window(main_con, 760, 0)
                {
                    return None;
                }
                Some((
                    main_window,
                    overlay_window,
                    decoy_window,
                    main_state.size,
                    overlay_state.size,
                    decoy_state.size,
                ))
            })
            .await
            .ok()
            .flatten();
            if let Some(ids) = ids {
                ready = Some(ids);
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let Some((main_window, overlay_window, decoy_window, main_size, overlay_size, decoy_size)) =
            ready
        else {
            let _ = decoy.kill().await;
            let _ = target.kill().await;
            let _ = decoy.wait().await;
            let _ = target.wait().await;
            panic!("same-PID multi-window cross-PID decoy did not become ready");
        };
        tokio::time::sleep(Duration::from_millis(300)).await;

        let started = Instant::now();
        let selected = select_backend(target_pid, GameKind::Pubg).await;
        let ready_ms = started.elapsed().as_millis();
        let (selected_window, capture_display) = match &selected {
            Ok(RecordBackend::X11 { display, window }) => (Some(*window), Some(display.clone())),
            _ => (None, None),
        };

        let mut segments = 0usize;
        let mut alive = false;
        let mut bytes = 0u64;
        let mut rgb = (0u8, 0u8, 0u8);
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        if let (Some(window), Some(display)) = (selected_window, capture_display) {
            paths::ensure_dir(&paths::obs_dir().join("inbox"))
                .await
                .unwrap();
            clear().await;
            let ffmpeg_for_capture = ffmpeg.clone();
            let capture = tokio::spawn(async move {
                let mut audio = AudioMonitor::discover(&ffmpeg_for_capture).await;
                record_x11(
                    &ffmpeg_for_capture,
                    &display,
                    window,
                    target_pid,
                    GameKind::Pubg,
                    &mut audio,
                )
                .await
            });
            for _ in 0..80 {
                if GOP.lock().await.len() >= 3 || capture.is_finished() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            segments = GOP.lock().await.len();
            alive = !capture.is_finished();
            let saved = if alive { save().await.unwrap() } else { None };
            capture.abort();
            let _ = capture.await;
            if let Some(saved) = saved {
                if let Some(parent) = out.parent() {
                    paths::ensure_dir(parent).await.unwrap();
                }
                tokio::fs::copy(&saved, &out).await.unwrap();
                bytes = tokio::fs::metadata(&out).await.unwrap().len();
                rgb = decoded_clip_background(&ffmpeg, &out).await;
            }
        }
        let _ = decoy.kill().await;
        let _ = target.kill().await;
        let _ = decoy.wait().await;
        let _ = target.wait().await;

        println!(
            "xwayland_multi_window_cross_pid_decoy main={main_window:#x}:{}x{} overlay={overlay_window:#x}:{}x{} decoy={decoy_window:#x}:{}x{} selected={selected_window:?} ready_ms={ready_ms} segments={segments} alive={alive} bytes={bytes} rgb={},{},{}",
            main_size.0,
            main_size.1,
            overlay_size.0,
            overlay_size.1,
            decoy_size.0,
            decoy_size.1,
            rgb.0,
            rgb.1,
            rgb.2
        );
        assert!(
            matches!(selected, Ok(RecordBackend::X11 { .. })),
            "expected X11 capture backend"
        );
        assert_eq!(
            selected_window,
            Some(main_window),
            "selected the cross-PID decoy instead of the target PID's main window"
        );
        assert!(
            alive && segments >= 3,
            "selected window capture did not start (segments={segments})"
        );
        assert_clip_background("blue", rgb.0, rgb.1, rgb.2);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs XWayland and two PID-less clients with identical title/class"]
    async fn real_xwayland_cross_pid_duplicate_selects_sway_window() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let helper = std::env::var("CAPTURE_HELPER_BIN").expect("CAPTURE_HELPER_BIN");
        let ids_dir = PathBuf::from(std::env::var("CAPTURE_IDS_DIR").expect("CAPTURE_IDS_DIR"));
        paths::ensure_dir(&ids_dir).await.unwrap();
        let spawn = |id_file: &Path, w: &str, h: &str, x: &str, y: &str, bg: &str| {
            tokio::process::Command::new(&helper)
                .args([id_file.to_str().expect("id file path"), w, h, x, y, bg])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .expect("XWayland duplicate-window helper")
        };
        let decoy_id_file = ids_dir.join("decoy.id");
        let target_id_file = ids_dir.join("target.id");
        let mut decoy = spawn(&decoy_id_file, "720", "405", "0", "0", "#c02020");
        let mut target = spawn(&target_id_file, "480", "270", "780", "0", "#2020c0");
        let decoy_pid = decoy.id().unwrap_or(0);
        let target_pid = target.id().unwrap_or(0);

        let mut ready = None;
        for _ in 0..80 {
            let target_id_file = target_id_file.clone();
            let decoy_id_file = decoy_id_file.clone();
            let ids = tokio::task::spawn_blocking(move || {
                let target_window: u32 = std::fs::read_to_string(&target_id_file)
                    .ok()?
                    .trim()
                    .parse()
                    .ok()?;
                let decoy_window: u32 = std::fs::read_to_string(&decoy_id_file)
                    .ok()?
                    .trim()
                    .parse()
                    .ok()?;
                let target_sway = crate::wayland_capture::sway_x11_window_for_pid(target_pid)?;
                let decoy_sway = crate::wayland_capture::sway_x11_window_for_pid(decoy_pid)?;
                if target_sway != target_window || decoy_sway != decoy_window {
                    return None;
                }
                let target_state = window_state(target_window)?;
                let decoy_state = window_state(decoy_window)?;
                let listed = x11_client_list_ids()?;
                if !target_state.viewable
                    || !decoy_state.viewable
                    || !listed.contains(&target_window)
                    || !listed.contains(&decoy_window)
                {
                    return None;
                }
                if decoy_state.size.0 <= target_state.size.0
                    || decoy_state.size.1 <= target_state.size.1
                {
                    return None;
                }
                if !no_net_wm_pid(target_window) || !no_net_wm_pid(decoy_window) {
                    return None;
                }
                Some((
                    target_window,
                    decoy_window,
                    target_state.size,
                    decoy_state.size,
                ))
            })
            .await
            .ok()
            .flatten();
            if let Some(ids) = ids {
                ready = Some(ids);
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let Some((target_window, decoy_window, target_size, decoy_size)) = ready else {
            let _ = decoy.kill().await;
            let _ = target.kill().await;
            let _ = decoy.wait().await;
            let _ = target.wait().await;
            panic!("cross-PID PID-less duplicate XWayland windows did not become ready");
        };

        for command in [
            format!("[pid={decoy_pid}] floating enable"),
            format!("[pid={decoy_pid}] move position 0 0"),
            format!("[pid={target_pid}] floating enable"),
            format!("[pid={target_pid}] move position 780 0"),
        ] {
            let status = tokio::process::Command::new("swaymsg")
                .arg(&command)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await
                .expect("swaymsg");
            assert!(status.success(), "swaymsg failed: {command}");
        }
        tokio::time::sleep(Duration::from_millis(300)).await;

        let started = Instant::now();
        let selected = select_backend(target_pid, GameKind::Pubg).await;
        let ready_ms = started.elapsed().as_millis();
        let (selected_window, capture_display) = match &selected {
            Ok(RecordBackend::X11 { display, window }) => (Some(*window), Some(display.clone())),
            _ => (None, None),
        };

        let mut segments = 0usize;
        let mut alive = false;
        let mut bytes = 0u64;
        let mut rgb = (0u8, 0u8, 0u8);
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        if let (Some(window), Some(display)) = (selected_window, capture_display) {
            paths::ensure_dir(&paths::obs_dir().join("inbox"))
                .await
                .unwrap();
            clear().await;
            let ffmpeg_for_capture = ffmpeg.clone();
            let capture = tokio::spawn(async move {
                let mut audio = AudioMonitor::discover(&ffmpeg_for_capture).await;
                record_x11(
                    &ffmpeg_for_capture,
                    &display,
                    window,
                    target_pid,
                    GameKind::Pubg,
                    &mut audio,
                )
                .await
            });
            for _ in 0..80 {
                if GOP.lock().await.len() >= 3 || capture.is_finished() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
            segments = GOP.lock().await.len();
            alive = !capture.is_finished();
            let saved = if alive { save().await.unwrap() } else { None };
            capture.abort();
            let _ = capture.await;
            if let Some(saved) = saved {
                if let Some(parent) = out.parent() {
                    paths::ensure_dir(parent).await.unwrap();
                }
                tokio::fs::copy(&saved, &out).await.unwrap();
                bytes = tokio::fs::metadata(&out).await.unwrap().len();
                rgb = decoded_clip_background(&ffmpeg, &out).await;
            }
        }
        let _ = decoy.kill().await;
        let _ = target.kill().await;
        let _ = decoy.wait().await;
        let _ = target.wait().await;

        println!(
            "xwayland_cross_pid_duplicate target={target_window:#x}:{}x{} decoy={decoy_window:#x}:{}x{} selected={selected_window:?} ready_ms={ready_ms} segments={segments} alive={alive} bytes={bytes} rgb={},{},{}",
            target_size.0,
            target_size.1,
            decoy_size.0,
            decoy_size.1,
            rgb.0,
            rgb.1,
            rgb.2
        );
        assert!(
            matches!(selected, Ok(RecordBackend::X11 { .. })),
            "expected X11 capture backend"
        );
        assert_eq!(
            selected_window,
            Some(target_window),
            "selected the larger duplicate from another PID"
        );
        assert!(
            alive && segments >= 3,
            "selected window capture did not start (segments={segments})"
        );
        assert!(
            rgb.2 > rgb.0 + 40,
            "selected window clip is not blue: rgb={},{},{}",
            rgb.0,
            rgb.1,
            rgb.2
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs X11 and a helper with a minimized larger same-PID PUBG window"]
    async fn real_x11_minimized_larger_window_records_viewable_main() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let helper = std::env::var("CAPTURE_MULTI_BIN").expect("CAPTURE_MULTI_BIN");
        let id_file =
            PathBuf::from(std::env::var("CAPTURE_MULTI_ID_FILE").expect("CAPTURE_MULTI_ID_FILE"));
        let _ = tokio::fs::remove_file(&id_file).await;
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new(&helper)
            .arg(&id_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("X11 hidden multi-window helper");
        let pid = client.id().unwrap_or(0);
        let mut ids = None;
        for _ in 0..80 {
            if let Ok(text) = tokio::fs::read_to_string(&id_file).await {
                let values: Vec<u32> = text
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                if values.len() == 2 {
                    ids = Some((values[0], values[1]));
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (big, main_window) = ids.expect("two X11 window ids");
        let mut registered = false;
        for _ in 0..80 {
            let ready = tokio::task::spawn_blocking(move || {
                let big_state = window_state(big)?;
                let main_state = window_state(main_window)?;
                let ids = x11_client_list_ids()?;
                Some(
                    big_state.viewable
                        && main_state.viewable
                        && ids.contains(&big)
                        && ids.contains(&main_window),
                )
            })
            .await
            .ok()
            .flatten()
            .unwrap_or(false);
            if ready {
                registered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            registered,
            "both same-PID X11 windows were not registered as viewable"
        );
        let (big_state, main_state) =
            tokio::task::spawn_blocking(move || (window_state(big), window_state(main_window)))
                .await
                .unwrap();
        let big_state = big_state.expect("larger window state");
        let main_state = main_state.expect("main window state");
        assert!(
            big_state.size.0 > main_state.size.0 && big_state.size.1 > main_state.size.1,
            "hidden candidate is not larger than the main window"
        );
        let both_viewable = tokio::task::spawn_blocking(move || window_for(pid, GameKind::Pubg))
            .await
            .unwrap()
            .expect("viewable PUBG window");
        assert_eq!(
            both_viewable, big,
            "both viewable windows should still pick the larger one"
        );

        let big_arg = big.to_string();
        let minimize = tokio::process::Command::new("xdotool")
            .args(["windowminimize", &big_arg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("xdotool windowminimize");
        assert!(minimize.success(), "xdotool windowminimize failed");
        let mut minimized = false;
        for _ in 0..60 {
            let state = tokio::task::spawn_blocking(move || {
                let big_state = window_state(big)?;
                let main_state = window_state(main_window)?;
                let ids = x11_client_list_ids()?;
                Some((
                    !big_state.viewable && main_state.viewable,
                    ids.contains(&big),
                ))
            })
            .await
            .ok()
            .flatten();
            if let Some((hidden, listed)) = state {
                if hidden && listed {
                    minimized = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            minimized,
            "larger window did not stay listed in _NET_CLIENT_LIST while minimized"
        );

        let selected = tokio::task::spawn_blocking(move || window_for(pid, GameKind::Pubg))
            .await
            .unwrap()
            .expect("selected PUBG window");
        println!(
            "x11_hidden_multi_window big={big:#x}:{}x{} main={main_window:#x}:{}x{} selected={selected:#x}",
            big_state.size.0, big_state.size.1, main_state.size.0, main_state.size.1
        );
        assert_eq!(
            selected, main_window,
            "selected the minimized larger window instead of the viewable main window"
        );
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let segments = GOP.lock().await.len();
        let alive = !capture.is_finished();
        let saved = if alive { save().await.unwrap() } else { None };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive && segments >= 3,
            "hidden-window capture did not start (segments={segments})"
        );
        let saved = saved.expect("hidden-window clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let (r, g, b) = decoded_clip_background(&ffmpeg, &out).await;
        assert_clip_background("blue", r, g, b);
        println!(
            "x11_hidden_multi_window selected={selected:#x} segments={segments} bytes={bytes} rgb={r},{g},{b} path={}",
            out.display()
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a 2-output sway session and two native Wayland windows from one PID"]
    async fn real_wayland_multi_window_records_main() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let out = PathBuf::from(std::env::var("CAPTURE_OUT").expect("CAPTURE_OUT"));
        let helper = std::env::var("CAPTURE_MULTI_BIN").expect("CAPTURE_MULTI_BIN");
        let ready_file = PathBuf::from(
            std::env::var("CAPTURE_MULTI_READY_FILE").expect("CAPTURE_MULTI_READY_FILE"),
        );
        let _ = tokio::fs::remove_file(&ready_file).await;
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new(&helper)
            .arg(&ready_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("Wayland multi-window helper");
        let pid = client.id().unwrap_or(0);
        let mut ready = false;
        for _ in 0..80 {
            if let Ok(text) = tokio::fs::read_to_string(&ready_file).await {
                if text.trim().parse::<u32>().ok() == Some(pid) {
                    ready = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(ready, "Wayland multi-window helper did not become ready");
        let mut view_areas = Vec::new();
        for _ in 0..80 {
            view_areas = tokio::task::spawn_blocking(move || {
                crate::wayland_capture::sway_view_areas_for_pid(pid)
            })
            .await
            .unwrap_or_default();
            if view_areas.len() >= 2 && view_areas.iter().any(|(_, area)| *area > 0) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            view_areas.len() >= 2,
            "expected two native Wayland views, got {view_areas:?}"
        );
        let mut sorted = view_areas.clone();
        sorted.sort_by_key(|(_, area)| *area);
        let (overlay_output, overlay_area) = sorted[0].clone();
        let (main_output, main_area) = sorted[sorted.len() - 1].clone();
        assert_ne!(
            overlay_output, main_output,
            "multi-window views did not land on separate outputs: {view_areas:?}"
        );
        let selected_output = tokio::task::spawn_blocking(move || {
            crate::wayland_capture::WaylandCapture::connect_for_pid(pid)
                .ok()
                .and_then(|capture| capture.output_name().map(str::to_owned))
        })
        .await
        .unwrap()
        .expect("selected Wayland output");
        println!(
            "wayland_multi_window selected_output={selected_output} overlay_output={overlay_output}:area={overlay_area} main_output={main_output}:area={main_area}"
        );
        assert_eq!(
            selected_output, main_output,
            "selected the smaller overlay output instead of the largest window output"
        );
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        let capture = tokio::spawn(record(pid, GameKind::Pubg));
        for _ in 0..80 {
            if GOP.lock().await.len() >= 3 || capture.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let before = GOP.lock().await.len();
        let alive = !capture.is_finished();
        let saved = if alive { save().await.unwrap() } else { None };
        capture.abort();
        let _ = capture.await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive && before >= 3,
            "multi-window Wayland capture did not start (segments={before})"
        );
        let saved = saved.expect("multi-window Wayland clip");
        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&saved, &out).await.unwrap();
        let bytes = tokio::fs::metadata(&out).await.unwrap().len();
        let (r, g, b) = decoded_clip_background(&ffmpeg, &out).await;
        assert_clip_background("blue", r, g, b);
        println!(
            "wayland_multi_window_record selected_output={selected_output} segments={before} bytes={bytes} rgb={r},{g},{b} path={}",
            out.display()
        );
    }

    // ── published clip end vs. wall clock ──────────────────────────

    /// Origin for the monotonic clock encoded in the test window's pixels.
    #[cfg(target_os = "linux")]
    fn clock_origin() -> Instant {
        static ORIGIN: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
        *ORIGIN.get_or_init(Instant::now)
    }

    /// 10 ms clock code for one solid 48x48 block: four bits per channel,
    /// 40.96 s before it wraps. The saved clip's own last frame then says when
    /// it was captured, independent of the save request's wall clock.
    #[cfg(target_os = "linux")]
    fn clock_color(ms: u64) -> (u8, u8, u8) {
        let tick = ((ms / 10) & 0xFFF) as u16;
        let r = ((tick & 0x0F) as u8) * 16 + 8;
        let g = (((tick >> 4) & 0x0F) as u8) * 16 + 8;
        let b = (((tick >> 8) & 0x0F) as u8) * 16 + 8;
        (r, g, b)
    }

    #[cfg(target_os = "linux")]
    fn decode_clock_tick(r: u8, g: u8, b: u8) -> u64 {
        // H.264 yuv420 shifts a saturated block by a few levels; snap each
        // channel back to its nearest 16-level step.
        let step = |v: u8| -> u64 {
            (((v as i32 - 8) as f64) / 16.0).round().clamp(0.0, 15.0) as u64
        };
        step(r) | (step(g) << 4) | (step(b) << 8)
    }

    /// A 640x360 X11 window owned by the test process: a dark gradient with a
    /// bottom-left block carrying the monotonic clock code, redrawn at ~30 Hz.
    #[cfg(target_os = "linux")]
    struct ClockWindow {
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    #[cfg(target_os = "linux")]
    impl ClockWindow {
        const W: usize = 640;
        const H: usize = 360;
        /// Centre of the clock block in the 640x360 window.
        const SAMPLE: (usize, usize) = (32, 320);

        fn spawn() -> Self {
            let stop = Arc::new(AtomicBool::new(false));
            let worker_stop = stop.clone();
            let thread = std::thread::spawn(move || {
                use x11rb::protocol::xproto::{
                    CreateGCAux, CreateWindowAux, ImageFormat, PropMode, WindowClass,
                };
                use x11rb::wrapper::ConnectionExt as _;
                let (conn, screen) = x11rb::connect(None).expect("X11 connection");
                let root = conn.setup().roots[screen].root;
                let depth = conn.setup().roots[screen].root_depth;
                let visual = conn.setup().roots[screen].root_visual;
                let window = conn.generate_id().expect("window id");
                conn.create_window(
                    depth,
                    window,
                    root,
                    20,
                    20,
                    Self::W as u16,
                    Self::H as u16,
                    0,
                    WindowClass::INPUT_OUTPUT,
                    visual,
                    &CreateWindowAux::new().background_pixel(0x000c0c0c),
                )
                .expect("create window");
                let net_wm_name = conn
                    .intern_atom(false, b"_NET_WM_NAME")
                    .unwrap()
                    .reply()
                    .unwrap()
                    .atom;
                let utf8 = conn
                    .intern_atom(false, b"UTF8_STRING")
                    .unwrap()
                    .reply()
                    .unwrap()
                    .atom;
                let net_wm_pid = conn
                    .intern_atom(false, b"_NET_WM_PID")
                    .unwrap()
                    .reply()
                    .unwrap()
                    .atom;
                conn.change_property8(
                    PropMode::REPLACE,
                    window,
                    AtomEnum::WM_NAME,
                    AtomEnum::STRING,
                    b"PUBG Marker Test",
                )
                .unwrap();
                conn.change_property8(
                    PropMode::REPLACE,
                    window,
                    net_wm_name,
                    utf8,
                    b"PUBG Marker Test",
                )
                .unwrap();
                conn.change_property32(
                    PropMode::REPLACE,
                    window,
                    net_wm_pid,
                    AtomEnum::CARDINAL,
                    &[std::process::id()],
                )
                .unwrap();
                conn.change_property8(
                    PropMode::REPLACE,
                    window,
                    AtomEnum::WM_CLASS,
                    AtomEnum::STRING,
                    b"tslgame\0tslgame",
                )
                .unwrap();
                let gc = conn.generate_id().expect("gc id");
                conn.create_gc(gc, window, &CreateGCAux::new()).unwrap();
                conn.map_window(window).unwrap();
                conn.flush().unwrap();

                // Paint the dark gradient once; only the 48x48 clock block
                // moves, so the drawn tick stays fresh within a few ms of the
                // moment x11grab samples it.
                let mut pixels = vec![0u8; Self::W * Self::H * 4];
                for y in 0..Self::H {
                    for x in 0..Self::W {
                        let i = (y * Self::W + x) * 4;
                        let band = ((x / 8) % 24) as u8;
                        pixels[i] = 24 + band;
                        pixels[i + 1] = 30 + (y / 9) as u8 % 20;
                        pixels[i + 2] = 36 + (band / 2);
                        pixels[i + 3] = 0;
                    }
                }
                conn.put_image(
                    ImageFormat::Z_PIXMAP,
                    window,
                    gc,
                    Self::W as u16,
                    Self::H as u16,
                    0,
                    0,
                    0,
                    depth,
                    &pixels,
                )
                .unwrap();
                conn.flush().unwrap();
                let mut block = vec![0u8; 48 * 48 * 4];
                while !worker_stop.load(Ordering::Relaxed) {
                    let (r, g, b) = clock_color(clock_origin().elapsed().as_millis() as u64);
                    for pixel in block.chunks_exact_mut(4) {
                        pixel[0] = b;
                        pixel[1] = g;
                        pixel[2] = r;
                        pixel[3] = 0;
                    }
                    conn.put_image(
                        ImageFormat::Z_PIXMAP,
                        window,
                        gc,
                        48,
                        48,
                        8,
                        296,
                        0,
                        depth,
                        &block,
                    )
                    .unwrap();
                    conn.flush().unwrap();
                    std::thread::sleep(Duration::from_millis(5));
                }
                let _ = conn.free_gc(gc);
                let _ = conn.destroy_window(window);
                let _ = conn.flush();
            });
            Self {
                stop,
                thread: Some(thread),
            }
        }

        fn shutdown(mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    #[cfg(target_os = "linux")]
    async fn wait_for_segments(count: usize, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if GOP.lock().await.len() >= count {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        false
    }

    /// The PUBG auto-save saves whatever the RAM replay buffer holds when the
    /// post-roll expires: closed one-second GOPs that end on a keyframe, so
    /// the clip's last frame can be up to a segment before the save request.
    /// Event markers (and clipStartUtc) must be anchored to the clip's own
    /// end, not to the wall clock of the save call.
    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an X11 display with a window manager (Xvfb + xfwm4) and ffmpeg"]
    async fn real_clip_markers_anchor_to_the_saved_clip_end() {
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        let root = paths::root();
        let out = std::env::var("CAPTURE_OUT")
            .map(PathBuf::from)
            .unwrap_or_else(|_| root.join("clip-marker-boundary.mp4"));
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");

        let clock = ClockWindow::spawn();
        // The WM publishes _NET_CLIENT_LIST/_NET_WM_PID and the recorder picks
        // the window the same way production does.
        let pid = std::process::id();
        let mut found = None;
        for _ in 0..60 {
            found = tokio::task::spawn_blocking(move || window_for(pid, GameKind::Pubg))
                .await
                .unwrap();
            if found.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let window = found.expect("test clock window");
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        paths::ensure_dir(&paths::obs_dir().join("inbox"))
            .await
            .unwrap();
        clear().await;
        crate::pubg_events::reset_session();
        let capture = tokio::spawn(record(pid, GameKind::Pubg));

        assert!(
            wait_for_segments(2, Duration::from_secs(10)).await,
            "replay buffer did not close two GOPs (window={window:#x})"
        );
        // A kill the detector reports at this instant; the post-roll then
        // lands 0.9 s into the next GOP, where the buffer is nearly a full
        // segment stale.
        let t_event = Instant::now();
        crate::pubg_events::push_detection(
            t_event,
            &crate::pubg_events::Detection {
                kind: crate::pubg_events::EventKind::Kill,
                confidence: 0.9,
                roi: "killfeed",
            },
        );
        assert!(
            wait_for_segments(3, Duration::from_secs(10)).await,
            "replay buffer did not close the third GOP"
        );
        tokio::time::sleep(Duration::from_millis(900)).await;
        let t_call = Instant::now();
        let call_ms = clock_origin().elapsed().as_millis() as i64;
        let clip = crate::clips::save_clip().await.expect("save PUBG clip");
        crate::pubg_events::reset_session();
        let _ = capture.abort();
        let _ = capture.await;
        crate::recorder::set_test_session(false, None, 0);

        let clip_path = PathBuf::from(&clip.path);
        let decoded = tokio::process::Command::new(&ffmpeg)
            .args(["-v", "error", "-sseof", "-0.4", "-i"])
            .arg(&clip_path)
            .args(["-vf", "scale=640:360", "-f", "rawvideo", "-pix_fmt", "rgb24", "-"])
            .output()
            .await
            .expect("decode saved clip");
        assert!(
            decoded.status.success(),
            "saved clip could not be decoded: {}",
            String::from_utf8_lossy(&decoded.stderr)
        );
        let frame_len = ClockWindow::W * ClockWindow::H * 3;
        let frames: Vec<&[u8]> = decoded.stdout.chunks_exact(frame_len).collect();
        let last = frames.last().expect("decoded clip frames");
        let (sx, sy) = ClockWindow::SAMPLE;
        let at = (sy * ClockWindow::W + sx) * 3;
        let (r, g, b) = (last[at], last[at + 1], last[at + 2]);
        let tick = decode_clock_tick(r, g, b);
        let cycle = 4096 * 10i64;
        let mut last_ms = tick as i64 * 10;
        last_ms += cycle * ((call_ms - last_ms + cycle / 2).div_euclid(cycle));
        let lag_ms = call_ms - last_ms;
        let lag_s = lag_ms as f64 / 1000.0;
        let duration = clip.duration_sec.expect("clip duration");
        let marker = clip
            .events
            .iter()
            .find(|marker| marker.kind == "kill")
            .expect("kill marker in the saved clip");
        let event_age = (t_call - t_event).as_secs_f64();
        let actual_offset = duration - (event_age - lag_s);
        let error = marker.offset_s - actual_offset;

        if let Some(parent) = out.parent() {
            paths::ensure_dir(parent).await.unwrap();
        }
        tokio::fs::copy(&clip_path, &out).await.unwrap();
        println!(
            "clip_marker_alignment lag_ms={lag_ms} duration={duration:.3} event_age={event_age:.3} marker={:.3} actual={actual_offset:.3} error={error:+.3} rgb={r},{g},{b}",
            marker.offset_s
        );
        clock.shutdown();
        clear().await;

        assert!(
            (0.3..1.4).contains(&lag_s),
            "test did not land on a stale GOP (lag={lag_s:.3}s)"
        );
        // The synthetic window redraws its clock block on a separate thread,
        // so the tick read from a frame can lag x11grab's capture by tens of
        // ms, and the clip end includes one 33 ms frame. A stale GOP anchor
        // was >1.2 s off (pre-fix evidence), so 150 ms still proves the fix.
        assert!(
            error.abs() < 0.15,
            "kill marker at {:.3}s is {error:+.3}s off the clip's own event frame ({actual_offset:.3}s); \
             the replay buffer ended {lag_s:.3}s before the save call",
            marker.offset_s
        );
    }
}
