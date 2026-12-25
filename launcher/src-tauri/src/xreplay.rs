//! XComposite needs pixmap import, absent on software EGL. Capture only the
//! launched JVM's X11 window instead. Store closed one-second GOPs in RAM.
use crate::{
    clips,
    error::{Error, Result},
    paths, performance,
};
use std::{
    collections::VecDeque, os::unix::fs::DirBuilderExt, path::PathBuf, process::Stdio, sync::Arc,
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

pub async fn record(pid: u32) -> Result<()> {
    let id = loop {
        if let Ok(Some(id)) = tokio::task::spawn_blocking(move || window(pid)).await {
            break id;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    };
    let display = std::env::var("DISPLAY").map_err(|_| Error::Invalid("X11 required".into()))?;
    let dir = PathBuf::from("/dev/shm").join(format!("fullmoon-{}", uuid::Uuid::new_v4()));
    std::fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let scratch = Scratch(dir);
    let exe = clips::tool_for(&clips::load_settings().await, "ffmpeg");
    let mut child = performance::background(&exe)
        .current_dir(&scratch.0)
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "x11grab",
            "-framerate",
            "30",
            "-window_id",
            &id.to_string(),
            "-i",
            &display,
            "-filter_threads",
            "1",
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
        ])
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
