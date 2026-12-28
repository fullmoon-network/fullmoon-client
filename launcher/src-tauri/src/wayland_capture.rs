//! Minimal wlr-screencopy client for sway/wlroots Wayland sessions.
//!
//! The launcher only reads compositor-provided frames. It does not inject into
//! or open the game process, so the same non-invasive boundary as X11grab is
//! preserved on native Wayland outputs.
use crate::error::{Error, Result};
use memmap2::MmapMut;
use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    os::fd::{AsFd, AsRawFd},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use tokio::io::AsyncWriteExt;
use wayland_client::{
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_buffer, wl_output, wl_registry, wl_shm, wl_shm_pool},
    Connection, Dispatch, EventQueue, QueueHandle,
};
use wayland_protocols_wlr::screencopy::v1::client::{
    zwlr_screencopy_frame_v1::{self, ZwlrScreencopyFrameV1},
    zwlr_screencopy_manager_v1::ZwlrScreencopyManagerV1,
};

const BYTES_PER_PIXEL: usize = 4;
const FRAME_WAIT: Duration = Duration::from_secs(3);
const SWAY_LOOKUP_WAIT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    /// `wl_shm` XRGB8888: bytes B, G, R, unused. FFmpeg calls this `bgr0`.
    Bgr0,
    /// `wl_shm` ARGB8888: bytes B, G, R, A. FFmpeg calls this `bgra`.
    Bgra,
}

impl PixelFormat {
    fn from_shm(format: wl_shm::Format) -> Option<Self> {
        match format {
            wl_shm::Format::Xrgb8888 => Some(Self::Bgr0),
            wl_shm::Format::Argb8888 => Some(Self::Bgra),
            _ => None,
        }
    }

    fn to_shm(self) -> wl_shm::Format {
        match self {
            Self::Bgr0 => wl_shm::Format::Xrgb8888,
            Self::Bgra => wl_shm::Format::Argb8888,
        }
    }

    pub fn ffmpeg_name(self) -> &'static str {
        match self {
            Self::Bgr0 => "bgr0",
            Self::Bgra => "bgra",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FrameInfo {
    pub width: u32,
    pub height: u32,
    pub stride: u32,
    pub format: PixelFormat,
}

impl FrameInfo {
    fn packed_row_bytes(self) -> usize {
        self.width as usize * BYTES_PER_PIXEL
    }

    fn bytes(self) -> usize {
        self.stride as usize * self.height as usize
    }
}

pub struct OwnedFrame {
    pub info: FrameInfo,
    pub data: Vec<u8>,
}

pub struct Captured<'a> {
    pub info: FrameInfo,
    data: &'a [u8],
}

impl Captured<'_> {
    pub fn data(&self) -> &[u8] {
        self.data
    }
}

#[derive(Default)]
struct OutputState {
    name: Option<String>,
}

#[derive(Default)]
struct State {
    buffer: Option<(wl_shm::Format, u32, u32, u32)>,
    ready: bool,
    failed: bool,
    outputs: Vec<OutputState>,
}

impl State {
    fn reset_frame(&mut self) {
        self.buffer = None;
        self.ready = false;
        self.failed = false;
    }
}

impl Dispatch<ZwlrScreencopyFrameV1, ()> for State {
    fn event(
        state: &mut Self,
        _: &ZwlrScreencopyFrameV1,
        event: zwlr_screencopy_frame_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            zwlr_screencopy_frame_v1::Event::Buffer {
                format,
                width,
                height,
                stride,
            } => {
                state.buffer = format
                    .into_result()
                    .ok()
                    .map(|f| (f, width, height, stride));
            }
            zwlr_screencopy_frame_v1::Event::Ready { .. } => state.ready = true,
            zwlr_screencopy_frame_v1::Event::Failed => state.failed = true,
            _ => {}
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl Dispatch<wl_output::WlOutput, usize> for State {
    fn event(
        state: &mut Self,
        _: &wl_output::WlOutput,
        event: wl_output::Event,
        index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_output::Event::Name { name } = event {
            if let Some(output) = state.outputs.get_mut(*index) {
                output.name = Some(name);
            }
        }
    }
}

delegate_noop!(State: ignore ZwlrScreencopyManagerV1);
delegate_noop!(State: ignore wl_shm::WlShm);
delegate_noop!(State: ignore wl_shm_pool::WlShmPool);
delegate_noop!(State: ignore wl_buffer::WlBuffer);

struct ShmBuffer {
    _file: File,
    map: MmapMut,
    pool: wl_shm_pool::WlShmPool,
    buffer: wl_buffer::WlBuffer,
    info: FrameInfo,
}

impl ShmBuffer {
    fn new(shm: &wl_shm::WlShm, qh: &QueueHandle<State>, info: FrameInfo) -> Result<Self> {
        let len = info.bytes();
        if len == 0 || len > i32::MAX as usize {
            return Err(Error::Invalid(
                "Wayland screen capture returned an excessive frame size".into(),
            ));
        }
        let path =
            PathBuf::from("/dev/shm").join(format!("fullmoon-wl-{}.buf", uuid::Uuid::new_v4()));
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)?;
        let _ = std::fs::remove_file(&path);
        file.set_len(len as u64)?;
        // SAFETY: the file is owned by this buffer, sized above, and only
        // accessed through this mapping until the buffer is dropped.
        let map = unsafe { MmapMut::map_mut(&file)? };
        let pool = shm.create_pool(file.as_fd(), len as i32, qh, ());
        let buffer = pool.create_buffer(
            0,
            info.width as i32,
            info.height as i32,
            info.stride as i32,
            info.format.to_shm(),
            qh,
            (),
        );
        Ok(Self {
            _file: file,
            map,
            pool,
            buffer,
            info,
        })
    }
}

impl Drop for ShmBuffer {
    fn drop(&mut self) {
        self.buffer.destroy();
        self.pool.destroy();
    }
}

pub struct WaylandCapture {
    conn: Connection,
    queue: EventQueue<State>,
    qh: QueueHandle<State>,
    shm: wl_shm::WlShm,
    manager: ZwlrScreencopyManagerV1,
    output: wl_output::WlOutput,
    output_version: u32,
    output_name: Option<String>,
    state: State,
    buffer: Option<ShmBuffer>,
}

fn wayland_error(context: &str, error: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("Wayland screen capture {context}: {error}"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SwayView {
    Found {
        output: String,
        native: bool,
        title: Option<String>,
        class: Option<String>,
        instance: Option<String>,
    },
    Missing,
    Unavailable,
}

impl SwayView {
    /// Whether a capture backend may start without risking the wrong output.
    /// Native Wayland views need to be mapped before output selection; XWayland
    /// views stay on X11 whenever an X server is available, and a compositor
    /// without sway IPC falls back to its first output.
    pub(crate) fn capture_ready(&self, display_present: bool) -> bool {
        match self {
            Self::Found { native: true, .. } => true,
            Self::Found { native: false, .. } => !display_present,
            Self::Missing => false,
            Self::Unavailable => !display_present,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ViewMatch {
    output: String,
    rect: (i64, i64, i64, i64),
    shell: Option<String>,
    title: Option<String>,
    class: Option<String>,
    instance: Option<String>,
    area: u64,
    id: Option<u64>,
}

fn collect_views_for_pid(
    node: &serde_json::Value,
    pid: u32,
    inherited_output: Option<&str>,
    visible_only: bool,
    views: &mut Vec<ViewMatch>,
) {
    let output = node
        .get("output")
        .and_then(serde_json::Value::as_str)
        .or(inherited_output);
    if node.get("pid").and_then(serde_json::Value::as_u64) == Some(pid as u64)
        && (!visible_only
            || node
                .get("visible")
                .and_then(serde_json::Value::as_bool)
                .unwrap_or(true))
    {
        if let Some(output) = output {
            let rect = node.get("rect");
            let width = rect
                .and_then(|rect| rect.get("width"))
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            let height = rect
                .and_then(|rect| rect.get("height"))
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0);
            let x = rect
                .and_then(|rect| rect.get("x"))
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            let y = rect
                .and_then(|rect| rect.get("y"))
                .and_then(serde_json::Value::as_i64)
                .unwrap_or(0);
            views.push(ViewMatch {
                output: output.to_owned(),
                rect: (x, y, width as i64, height as i64),
                shell: node
                    .get("shell")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                title: node
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned),
                class: node
                    .pointer("/window_properties/class")
                    .and_then(serde_json::Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                instance: node
                    .pointer("/window_properties/instance")
                    .and_then(serde_json::Value::as_str)
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned),
                area: width.saturating_mul(height),
                id: node.get("id").and_then(serde_json::Value::as_u64),
            });
        }
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(serde_json::Value::as_array) {
            for child in children {
                collect_views_for_pid(child, pid, output, visible_only, views);
            }
        }
    }
}

fn preferred_view(candidate: &ViewMatch, current: &ViewMatch) -> bool {
    candidate.area > current.area
        || (candidate.area == current.area
            && match (candidate.id, current.id) {
                (Some(candidate), Some(current)) => candidate < current,
                _ => false,
            })
}

fn best_view(views: Vec<ViewMatch>) -> Option<ViewMatch> {
    let mut best = None;
    for view in views {
        if best
            .as_ref()
            .map_or(true, |current| preferred_view(&view, current))
        {
            best = Some(view);
        }
    }
    best
}

fn find_view_for_pid(
    node: &serde_json::Value,
    pid: u32,
    inherited_output: Option<&str>,
    visible_only: bool,
) -> Option<ViewMatch> {
    let mut views = Vec::new();
    collect_views_for_pid(node, pid, inherited_output, visible_only, &mut views);
    best_view(views)
}

fn view_for_pid(tree: &serde_json::Value, pid: u32) -> Option<ViewMatch> {
    find_view_for_pid(tree, pid, None, true).or_else(|| find_view_for_pid(tree, pid, None, false))
}

/// Sway's IPC tree exposes each view's PID, shell and workspace output. This
/// is compositor metadata only; it never reads the game process.
#[cfg(test)]
pub(crate) fn output_for_pid(tree: &serde_json::Value, pid: u32) -> Option<String> {
    view_for_pid(tree, pid).map(|view| view.output)
}

/// Sway layout metadata for `pid`'s visible view: the output connector name
/// and the view's layout rect `(x, y, width, height)`.
pub(crate) fn sway_view_layout_in_tree(
    tree: &serde_json::Value,
    pid: u32,
) -> Option<(String, (i64, i64, i64, i64))> {
    view_for_pid(tree, pid).map(|view| (view.output, view.rect))
}

/// Fraction of `output_name`'s logical rect covered by the view. Both sway
/// rects are logical layout coordinates, so the fraction is independent of the
/// output's scale and of the screencopy buffer's pixel size.
pub(crate) fn view_fraction_in_output(
    view_rect: (i64, i64, i64, i64),
    view_output: &str,
    output_name: &str,
    output_rect: (i64, i64, i64, i64),
) -> Option<(f64, f64, f64, f64)> {
    if view_output != output_name
        || view_rect.2 <= 0
        || view_rect.3 <= 0
        || output_rect.2 <= 0
        || output_rect.3 <= 0
    {
        return None;
    }
    Some((
        (view_rect.0 - output_rect.0) as f64 / output_rect.2 as f64,
        (view_rect.1 - output_rect.1) as f64 / output_rect.3 as f64,
        view_rect.2 as f64 / output_rect.2 as f64,
        view_rect.3 as f64 / output_rect.3 as f64,
    ))
}

#[cfg(test)]
pub(crate) fn sway_view_areas_for_pid(pid: u32) -> Vec<(String, u64)> {
    let Ok(output) = Command::new("swaymsg")
        .args(["-t", "get_tree", "-r"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let Ok(tree) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return Vec::new();
    };
    let mut views = Vec::new();
    collect_views_for_pid(&tree, pid, None, true, &mut views);
    views
        .into_iter()
        .map(|view| (view.output, view.area))
        .collect()
}

pub(crate) fn sway_view_in_tree(tree: &serde_json::Value, pid: u32) -> SwayView {
    view_for_pid(tree, pid)
        .map(|view| SwayView::Found {
            native: view.shell.as_deref() != Some("xwayland"),
            output: view.output,
            title: view.title,
            class: view.class,
            instance: view.instance,
        })
        .unwrap_or(SwayView::Missing)
}

/// Collect sway's exact X11 window ids for `pid`. The caller ranks multiple
/// PID-less views with the same X11 viewable/area rules as `window_for`.
pub(crate) fn sway_x11_windows_for_pid(pid: u32) -> Vec<u32> {
    fn collect(node: &serde_json::Value, pid: u32, windows: &mut Vec<u32>) {
        if node.get("pid").and_then(serde_json::Value::as_u64) == Some(pid as u64) {
            if let Some(window) = node.get("window").and_then(serde_json::Value::as_u64) {
                if let Ok(window) = u32::try_from(window) {
                    if window != 0 && !windows.contains(&window) {
                        windows.push(window);
                    }
                }
            }
        }
        for key in ["nodes", "floating_nodes"] {
            if let Some(children) = node.get(key).and_then(serde_json::Value::as_array) {
                for child in children {
                    collect(child, pid, windows);
                }
            }
        }
    }
    let Ok(output) = Command::new("swaymsg")
        .args(["-t", "get_tree", "-r"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    let Ok(tree) = serde_json::from_slice::<serde_json::Value>(&output.stdout) else {
        return Vec::new();
    };
    let mut windows = Vec::new();
    collect(&tree, pid, &mut windows);
    windows
}

/// Return sway's exact X11 window id only when that PID owns one unique view.
#[cfg(test)]
pub(crate) fn sway_x11_window_for_pid(pid: u32) -> Option<u32> {
    let mut windows = sway_x11_windows_for_pid(pid);
    if windows.len() == 1 {
        windows.pop()
    } else {
        None
    }
}

fn sway_command_bytes(args: &[&str]) -> Option<Vec<u8>> {
    let mut child = Command::new("swaymsg")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    let reader = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).ok().map(|_| bytes)
    });
    let deadline = Instant::now() + SWAY_LOOKUP_WAIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let bytes = reader.join().ok().flatten();
    let status = status?;
    if !status.success() {
        return None;
    }
    bytes
}

fn sway_tree() -> Option<serde_json::Value> {
    let bytes = sway_command_bytes(&["-t", "get_tree", "-r"])?;
    serde_json::from_slice::<serde_json::Value>(&bytes).ok()
}

struct SwayOutput {
    rect: (i64, i64, i64, i64),
    transform: String,
}

fn sway_output_rects() -> Option<Vec<(String, SwayOutput)>> {
    let bytes = sway_command_bytes(&["-t", "get_outputs", "-r"])?;
    let outputs = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
    let mut rects = Vec::new();
    for output in outputs.as_array()? {
        let name = output.get("name").and_then(serde_json::Value::as_str)?;
        let rect = output.get("rect")?;
        let x = rect.get("x").and_then(serde_json::Value::as_i64)?;
        let y = rect.get("y").and_then(serde_json::Value::as_i64)?;
        let width = rect.get("width").and_then(serde_json::Value::as_i64)?;
        let height = rect.get("height").and_then(serde_json::Value::as_i64)?;
        let transform = output
            .get("transform")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("normal")
            .to_owned();
        rects.push((
            name.to_owned(),
            SwayOutput {
                rect: (x, y, width, height),
                transform,
            },
        ));
    }
    Some(rects)
}

/// Convert a fraction of the output's logical rect into the orientation of the
/// wlr-screencopy buffer. wlroots renders rotated outputs into the unrotated
/// mode-sized buffer, so 90/270 swap axes and flipped transforms mirror one
/// axis in addition to the rotation. Unknown transforms return `None` so
/// callers keep whole-output ROIs.
pub(crate) fn buffer_fraction(
    fraction: (f64, f64, f64, f64),
    transform: &str,
) -> Option<(f64, f64, f64, f64)> {
    let (x, y, w, h) = fraction;
    Some(match transform {
        "normal" => (x, y, w, h),
        "90" => (1.0 - y - h, x, h, w),
        "180" => (1.0 - x - w, 1.0 - y - h, w, h),
        "270" => (y, 1.0 - x - w, h, w),
        "flipped" => (1.0 - x - w, y, w, h),
        "flipped-90" => (1.0 - y - h, 1.0 - x - w, h, w),
        "flipped-180" => (x, 1.0 - y - h, w, h),
        "flipped-270" => (y, x, h, w),
        _ => return None,
    })
}

/// Rotation (degrees) and transform flip flag of the captured frame relative
/// to the window's own canonical 320x180 layout for a sway output transform.
pub(crate) fn transform_orientation(transform: &str) -> Option<(u16, bool)> {
    match transform {
        "normal" => Some((0, false)),
        "90" => Some((90, false)),
        "180" => Some((180, false)),
        "270" => Some((270, false)),
        "flipped" => Some((0, true)),
        "flipped-90" => Some((90, true)),
        "flipped-180" => Some((180, true)),
        "flipped-270" => Some((270, true)),
        _ => None,
    }
}

/// Fraction of the captured frame occupied by `pid`'s view in buffer
/// orientation, plus the window's rotation and flip state inside that frame.
/// `None` when sway cannot attribute the view to that output (first-output
/// fallback).
pub(crate) fn sway_content_fraction_for_pid(
    pid: u32,
    output_name: &str,
) -> Option<((f64, f64, f64, f64), u16, bool)> {
    let tree = sway_tree()?;
    let (view_output, view_rect) = sway_view_layout_in_tree(&tree, pid)?;
    let outputs = sway_output_rects()?;
    let (_, output) = outputs.into_iter().find(|(name, _)| name == output_name)?;
    let logical = view_fraction_in_output(view_rect, &view_output, output_name, output.rect)?;
    let (rotation, flipped) = transform_orientation(&output.transform)?;
    let fraction = buffer_fraction(logical, &output.transform)?;
    Some((fraction, rotation, flipped))
}

pub(crate) fn sway_view_for_pid(pid: u32) -> SwayView {
    let Some(tree) = sway_tree() else {
        return SwayView::Unavailable;
    };
    sway_view_in_tree(&tree, pid)
}

#[cfg(test)]
pub(crate) fn corner_bgr(frame: &OwnedFrame) -> (u8, u8, u8) {
    let width = frame.info.width as usize;
    let height = frame.info.height as usize;
    let stride = frame.info.stride as usize;
    let edge = 16usize.min(width).min(height);
    let mut sums = [0u64; 3];
    for y in (height - edge)..height {
        for x in (width - edge)..width {
            let offset = y * stride + x * 4;
            for channel in 0..3 {
                sums[channel] += frame.data[offset + channel] as u64;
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

#[cfg(test)]
pub(crate) async fn move_test_client_to_output(pid: u32, output: &str) {
    let mut moved = false;
    for _ in 0..30 {
        let status = tokio::process::Command::new("swaymsg")
            .arg(format!("[pid={pid}] move container to output {output}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        if matches!(status, Ok(status) if status.success()) {
            moved = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(moved, "could not move pid {pid} to {output}");
}

#[cfg(test)]
pub(crate) async fn place_test_client_on_output(pid: u32, output: &str) {
    move_test_client_to_output(pid, output).await;
    let first_output = WaylandCapture::connect()
        .ok()
        .and_then(|capture| capture.output_name().map(str::to_owned));
    assert_ne!(
        first_output.as_deref(),
        Some(output),
        "test target output must not already be the default first output"
    );
    let mut selected = false;
    for _ in 0..30 {
        if let Ok(mut capture) = WaylandCapture::connect_for_pid(pid) {
            if capture.output_name() == Some(output) {
                let frame = capture
                    .capture_owned()
                    .expect("Wayland target output frame");
                let (b, g, r) = corner_bgr(&frame);
                println!(
                    "wayland_output_selected output={output} size={}x{} b={b} g={g} r={r}",
                    frame.info.width, frame.info.height
                );
                if let Ok(background) = std::env::var("CAPTURE_BACKGROUND") {
                    match background.as_str() {
                        "red" => assert!(
                            r > b + 80,
                            "selected Wayland output is not red: b={b} g={g} r={r}"
                        ),
                        "blue" => assert!(
                            b > r + 80,
                            "selected Wayland output is not blue: b={b} g={g} r={r}"
                        ),
                        other => panic!("unknown CAPTURE_BACKGROUND {other}"),
                    }
                }
                selected = true;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(selected, "Wayland connector did not select output {output}");
}

fn select_output_index(outputs: &[OutputState], preferred: Option<&str>) -> usize {
    preferred
        .and_then(|name| {
            outputs
                .iter()
                .position(|output| output.name.as_deref() == Some(name))
        })
        .unwrap_or(0)
}

impl WaylandCapture {
    /// Connect to the current WAYLAND_DISPLAY and bind wlr-screencopy.
    /// Returns an error instead of hanging when the compositor does not
    /// advertise that protocol.
    pub fn connect() -> Result<Self> {
        Self::connect_inner(None)
    }

    /// Prefer the sway output that currently contains `pid`'s view. Falls
    /// back to the first output when sway IPC or the output name is absent.
    pub fn connect_for_pid(pid: u32) -> Result<Self> {
        Self::connect_inner(Some(pid))
    }

    fn connect_inner(pid: Option<u32>) -> Result<Self> {
        let conn = Connection::connect_to_env().map_err(|e| wayland_error("unavailable", e))?;
        let (globals, mut queue) =
            registry_queue_init::<State>(&conn).map_err(|e| wayland_error("registry", e))?;
        let qh = queue.handle();
        let shm = globals
            .bind::<wl_shm::WlShm, _, _>(&qh, 1..=1, ())
            .map_err(|e| wayland_error("shared memory", e))?;
        let manager = globals
            .bind::<ZwlrScreencopyManagerV1, _, _>(&qh, 1..=1, ())
            .map_err(|_| {
                Error::Invalid(
                    "Wayland compositor does not expose wlr-screencopy (sway/wlroots required)"
                        .into(),
                )
            })?;

        let mut state = State::default();
        let mut outputs = Vec::new();
        let mut versions = Vec::new();
        let output_globals: Vec<_> = globals
            .contents()
            .clone_list()
            .into_iter()
            .filter(|global| global.interface == "wl_output")
            .collect();
        for global in output_globals {
            let version = global.version.min(4);
            let index = state.outputs.len();
            state.outputs.push(OutputState { name: None });
            let output: wl_output::WlOutput =
                globals.registry().bind(global.name, version, &qh, index);
            outputs.push(output);
            versions.push(version);
        }
        if outputs.is_empty() {
            return Err(Error::Invalid("Wayland compositor has no output".into()));
        }
        queue
            .roundtrip(&mut state)
            .map_err(|e| wayland_error("output discovery", e))?;

        let preferred = pid.and_then(|pid| {
            if outputs.len() > 1 {
                match sway_view_for_pid(pid) {
                    SwayView::Found { output, .. } => Some(output),
                    _ => None,
                }
            } else {
                None
            }
        });
        let selected = select_output_index(&state.outputs, preferred.as_deref());
        let output_name = state.outputs[selected].name.clone();
        let output_version = versions[selected];
        for (index, output) in outputs.iter().enumerate() {
            if index != selected && versions[index] >= 3 {
                output.release();
            }
        }
        let output = outputs
            .into_iter()
            .nth(selected)
            .ok_or_else(|| Error::Invalid("Wayland compositor has no output".into()))?;
        Ok(Self {
            conn,
            queue,
            qh,
            shm,
            manager,
            output,
            output_version,
            output_name,
            state,
            buffer: None,
        })
    }

    /// User-facing output name when the compositor exposes wl_output v4 names.
    pub fn output_name(&self) -> Option<&str> {
        self.output_name.as_deref()
    }

    /// Whether the compositor still places `pid`'s visible view on this
    /// capture's output. Missing output names or a failed sway lookup retain
    /// the existing first-output fallback rather than forcing a reconnect.
    pub(crate) fn output_matches_pid(&self, pid: u32) -> bool {
        let Some(current) = self.output_name.as_deref() else {
            return true;
        };
        match sway_view_for_pid(pid) {
            SwayView::Found { output, .. } => output == current,
            _ => true,
        }
    }

    /// True when the current Wayland session can expose at least one output
    /// through wlr-screencopy.
    pub fn available() -> bool {
        std::env::var_os("WAYLAND_DISPLAY").is_some() && Self::connect().is_ok()
    }

    fn wait_until<F: Fn(&State) -> bool>(&mut self, timeout: Duration, done: F) -> Result<()> {
        let deadline = Instant::now() + timeout;
        loop {
            self.queue
                .dispatch_pending(&mut self.state)
                .map_err(|e| wayland_error("dispatch", e))?;
            if done(&self.state) {
                return Ok(());
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(Error::Invalid("Wayland screen copy timed out".into()));
            }
            self.conn.flush().map_err(|e| wayland_error("flush", e))?;
            let Some(guard) = self.queue.prepare_read() else {
                std::thread::sleep(Duration::from_millis(1));
                continue;
            };
            let timeout_ms = (deadline - now).as_millis().clamp(1, i32::MAX as u128) as i32;
            let mut pfd = libc::pollfd {
                fd: guard.connection_fd().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: `pfd` is a single valid pollfd for the duration of the call.
            let ready = unsafe { libc::poll(&mut pfd, 1, timeout_ms) };
            if ready < 0 {
                let error = std::io::Error::last_os_error();
                drop(guard);
                if error.kind() == std::io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(Error::Io(error));
            }
            if ready == 0 {
                drop(guard);
                return Err(Error::Invalid("Wayland screen copy timed out".into()));
            }
            guard.read().map_err(|e| wayland_error("read", e))?;
        }
    }

    /// Copy the next compositor frame into the reusable shared-memory buffer.
    pub fn capture(&mut self) -> Result<Captured<'_>> {
        self.state.reset_frame();
        let frame = self.manager.capture_output(0, &self.output, &self.qh, ());
        if let Err(e) = self.wait_until(FRAME_WAIT, |state| state.buffer.is_some() || state.failed)
        {
            frame.destroy();
            return Err(e);
        }
        if self.state.failed {
            frame.destroy();
            return Err(Error::Invalid("Wayland screen copy failed".into()));
        }
        let Some((raw_format, width, height, stride)) = self.state.buffer else {
            frame.destroy();
            return Err(Error::Invalid(
                "Wayland screen capture returned no shared-memory buffer".into(),
            ));
        };
        if width == 0 || height == 0 || stride < width.saturating_mul(BYTES_PER_PIXEL as u32) {
            frame.destroy();
            return Err(Error::Invalid(
                "Wayland screen capture returned an invalid frame size".into(),
            ));
        }
        let Some(format) = PixelFormat::from_shm(raw_format) else {
            frame.destroy();
            return Err(Error::Invalid(format!(
                "Wayland screen capture format {raw_format:?} is unsupported"
            )));
        };
        let info = FrameInfo {
            width,
            height,
            stride,
            format,
        };
        if self.buffer.as_ref().map(|buffer| buffer.info) != Some(info) {
            self.buffer = Some(ShmBuffer::new(&self.shm, &self.qh, info)?);
        }
        frame.copy(&self.buffer.as_ref().expect("shared-memory buffer").buffer);
        if let Err(e) = self.wait_until(FRAME_WAIT, |state| state.ready || state.failed) {
            frame.destroy();
            return Err(e);
        }
        frame.destroy();
        if self.state.failed || !self.state.ready {
            return Err(Error::Invalid("Wayland screen copy failed".into()));
        }
        let buffer = self.buffer.as_ref().expect("shared-memory buffer");
        Ok(Captured {
            info,
            data: &buffer.map[..info.bytes()],
        })
    }

    /// Capture one frame and detach it from the reusable mapping. Used only
    /// once at stream startup so dimensions are known before spawning FFmpeg.
    pub fn capture_owned(&mut self) -> Result<OwnedFrame> {
        let frame = self.capture()?;
        Ok(OwnedFrame {
            info: frame.info,
            data: frame.data.to_vec(),
        })
    }

    /// Reconnect to a restored output and grab its first frame. A screencopy
    /// connection that observed a disabled output remains unusable, so callers
    /// wait for this fresh connection instead of keeping the old one.
    pub fn connect_and_capture(pid: u32) -> Result<(Self, OwnedFrame)> {
        let mut capture = Self::connect_for_pid(pid)?;
        let first = capture.capture_owned()?;
        Ok((capture, first))
    }
}

impl Drop for WaylandCapture {
    fn drop(&mut self) {
        self.buffer = None;
        self.manager.destroy();
        if self.output_version >= 3 {
            self.output.release();
        }
        let _ = self.conn.flush();
    }
}

/// Write one packed video frame to a Tokio child pipe. `wl_shm` may include
/// row padding; FFmpeg's rawvideo demuxer expects tightly packed rows.
pub async fn write_packed_async<W: tokio::io::AsyncWrite + Unpin>(
    sink: &mut W,
    info: FrameInfo,
    data: &[u8],
) -> io::Result<()> {
    let row = info.packed_row_bytes();
    let stride = info.stride as usize;
    if data.len() < info.bytes() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "short Wayland frame",
        ));
    }
    if stride < row {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Wayland frame stride is smaller than one row",
        ));
    }
    if stride == row {
        return sink.write_all(&data[..info.bytes()]).await;
    }
    for y in 0..info.height as usize {
        let start = y * stride;
        sink.write_all(&data[start..start + row]).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    #[test]
    fn common_wl_shm_formats_map_to_ffmpeg_pixel_formats() {
        assert_eq!(
            PixelFormat::from_shm(wl_shm::Format::Xrgb8888),
            Some(PixelFormat::Bgr0)
        );
        assert_eq!(
            PixelFormat::from_shm(wl_shm::Format::Argb8888),
            Some(PixelFormat::Bgra)
        );
        assert_eq!(PixelFormat::Bgr0.ffmpeg_name(), "bgr0");
        assert_eq!(PixelFormat::Bgra.ffmpeg_name(), "bgra");
    }

    #[tokio::test]
    async fn packed_writer_strips_shm_row_padding() {
        let info = FrameInfo {
            width: 2,
            height: 2,
            stride: 12,
            format: PixelFormat::Bgr0,
        };
        let source = [
            1, 2, 3, 4, 5, 6, 7, 8, 99, 99, 99, 99, 9, 10, 11, 12, 13, 14, 15, 16, 99, 99, 99, 99,
        ];
        let (mut writer, mut reader) = tokio::io::duplex(64);
        let expected = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16];
        let task = tokio::spawn(async move {
            write_packed_async(&mut writer, info, &source)
                .await
                .unwrap();
        });
        let mut out = Vec::new();
        reader.read_to_end(&mut out).await.unwrap();
        task.await.unwrap();
        assert_eq!(out, expected);
    }

    #[test]
    fn sway_view_selects_largest_visible_view_for_same_pid() {
        let tree = serde_json::json!({
            "type": "root",
            "nodes": [
                {
                    "type": "output",
                    "name": "HEADLESS-2",
                    "nodes": [{
                        "type": "workspace",
                        "output": "HEADLESS-2",
                        "floating_nodes": [{
                            "type": "con",
                            "id": 8,
                            "pid": 222,
                            "visible": true,
                            "shell": "xdg_shell",
                            "name": "PUBG Overlay",
                            "rect": { "width": 120, "height": 80 }
                        }]
                    }]
                },
                {
                    "type": "output",
                    "name": "HEADLESS-1",
                    "nodes": [{
                        "type": "workspace",
                        "output": "HEADLESS-1",
                        "floating_nodes": [{
                            "type": "con",
                            "id": 7,
                            "pid": 222,
                            "visible": true,
                            "shell": "xdg_shell",
                            "name": "PUBG Main",
                            "rect": { "width": 640, "height": 360 }
                        }]
                    }]
                }
            ]
        });
        assert_eq!(
            sway_view_in_tree(&tree, 222),
            SwayView::Found {
                output: "HEADLESS-1".into(),
                native: true,
                title: Some("PUBG Main".into()),
                class: None,
                instance: None
            }
        );
        assert_eq!(output_for_pid(&tree, 222).as_deref(), Some("HEADLESS-1"));
    }

    #[test]
    fn sway_tree_prefers_the_visible_view_output_for_pid() {
        let tree = serde_json::json!({
            "type": "root",
            "nodes": [
                {
                    "type": "output",
                    "name": "HEADLESS-1",
                    "nodes": [{
                        "type": "workspace",
                        "output": "HEADLESS-1",
                        "nodes": [{
                            "type": "con",
                            "pid": 222,
                            "visible": false,
                            "app_id": "weston-simple-shm"
                        }]
                    }]
                },
                {
                    "type": "output",
                    "name": "HEADLESS-2",
                    "nodes": [{
                        "type": "workspace",
                        "output": "HEADLESS-2",
                        "floating_nodes": [{
                            "type": "con",
                            "pid": 222,
                            "visible": true,
                            "app_id": "weston-simple-shm"
                        }]
                    }]
                }
            ]
        });
        assert_eq!(output_for_pid(&tree, 222).as_deref(), Some("HEADLESS-2"));
        assert_eq!(output_for_pid(&tree, 999), None);
    }

    #[test]
    fn sway_view_capture_ready_requires_a_mapped_native_view_or_no_x11() {
        let native = SwayView::Found {
            output: "HEADLESS-1".into(),
            native: true,
            title: Some("Minecraft".into()),
            class: None,
            instance: None,
        };
        let xwayland = SwayView::Found {
            output: "HEADLESS-1".into(),
            native: false,
            title: Some("PUBG".into()),
            class: Some("TslGame".into()),
            instance: Some("TslGame".into()),
        };
        assert!(native.capture_ready(false));
        assert!(native.capture_ready(true));
        assert!(!xwayland.capture_ready(true));
        assert!(xwayland.capture_ready(false));
        assert!(!SwayView::Missing.capture_ready(false));
        assert!(!SwayView::Missing.capture_ready(true));
        assert!(SwayView::Unavailable.capture_ready(false));
        assert!(!SwayView::Unavailable.capture_ready(true));
    }

    #[test]
    fn sway_view_distinguishes_xwayland_from_native_wayland() {
        let native = serde_json::json!({
            "type": "root",
            "nodes": [{
                "type": "workspace",
                "output": "HEADLESS-1",
                "nodes": [{
                    "type": "con",
                    "pid": 222,
                    "visible": true,
                    "shell": "xdg_shell",
                    "name": "Minecraft"
                }]
            }]
        });
        assert_eq!(
            sway_view_in_tree(&native, 222),
            SwayView::Found {
                output: "HEADLESS-1".into(),
                native: true,
                title: Some("Minecraft".into()),
                class: None,
                instance: None
            }
        );
        let xwayland = serde_json::json!({
            "type": "root",
            "nodes": [{
                "type": "workspace",
                "output": "HEADLESS-1",
                "nodes": [{
                    "type": "con",
                    "pid": 222,
                    "visible": true,
                    "shell": "xwayland",
                    "name": "PUBG XWayland",
                    "window_properties": {
                        "class": "TslGame",
                        "instance": "TslGame"
                    }
                }]
            }]
        });
        assert_eq!(
            sway_view_in_tree(&xwayland, 222),
            SwayView::Found {
                output: "HEADLESS-1".into(),
                native: false,
                title: Some("PUBG XWayland".into()),
                class: Some("TslGame".into()),
                instance: Some("TslGame".into())
            }
        );
        assert_eq!(sway_view_in_tree(&native, 999), SwayView::Missing);
    }

    #[test]
    fn output_selection_uses_the_preferred_name_and_falls_back_first() {
        let outputs = [
            OutputState {
                name: Some("HEADLESS-1".into()),
            },
            OutputState {
                name: Some("HEADLESS-2".into()),
            },
        ];
        assert_eq!(select_output_index(&outputs, Some("HEADLESS-2")), 1);
        assert_eq!(select_output_index(&outputs, Some("missing")), 0);
        assert_eq!(select_output_index(&outputs, None), 0);
    }

    #[tokio::test]
    async fn packed_writer_rejects_short_frames() {
        let info = FrameInfo {
            width: 2,
            height: 2,
            stride: 8,
            format: PixelFormat::Bgr0,
        };
        let (mut writer, _reader) = tokio::io::duplex(64);
        assert!(write_packed_async(&mut writer, info, &[0; 15])
            .await
            .is_err());
    }

    #[tokio::test]
    async fn packed_writer_rejects_a_stride_smaller_than_one_row() {
        // wl_shm rows are width * 4 bytes; a malformed stride below that
        // used to slice past the buffer on the last row and panic instead of
        // reporting invalid data.
        let info = FrameInfo {
            width: 4,
            height: 2,
            stride: 8,
            format: PixelFormat::Bgr0,
        };
        let data = vec![0u8; info.bytes()];
        let mut sink = Vec::new();
        let err = write_packed_async(&mut sink, info, &data)
            .await
            .expect_err("stride below one row must be refused");
        assert_eq!(err.kind(), std::io::ErrorKind::InvalidData);
        assert!(sink.is_empty());
    }

    #[test]
    fn view_fraction_in_output_uses_sway_logical_rects() {
        // 1280x720 mode at scale 2 is 640x360 logical at x=1600. A 480x270
        // window at global (1760, 90) covers (160, 90) inside that output.
        let fraction = view_fraction_in_output(
            (1760, 90, 480, 270),
            "HEADLESS-2",
            "HEADLESS-2",
            (1600, 0, 640, 360),
        )
        .expect("matching output and non-empty rects");
        assert!((fraction.0 - 0.25).abs() < 1e-9);
        assert!((fraction.1 - 0.25).abs() < 1e-9);
        assert!((fraction.2 - 0.75).abs() < 1e-9);
        assert!((fraction.3 - 0.75).abs() < 1e-9);
        assert!(view_fraction_in_output(
            (1760, 90, 480, 270),
            "HEADLESS-2",
            "HEADLESS-1",
            (0, 0, 1600, 900),
        )
        .is_none());
        assert!(view_fraction_in_output(
            (0, 0, 0, 270),
            "HEADLESS-2",
            "HEADLESS-2",
            (1600, 0, 640, 360),
        )
        .is_none());
        assert!(view_fraction_in_output(
            (1760, 90, 480, 270),
            "HEADLESS-2",
            "HEADLESS-2",
            (1600, 0, 0, 360),
        )
        .is_none());
    }

    #[test]
    fn buffer_fraction_follows_sway_output_transform() {
        // Logical fractions for a 480x270 view at logical (160, 90): the output
        // is 720x1280 logical for a 1280x720 mode rotated 90/270, and 1280x720
        // for 180. Expected buffer rects match the measured wlr-screencopy
        // window bounding boxes (1280x720 frame, 1 px padding included).
        let rot = (160.0 / 720.0, 90.0 / 1280.0, 480.0 / 720.0, 270.0 / 1280.0);
        let f90 = buffer_fraction(rot, "90").expect("90");
        assert!((f90.0 * 1280.0 - 920.0).abs() < 1e-9);
        assert!((f90.1 * 720.0 - 160.0).abs() < 1e-9);
        assert!((f90.2 * 1280.0 - 270.0).abs() < 1e-9);
        assert!((f90.3 * 720.0 - 480.0).abs() < 1e-9);
        let f270 = buffer_fraction(rot, "270").expect("270");
        assert!((f270.0 * 1280.0 - 90.0).abs() < 1e-9);
        assert!((f270.1 * 720.0 - 80.0).abs() < 1e-9);
        assert!((f270.2 * 1280.0 - 270.0).abs() < 1e-9);
        assert!((f270.3 * 720.0 - 480.0).abs() < 1e-9);
        let n180 = (160.0 / 1280.0, 90.0 / 720.0, 480.0 / 1280.0, 270.0 / 720.0);
        let f180 = buffer_fraction(n180, "180").expect("180");
        assert!((f180.0 * 1280.0 - 640.0).abs() < 1e-9);
        assert!((f180.1 * 720.0 - 360.0).abs() < 1e-9);
        assert!((f180.2 * 1280.0 - 480.0).abs() < 1e-9);
        assert!((f180.3 * 720.0 - 270.0).abs() < 1e-9);
        assert_eq!(buffer_fraction(n180, "normal"), Some(n180));
        // Flipped transforms first mirror vertically, then rotate; expected
        // rects match measured wlr-screencopy window bounding boxes.
        let ff0 = buffer_fraction(n180, "flipped").expect("flipped");
        assert!((ff0.0 * 1280.0 - 640.0).abs() < 1e-9);
        assert!((ff0.1 * 720.0 - 90.0).abs() < 1e-9);
        assert!((ff0.2 * 1280.0 - 480.0).abs() < 1e-9);
        assert!((ff0.3 * 720.0 - 270.0).abs() < 1e-9);
        let ff90 = buffer_fraction(rot, "flipped-90").expect("flipped-90");
        assert!((ff90.0 * 1280.0 - 920.0).abs() < 1e-9);
        assert!((ff90.1 * 720.0 - 80.0).abs() < 1e-9);
        assert!((ff90.2 * 1280.0 - 270.0).abs() < 1e-9);
        assert!((ff90.3 * 720.0 - 480.0).abs() < 1e-9);
        let ff180 = buffer_fraction(n180, "flipped-180").expect("flipped-180");
        assert!((ff180.0 * 1280.0 - 160.0).abs() < 1e-9);
        assert!((ff180.1 * 720.0 - 360.0).abs() < 1e-9);
        assert!((ff180.2 * 1280.0 - 480.0).abs() < 1e-9);
        assert!((ff180.3 * 720.0 - 270.0).abs() < 1e-9);
        let ff270 = buffer_fraction(rot, "flipped-270").expect("flipped-270");
        assert!((ff270.0 * 1280.0 - 90.0).abs() < 1e-9);
        assert!((ff270.1 * 720.0 - 160.0).abs() < 1e-9);
        assert!((ff270.2 * 1280.0 - 270.0).abs() < 1e-9);
        assert!((ff270.3 * 720.0 - 480.0).abs() < 1e-9);
        assert_eq!(transform_orientation("normal"), Some((0, false)));
        assert_eq!(transform_orientation("90"), Some((90, false)));
        assert_eq!(transform_orientation("180"), Some((180, false)));
        assert_eq!(transform_orientation("270"), Some((270, false)));
        assert_eq!(transform_orientation("flipped"), Some((0, true)));
        assert_eq!(transform_orientation("flipped-90"), Some((90, true)));
        assert_eq!(transform_orientation("flipped-180"), Some((180, true)));
        assert_eq!(transform_orientation("flipped-270"), Some((270, true)));
        assert_eq!(transform_orientation("mirrored"), None);
    }

    #[test]
    fn sway_view_layout_keeps_rect_and_output() {
        let tree = serde_json::json!({
            "type": "root",
            "nodes": [{
                "type": "workspace",
                "output": "HEADLESS-2",
                "nodes": [{
                    "type": "con",
                    "pid": 222,
                    "visible": true,
                    "shell": "xdg_shell",
                    "name": "PUBG ROI",
                    "rect": {"x": 1760, "y": 90, "width": 480, "height": 270}
                }]
            }]
        });
        assert_eq!(
            sway_view_layout_in_tree(&tree, 222),
            Some(("HEADLESS-2".to_string(), (1760, 90, 480, 270)))
        );
        assert_eq!(sway_view_layout_in_tree(&tree, 999), None);
    }
}
