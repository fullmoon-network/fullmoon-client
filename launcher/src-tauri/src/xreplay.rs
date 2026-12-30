//! XComposite needs pixmap import, absent on software EGL. Capture only the
//! launched JVM's X11 window instead. Store closed one-second GOPs in RAM.
//! On a Wayland-only session the same GOP ring is fed by an xdg-desktop-portal
//! ScreenCast (PipeWire) capture, because x11grab has no display to read.
use crate::{
    clips,
    error::{Error, Result},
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
        atomic::{AtomicBool, Ordering::SeqCst},
        Arc,
    },
    time::Duration,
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
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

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

/// Encoder and one-second TS segmenter shared by the X11 and Wayland inputs.
fn encode_args(audio: bool) -> Vec<String> {
    let mut args: Vec<String> = vec![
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
    ];
    if audio {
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
    args.extend(encode_args(audio.is_some()));
    args
}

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

fn portal_capture_args(audio: Option<&AudioInput>) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "-v".into(),
        "warning".into(),
        "-y".into(),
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
    if let Some(input) = audio {
        args.extend([
            "-f".into(),
            input.format.into(),
            "-i".into(),
            input.device.clone(),
        ]);
    }
    args.extend(encode_args(audio.is_some()));
    args
}

// ── Wayland screen capture: xdg-desktop-portal ScreenCast ─────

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
        return Err(portal_failed(method, format!("unexpected request handle {handle}")));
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

pub async fn record(pid: u32) -> Result<()> {
    // A Wayland-only session has no X display at all, so x11grab can never
    // work there: capture the compositor output through the desktop portal.
    if wayland_only() {
        return record_portal().await;
    }
    // Check the display before looking for the window: without an X display
    // `x11rb::connect` fails and `window(pid)` would return None forever.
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

async fn record_portal() -> Result<()> {
    PORTAL_CANCELLED.store(false, SeqCst);
    let dir = PathBuf::from("/dev/shm").join(format!("fullmoon-{}", uuid::Uuid::new_v4()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let scratch = Scratch(dir);
    let exe = clips::tool_for(&clips::load_settings().await, "ffmpeg");
    let audio = audio_input(&exe).await;
    match &audio {
        Some(input) => eprintln!("[clips] capture audio: {}:{}", input.format, input.device),
        None => eprintln!("[clips] capture audio unavailable; video only"),
    }
    let stream = portal_stream().await?;
    eprintln!("[clips] Wayland portal ScreenCast node={}", stream.node);
    let mut attempt = capture_portal(&exe, &scratch.0, &stream, audio.as_ref()).await;
    if let Err(error) = &attempt {
        eprintln!("[clips] Wayland portal capture attempt ended: {error}");
    }
    if attempt.is_err() && audio.is_some() && super::state() != 2 {
        // A screencast can stall before its first frame for reasons that have
        // nothing to do with audio (the compositor produced no new frame to
        // copy), so give the same stream one more chance with audio before
        // falling back to a silent clip.
        eprintln!("[clips] portal capture stalled before any segment; retrying with audio");
        attempt = capture_portal(&exe, &scratch.0, &stream, audio.as_ref()).await;
        if let Err(error) = &attempt {
            eprintln!("[clips] Wayland portal capture attempt ended: {error}");
        }
        if attempt.is_err() && super::state() != 2 {
            eprintln!("[clips] capture audio failed before any segment; retrying video only");
            return capture_portal(&exe, &scratch.0, &stream, None).await;
        }
    }
    attempt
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
    let outcome = collect_segments(&mut child, cwd).await;
    stop(&mut child).await;
    outcome?;
    Err(Error::Invalid("window capture ended".into()))
}

/// Wayland: gst-launch-1.0 reads the portal's PipeWire node with the remote
/// fd the portal granted, pins it to 1280x720 I420 at 30 fps and writes raw
/// frames to stdout; ffmpeg encodes and segments that pipe exactly like the
/// x11grab input, so the GOP ring and `save()` are shared.
async fn capture_portal(
    exe: &Path,
    cwd: &Path,
    stream: &PortalStream,
    audio: Option<&AudioInput>,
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
        .args(portal_capture_args(audio))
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
            let tail: String = text.chars().rev().take(2000).collect::<String>().chars().rev().collect();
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

/// Read the one-second TS segment list ffmpeg prints on stdout and keep the
/// newest 30 GOPs in RAM. Returns when the list ends or stalls.
async fn collect_segments(child: &mut tokio::process::Child, cwd: &Path) -> Result<()> {
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    loop {
        let next = match tokio::time::timeout(Duration::from_secs(30), lines.next_line()).await {
            Ok(Ok(next)) => next,
            Ok(Err(error)) => return Err(error.into()),
            Err(_) => return Err(Error::Invalid("window capture stalled".into())),
        };
        match next {
            Some(name) => {
                if !matches!(name.as_str(), "0.ts" | "1.ts" | "2.ts" | "3.ts") {
                    break;
                }
                let data = tokio::fs::read(cwd.join(name)).await?;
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
    Ok(())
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
        assert!(gst.contains(&"video/x-raw,format=I420,width=1280,height=720,framerate=30/1".to_owned()));
        assert_eq!(gst.last().unwrap(), "sync=false");

        let video = portal_capture_args(None);
        assert!(video.windows(2).any(|w| w == ["-f", "rawvideo"]));
        assert!(video.windows(2).any(|w| w == ["-video_size", "1280x720"]));
        assert!(video.windows(2).any(|w| w == ["-framerate", "30"]));
        assert!(video.windows(2).any(|w| w == ["-i", "pipe:0"]));
        assert_eq!(video.iter().filter(|a| *a == "-i").count(), 1);
        assert!(!video.contains(&"-c:a".to_owned()));

        let input = AudioInput {
            format: "pulse",
            device: "fullmoon_test.monitor".into(),
        };
        let with = portal_capture_args(Some(&input));
        assert_eq!(with.iter().filter(|a| *a == "-i").count(), 2);
        assert!(with.windows(2).any(|w| w == ["-c:a", "aac"]));
        assert_eq!(with.last().unwrap(), "%d.ts");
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

        // A Wayland-only session now dispatches to the portal capture path
        // (covered by real_wayland_portal_screencast); this harness only has a
        // bare Weston/PipeWire stack, so assert the dispatch predicate instead
        // of starting a ScreenCast session here.
        assert!(wayland_only(), "wayland_only() must route to the portal path");
        eprintln!("[wayland] WAYLAND_DISPLAY={wayland} wayland_only()=true (portal path)");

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

    #[tokio::test]
    #[ignore = "needs an isolated Wayland session (sway + xdg-desktop-portal + xdg-desktop-portal-wlr) with PipeWire"]
    async fn real_wayland_portal_screencast() {
        assert_eq!(
            std::env::var("FULLMOON_PORTAL_ISOLATED").as_deref(),
            Ok("1"),
            "refusing to drive the user's desktop portal outside the isolated harness"
        );
        assert!(
            std::env::var_os("FULLMOON_DATA_ROOT").is_some(),
            "FULLMOON_DATA_ROOT must point at a throwaway data root"
        );
        assert!(wayland_only(), "harness must look like a Wayland-only session");
        assert_eq!(std::env::var("XDG_SESSION_TYPE").as_deref(), Ok("wayland"));
        let seconds = std::env::var("FULLMOON_PORTAL_SECS")
            .ok()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(4);

        // Drive the production path: the recorder loop calls xreplay::record(),
        // which must open a ScreenCast session and fill the GOP ring.
        super::super::started(std::process::id());
        let mut state = super::super::state();
        for _ in 0..480 {
            state = super::super::state();
            if state == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert_eq!(
            state, 2,
            "Wayland portal capture never reached the recording state"
        );
        tokio::time::sleep(Duration::from_secs(seconds)).await;

        let clip = crate::clips::save_clip().await.expect("clip save");
        super::super::finished().await;
        assert_eq!(super::super::state(), 0, "capture did not stop cleanly");
        eprintln!(
            "[portal] clip {} duration={:?} size={} thumbnail={:?}",
            clip.path, clip.duration_sec, clip.size_bytes, clip.thumbnail_path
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
        eprintln!("[portal] streams:\n{streams}");
        assert!(probe.status.success(), "ffprobe failed");
        assert!(
            streams.contains("codec_name=h264"),
            "no H.264 video stream: {streams}"
        );
        assert!(
            streams.contains("width=1280") && streams.contains("height=720"),
            "portal capture is not 1280x720: {streams}"
        );
        assert!(
            clip.duration_sec.unwrap_or(0.0) >= 2.0,
            "clip is too short: {:?}",
            clip.duration_sec
        );

        // The compositor background is solid #3366cc, so the mean frame colour
        // proves the pixels came from the compositor through the portal node.
        let frame = Command::new("ffmpeg")
            .args([
                "-v", "error", "-i", &clip.path, "-frames:v", "1", "-vf", "scale=64:36",
                "-f", "rawvideo", "-pix_fmt", "rgb24", "-",
            ])
            .output()
            .await
            .expect("ffmpeg frame");
        let rgb = frame.stdout;
        assert_eq!(rgb.len(), 64 * 36 * 3, "unexpected frame size {}", rgb.len());
        let mean = |channel: usize| -> f64 {
            rgb.chunks(3)
                .map(|pixel| pixel[channel] as f64)
                .sum::<f64>()
                / (64 * 36) as f64
        };
        let (r, g, b) = (mean(0), mean(1), mean(2));
        eprintln!("[portal] frame mean RGB = ({r:.1}, {g:.1}, {b:.1}) expected (51, 102, 204)");
        assert!(
            b > 170.0 && r < 90.0 && (70.0..140.0).contains(&g) && b - r > 90.0,
            "frame is not the #3366cc compositor background: ({r:.1}, {g:.1}, {b:.1})"
        );

        if std::env::var("FULLMOON_EXPECT_AUDIO").as_deref() == Ok("1") {
            assert!(
                streams.contains("codec_name=aac"),
                "no AAC audio stream: {streams}"
            );
            let volume = Command::new("ffmpeg")
                .args([
                    "-hide_banner", "-nostats", "-i", &clip.path, "-map", "0:a:0",
                    "-af", "volumedetect", "-f", "null", "-",
                ])
                .output()
                .await
                .expect("ffmpeg volumedetect");
            let report = String::from_utf8_lossy(&volume.stderr);
            let peak = volume_db(&report, "max_volume: ");
            eprintln!("[portal] audio max_volume={peak} dB");
            assert!(peak > -60.0, "portal audio is silent (max {peak} dB)");
        }
    }

    /// `xdg-desktop-portal-wlr` runs `chooser_cmd` for every `Start`; the harness
    /// points that at a stub which records each call and cancels. Dismissing the
    /// prompt must not be answered with another prompt: one call, the failed
    /// state, and a reason the clip status surface explains.
    #[tokio::test]
    #[ignore = "needs the isolated Wayland portal harness with a cancelling output chooser"]
    async fn real_wayland_portal_cancel_stops_retrying() {
        assert_eq!(
            std::env::var("FULLMOON_PORTAL_ISOLATED").as_deref(),
            Ok("1"),
            "refusing to drive the user's desktop portal outside the isolated harness"
        );
        assert!(wayland_only(), "harness must look like a Wayland-only session");
        let log = std::env::var("FULLMOON_CHOOSER_LOG").expect("FULLMOON_CHOOSER_LOG");
        let calls = || -> usize {
            std::fs::read_to_string(&log).unwrap_or_default().lines().count()
        };

        super::super::started(std::process::id());
        let mut state = super::super::state();
        for _ in 0..240 {
            state = super::super::state();
            if state == 3 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        assert_eq!(state, 3, "a cancelled prompt did not stop the recorder");
        assert_eq!(
            super::super::reason(),
            2,
            "a cancelled portal prompt needs its own reason"
        );
        assert!(portal_cancelled());
        assert_eq!(calls(), 1, "the chooser ran more than once for one cancel");
        // The old loop slept 1s, then 2s, re-opening the prompt on every pass.
        tokio::time::sleep(Duration::from_secs(6)).await;
        eprintln!("[portal] cancelled prompt chooser calls after 6s: {}", calls());
        assert_eq!(calls(), 1, "the cancelled screen-sharing prompt came back");
        super::super::finished().await;
        assert_eq!(super::super::state(), 0, "capture did not stop cleanly");
    }
}
