//! Minimal wlr-screencopy client for sway/wlroots Wayland sessions.
//!
//! The launcher only reads compositor-provided frames. It does not inject into
//! or open the game process, so the same non-invasive boundary as X11grab is
//! preserved on native Wayland outputs.
use crate::error::{Error, Result};
use memmap2::MmapMut;
use std::{
    fs::{File, OpenOptions},
    io,
    os::fd::{AsFd, AsRawFd},
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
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
struct State {
    buffer: Option<(wl_shm::Format, u32, u32, u32)>,
    ready: bool,
    failed: bool,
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

delegate_noop!(State: ignore ZwlrScreencopyManagerV1);
delegate_noop!(State: ignore wl_output::WlOutput);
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
    state: State,
    buffer: Option<ShmBuffer>,
}

fn wayland_error(context: &str, error: impl std::fmt::Display) -> Error {
    Error::Invalid(format!("Wayland screen capture {context}: {error}"))
}

impl WaylandCapture {
    /// Connect to the current WAYLAND_DISPLAY and bind wlr-screencopy.
    /// Returns an error instead of hanging when the compositor does not
    /// advertise that protocol.
    pub fn connect() -> Result<Self> {
        let conn = Connection::connect_to_env().map_err(|e| wayland_error("unavailable", e))?;
        let (globals, queue) =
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
        let output = globals
            .bind::<wl_output::WlOutput, _, _>(&qh, 1..=1, ())
            .map_err(|_| Error::Invalid("Wayland compositor has no output".into()))?;
        Ok(Self {
            conn,
            queue,
            qh,
            shm,
            manager,
            output,
            state: State::default(),
            buffer: None,
        })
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
        self.state = State::default();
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
}

impl Drop for WaylandCapture {
    fn drop(&mut self) {
        self.buffer = None;
        self.manager.destroy();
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
}
