//! Per-game loopback capability. Receipt uses the launcher's monotonic clock,
//! not a timestamp supplied by the server, the mod or the wall clock.
use crate::{clips, model::Marker, recorder};
use std::{
    collections::VecDeque,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};
use tokio::net::UdpSocket;

const KINDS: &[&str] = &[
    "death",
    "kill",
    "clutch",
    "advancement",
    "casino",
    "boss",
    "rare_drop",
    "highlight",
];
#[derive(Default)]
struct Timeline {
    events: VecDeque<(Instant, String)>,
    last: Option<Instant>,
    pending: Option<Instant>,
    reply: Option<(Arc<UdpSocket>, SocketAddr)>,
}
static TRACK: std::sync::LazyLock<Mutex<Timeline>> = std::sync::LazyLock::new(Default::default);
impl Timeline {
    fn push(&mut self, now: Instant, kind: &str) -> bool {
        if !KINDS.contains(&kind)
            || self
                .events
                .iter()
                .rev()
                .any(|(at, k)| k == kind && now.duration_since(*at) < Duration::from_secs(2))
        {
            return false;
        }
        if self.events.len() == 50 {
            self.events.pop_front();
        }
        self.events.push_back((now, kind.into()));
        if self.pending.is_some()
            || self
                .last
                .is_some_and(|at| now.duration_since(at) < Duration::from_secs(15))
        {
            return false;
        }
        self.pending = Some(now);
        true
    }
    fn markers(&self, end: Instant, duration: f64) -> Vec<Marker> {
        self.events
            .iter()
            .filter_map(|(at, kind)| {
                let age = end.checked_duration_since(*at)?.as_secs_f64();
                (age <= duration).then(|| Marker {
                    kind: kind.clone(),
                    offset_s: duration - age,
                })
            })
            .collect()
    }

    /// A save only supersedes the automatic save for events its captured
    /// frames actually reach. A clip that started before a burst cannot
    /// acknowledge that burst.
    fn finish(&mut self, saved: bool, end: Instant) {
        if saved {
            if self.pending.is_some_and(|at| at <= end) {
                self.pending = None;
            }
            self.last = Some(Instant::now());
        }
    }
}

pub fn markers(end: Instant, duration: f64) -> Vec<Marker> {
    TRACK.lock().unwrap().markers(end, duration)
}
pub fn reset() {
    *TRACK.lock().unwrap() = Timeline::default();
}
pub fn notify(saved: bool, end: Instant) {
    let mut track = TRACK.lock().unwrap();
    track.finish(saved, end);
    if let Some((socket, peer)) = &track.reply {
        let _ = socket.try_send_to(if saved { b"saved" } else { b"failed" }, *peer);
    }
}

fn open() -> std::io::Result<(std::net::UdpSocket, String)> {
    let socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    socket.set_nonblocking(true)?;
    let key = uuid::Uuid::new_v4().simple().to_string();
    Ok((socket, key))
}

pub fn bind(cmd: &mut tokio::process::Command) -> std::io::Result<(UdpSocket, String)> {
    let (socket, key) = open()?;
    cmd.env(
        "FULLMOON_CLIP_CHANNEL",
        format!("{}:{key}", socket.local_addr()?.port()),
    );
    Ok((UdpSocket::from_std(socket)?, key))
}

/// What the listener decided about a coalesced event. The app turns these
/// into window events; the real-capture test observes them directly.
pub enum Outcome {
    Saved(crate::model::Clip),
    Failed,
}

pub async fn listen(app: AppHandle, channel: (UdpSocket, String)) {
    listen_with(channel, move |outcome| match outcome {
        Outcome::Saved(clip) => {
            let _ = app.emit("clips://saved", clip);
        }
        Outcome::Failed => {
            let _ = app.emit("clips://error", serde_json::json!({"message":"failed"}));
        }
    })
    .await;
}

pub async fn listen_with<F: Fn(Outcome) + Send + 'static>(channel: (UdpSocket, String), on: F) {
    let (socket, key) = channel;
    let socket = Arc::new(socket);
    let prefix = format!("{key}:");
    let mut buf = [0; 80];
    let mut due = None;
    loop {
        let deadline = due.unwrap_or_else(Instant::now) + Duration::from_secs(3);
        tokio::select! {
            packet=socket.recv_from(&mut buf)=>{
                let Ok((len,peer))=packet else{break};
                let Some(kind)=std::str::from_utf8(&buf[..len]).ok().and_then(|s|s.strip_prefix(&prefix)) else{continue};
                if !peer.ip().is_loopback(){continue;}
                TRACK.lock().unwrap().reply=Some((socket.clone(),peer));
                if recorder::state()!=2{continue;}
                let now=Instant::now();
                if TRACK.lock().unwrap().push(now,kind){due=Some(now);}
            }
            _=tokio::time::sleep_until(deadline.into()),if due.is_some()=>{
                let expected=due.take();
                if TRACK.lock().unwrap().pending.take()!=expected || recorder::state()!=2{continue;}
                let Some(event_at)=expected else {continue;};
                if !clips::load_settings().await.automatic {continue;}
                match clips::save_clip_for_event(event_at).await {
                    Ok(Some(clip))=>on(Outcome::Saved(clip)),
                    Ok(None)=>{},
                    Err(_)=>on(Outcome::Failed),
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_save_only_supersedes_pending_events_it_actually_covered() {
        let mut track = Timeline::default();
        let event = Instant::now();
        assert!(track.push(event, "kill"));

        track.finish(true, event - Duration::from_millis(50));
        assert_eq!(
            track.pending,
            Some(event),
            "a clip that started before the event cannot suppress its save"
        );
        assert!(track.last.is_some());

        track.finish(true, event + Duration::from_secs(3));
        assert_eq!(track.pending, None);

        track.pending = Some(event);
        track.finish(false, event + Duration::from_secs(4));
        assert!(
            track.pending.is_some(),
            "a failed save leaves the pending event intact"
        );
    }

    #[test]
    fn coalesces_and_rebases_without_wall_clock() {
        let mut t = Timeline::default();
        let now = Instant::now();
        assert!(!t.push(now, "forged"));
        assert!(t.push(now, "kill"));
        assert!(!t.push(now, "kill"));
        assert!(!t.push(now + Duration::from_secs(1), "clutch"));
        let items = t.markers(now + Duration::from_secs(3), 7.0);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].offset_s, 4.0);
        assert!(t.markers(now + Duration::from_secs(45), 30.0).is_empty());
        t.pending = None;
        t.last = Some(now);
        assert!(!t.push(now + Duration::from_secs(10), "boss"));
    }

    #[tokio::test]
    #[ignore = "needs a live Minecraft client launched with the channel env, a live capture window and DISPLAY"]
    async fn real_event_roundtrip() {
        let dir = std::path::PathBuf::from(std::env::var("BRIDGE_DIR").expect("BRIDGE_DIR"));
        let (raw, key) = open().expect("bind loopback channel");
        let port = raw.local_addr().unwrap().port();
        tokio::fs::write(dir.join("channel.txt"), format!("{port}:{key}"))
            .await
            .unwrap();
        eprintln!("[bridge] listening on 127.0.0.1:{port}");
        let mut pid = 0_u32;
        for _ in 0..1200 {
            if let Ok(text) = tokio::fs::read_to_string(dir.join("game.pid")).await {
                if let Ok(parsed) = text.trim().parse::<u32>() {
                    pid = parsed;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        assert!(pid != 0, "the harness never wrote game.pid");
        recorder::started(pid);
        let mut state = recorder::state();
        for _ in 0..240 {
            state = recorder::state();
            if state == 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        assert_eq!(state, 2, "Linux capture never reached the recording state");
        eprintln!("[bridge] capture active for game pid {pid}");
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let listener = tokio::spawn(listen_with(
            (UdpSocket::from_std(raw).unwrap(), key),
            move |outcome| {
                let _ = tx.send(match outcome {
                    Outcome::Saved(clip) => format!("saved {} {} {:?}", clip.id, clip.path, clip.events),
                    Outcome::Failed => "failed".into(),
                });
            },
        ));
        let got = tokio::time::timeout(Duration::from_secs(300), rx.recv())
            .await
            .expect("no launcher acknowledgement within 300s")
            .unwrap();
        eprintln!("[bridge] outcome {got}");
        recorder::finished().await;
        listener.abort();
        assert!(got.starts_with("saved "), "launcher did not confirm a save: {got}");
        let expected = std::env::var("BRIDGE_EXPECT_KIND").unwrap_or_else(|_| "boss".into());
        assert!(
            got.contains(&format!("kind: \"{expected}\"")),
            "the event should land as a {expected} marker: {got}"
        );
    }

    #[tokio::test]
    #[ignore = "requires FFmpeg and an isolated FULLMOON_DATA_ROOT"]
    async fn real_automatic_extraction_honors_toggle_and_never_fails_the_saved_master() {
        assert!(std::env::var("FULLMOON_DATA_ROOT").is_ok());
        let dir = crate::paths::clips_dir(); tokio::fs::create_dir_all(&dir).await.unwrap();
        let fixture = dir.join("auto-fixture.mp4");
        assert!(tokio::process::Command::new("ffmpeg").args([
            "-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=160x90:rate=10",
            "-t", "20", "-an", "-c:v", "libx264", "-threads", "1",
        ]).arg(&fixture).status().await.unwrap().success());
        let original = tokio::fs::read(&fixture).await.unwrap();
        let mut settings = crate::model::ClipSettings::default();
        let end = Instant::now(); reset(); TRACK.lock().unwrap().push(end - Duration::from_secs(5), "kill");
        for (id, enabled) in [("auto-off", false), ("auto-on", true)] {
            settings.auto_trim_events = enabled;
            let path = dir.join(format!("{id}.mp4")); tokio::fs::copy(&fixture, &path).await.unwrap();
            let master = clips::register(&settings, id.into(), path.clone(), Some(end), vec![], None).await.unwrap();
            assert_eq!(master.events.len(), 1);
            tokio::time::timeout(Duration::from_secs(20), async {
                while crate::clip_storage::protected(&dir, id).await.unwrap() {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }).await.unwrap();
            let extracted: Vec<_> = clips::load_index().await.into_iter().filter(|c| c.source_clip_id.as_deref() == Some(id)).collect();
            assert_eq!(extracted.len(), usize::from(enabled));
            if enabled { assert!((extracted[0].duration_sec.unwrap() - 13.).abs() < 0.15); }
            assert_eq!(tokio::fs::read(path).await.unwrap(), original);
        }
        #[cfg(unix)] {
            use std::os::unix::fs::PermissionsExt;
            let bad = dir.join("broken-auto-ffmpeg"); tokio::fs::write(&bad, b"#!/bin/sh\nexit 9\n").await.unwrap();
            std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o700)).unwrap();
            settings.auto_trim_events = true; settings.ffmpeg_path = Some(bad.to_string_lossy().into_owned());
            let path = dir.join("auto-failed.mp4"); tokio::fs::copy(&fixture, &path).await.unwrap();
            let master = clips::register(&settings, "auto-failed".into(), path.clone(), Some(end), vec![], None).await.expect("a failed encoder must not fail capture saving");
            tokio::time::timeout(Duration::from_secs(20), async {
                while crate::clip_storage::protected(&dir, &master.id).await.unwrap() { tokio::time::sleep(Duration::from_millis(20)).await; }
            }).await.unwrap();
            assert_eq!(tokio::fs::read(path).await.unwrap(), original);
            assert!(clips::find_clip(&master.id).await.is_ok());
            assert!(!clips::load_index().await.iter().any(|c| c.source_clip_id.as_deref() == Some("auto-failed")));
        }
        reset();
    }

}
