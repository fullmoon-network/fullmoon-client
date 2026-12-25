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
}

pub fn markers(end: Instant, duration: f64) -> Vec<Marker> {
    TRACK.lock().unwrap().markers(end, duration)
}
pub fn reset() {
    *TRACK.lock().unwrap() = Timeline::default();
}
pub fn notify(saved: bool) {
    let mut track = TRACK.lock().unwrap();
    if saved {
        track.pending = None;
        track.last = Some(Instant::now());
    }
    if let Some((socket, peer)) = &track.reply {
        let _ = socket.try_send_to(if saved { b"saved" } else { b"failed" }, *peer);
    }
}

pub fn bind(cmd: &mut tokio::process::Command) -> std::io::Result<(UdpSocket, String)> {
    let socket = std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    socket.set_nonblocking(true)?;
    let key = uuid::Uuid::new_v4().simple().to_string();
    cmd.env(
        "FULLMOON_CLIP_CHANNEL",
        format!("{}:{key}", socket.local_addr()?.port()),
    );
    Ok((UdpSocket::from_std(socket)?, key))
}
pub async fn listen(app: AppHandle, (socket, key): (UdpSocket, String)) {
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
                if !clips::load_settings().await.automatic {continue;}
                match clips::save_clip().await {
                    Ok(clip)=>{let _=app.emit("clips://saved",clip);}
                    Err(_)=>{let _=app.emit("clips://error",serde_json::json!({"message":"capture"}));}
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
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
}
