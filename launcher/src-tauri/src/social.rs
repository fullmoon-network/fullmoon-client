//! Only the fixed, first-party endpoint can receive a token. Never hand it back
//! to the webview, forward it on redirect, or include server errors in a toast.
use crate::{
    clips,
    editor::{self, Codec, Edit},
    error::{Error, Result},
    model::Marker,
};
use reqwest::{
    multipart::{Form, Part},
    Body, Client,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::io::AsyncReadExt;

const ENDPOINT: &str = "https://fullmoon.ink/api/clips";
fn valid(token: &str) -> bool {
    token.len() == 47
        && token.starts_with("fmc_")
        && token
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}
fn invalid(reason: &str) -> Error {
    Error::Invalid(reason.into())
}
async fn credential(change: Option<String>) -> Result<Option<String>> {
    tokio::task::spawn_blocking(move || {
        let entry = keyring::Entry::new("dev.fullmoon.launcher.clips", "upload")
            .map_err(|_| invalid("vault"))?;
        let value = match change {
            Some(s) if s.is_empty() => entry.delete_credential().map(|_| None),
            Some(s) if valid(&s) => entry.set_password(&s).map(|_| Some(s)),
            Some(_) => return Err(invalid("token")),
            None => entry.get_password().map(Some),
        };
        match value {
            Ok(token) => Ok(token),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err(invalid("vault")),
        }
    })
    .await
    .map_err(|_| invalid("vault"))?
}
#[tauri::command]
pub async fn clips_connection(token: Option<String>) -> Result<bool> {
    Ok(credential(token).await?.is_some())
}

#[derive(Deserialize)]
pub struct Publication {
    edit: Edit,
    server: String,
    world: String,
    title: String,
}
impl Publication {
    fn metadata(&self, duration: f64, events: Vec<Marker>) -> Result<Value> {
        let server = self.server.trim();
        let world = self.world.trim();
        let title = self.title.trim();
        if !(1..=40).contains(&server.encode_utf16().count())
            || !(1..=60).contains(&world.encode_utf16().count())
            || title.encode_utf16().count() > 80
            || !(0.0..=600.).contains(&duration)
            || duration == 0.
            || events.len() > 50
            || events
                .iter()
                .any(|m| m.kind.trim().is_empty() || !(0.0..=duration + 0.5).contains(&m.offset_s))
        {
            return Err(invalid("metadata"));
        }
        Ok(
            json!({"game":"minecraft","server":server,"world":world,"title":title,"durationS":duration,"events":events}),
        )
    }
}
struct Derived(PathBuf);
impl Drop for Derived {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

// One active transfer. Dropping its future also drops the encoder child and
// derived files. A late cancellation must not interrupt the next job.
struct Transfer {
    job: String,
    master: String,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}
static ACTIVE: std::sync::Mutex<Option<Transfer>> = std::sync::Mutex::new(None);
struct Lease;
impl Drop for Lease {
    fn drop(&mut self) {
        *ACTIVE.lock().unwrap() = None;
    }
}
pub fn protected(id: &str) -> bool {
    ACTIVE
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|t| t.master == id)
}
#[tauri::command]
pub fn clips_cancel(job: String) {
    if let Some(tx) = ACTIVE
        .lock()
        .unwrap()
        .as_mut()
        .filter(|t| t.job == job)
        .and_then(|t| t.stop.take())
    {
        let _ = tx.send(());
    }
}
async fn cancellable(
    job: String,
    master: String,
    task: impl std::future::Future<Output = Result<String>>,
) -> Result<String> {
    let (stop, cancelled) = tokio::sync::oneshot::channel();
    {
        let mut slot = ACTIVE.lock().unwrap();
        if slot.is_some() {
            return Err(invalid("busy"));
        }
        *slot = Some(Transfer {
            job,
            master,
            stop: Some(stop),
        });
    }
    let _lease = Lease;
    tokio::select! {
        biased;
        result = task => result,
        _ = cancelled => Err(invalid("cancelled")),
    }
}
#[tauri::command]
pub async fn clips_publish(
    job: String,
    publication: Publication,
    progress: tauri::ipc::Channel<u8>,
) -> Result<String> {
    cancellable(job, publication.edit.id.clone(), async move {
        let _ = progress.send(0);
        publish(
            publication,
            ENDPOINT,
            || credential(None),
            move |n| {
                let _ = progress.send(n);
            },
        )
        .await
    })
    .await
}
async fn publish<F: std::future::Future<Output = Result<Option<String>>>>(
    mut publication: Publication,
    endpoint: &str,
    read_token: impl Fn() -> F,
    progress: impl Fn(u8) + Send + Sync + 'static,
) -> Result<String> {
    publication.metadata(1., vec![])?;
    publication.edit.codec = Codec::H264;
    let token = read_token().await?.ok_or_else(|| invalid("token"))?;
    let (clip, output) = editor::render(&publication.edit)
        .await
        .map_err(|_| invalid("encode"))?;
    let video = Derived(output);
    let settings = clips::load_settings().await;
    let duration = clips::probe_duration(&settings, &video.0)
        .await
        .ok_or_else(|| invalid("encode"))?;
    let meta = publication.metadata(duration, publication.edit.events(&clip))?;
    // Never send the master's thumbnail: it might show a trimmed-out frame.
    let thumb = clips::make_thumbnail(
        &settings,
        &video.0,
        &format!("post-{}", uuid::Uuid::new_v4()),
        Some(duration),
    )
    .await
    .map(Derived);
    if read_token().await?.as_deref() != Some(&token) {
        return Err(invalid("token"));
    }
    send(
        endpoint,
        &token,
        meta,
        &video.0,
        thumb.as_ref().map(|t| t.0.as_path()),
        progress,
    )
    .await
}

async fn send(
    endpoint: &str,
    token: &str,
    meta: Value,
    video: &Path,
    thumb: Option<&Path>,
    progress: impl Fn(u8) + Send + Sync + 'static,
) -> Result<String> {
    let file = tokio::fs::File::open(video).await?;
    let total = file.metadata().await?.len();
    if total == 0 || total > 300 * 1024 * 1024 {
        return Err(invalid("limit"));
    }
    let stream = futures::stream::try_unfold(
        (file, 0u64, progress),
        move |(mut file, done, notify)| async move {
            let mut buf = vec![0; 128 * 1024];
            let n = file.read(&mut buf).await?;
            if n == 0 {
                return Ok::<_, std::io::Error>(None);
            }
            buf.truncate(n);
            let sent = done + n as u64;
            if done * 100 / total != sent * 100 / total {
                notify((sent * 100 / total).min(99) as u8);
            }
            Ok(Some((buf, (file, sent, notify))))
        },
    );
    let file = Part::stream_with_length(Body::wrap_stream(stream), total)
        .file_name("clip.mp4")
        .mime_str("video/mp4")?;
    let mut form = Form::new()
        .text("meta", meta.to_string())
        .part("file", file);
    if let Some(path) = thumb {
        if tokio::fs::metadata(path).await?.len() <= 5 * 1024 * 1024 {
            let image = Part::bytes(tokio::fs::read(path).await?)
                .file_name("cover.jpg")
                .mime_str("image/jpeg")?;
            form = form.part("thumbnail", image);
        }
    }
    let client = Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600))
        .build()?;
    let response = client
        .post(endpoint)
        .bearer_auth(token)
        .multipart(form)
        .send()
        .await
        .map_err(|_| invalid("network"))?;
    match response.status().as_u16() {
        201 => (),
        401 => return Err(invalid("token")),
        413 => return Err(invalid("limit")),
        400 | 415 => return Err(invalid("metadata")),
        _ => return Err(invalid("network")),
    }
    let body = response
        .json::<Value>()
        .await
        .map_err(|_| invalid("network"))?;
    let id = body["clip"]["id"]
        .as_str()
        .filter(|s| {
            s.starts_with("clp_") && s.len() == 20 && s[4..].bytes().all(|b| b.is_ascii_hexdigit())
        })
        .ok_or_else(|| invalid("network"))?;
    Ok(format!("https://fullmoon.ink/clips/{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn token_shape() {
        assert!(valid(&format!("fmc_{}", "a".repeat(43))));
        assert!(!valid("fmc_bad"));
    }
    #[test]
    fn minecraft_v2() {
        let mut p:Publication=serde_json::from_value(json!({"edit":{"id":"x","start":0,"end":3,"cap":300,"codec":"h264"},"server":" test ","world":"wild","title":"  "})).unwrap();
        let m = Marker {
            kind: "kill".into(),
            offset_s: 3.5,
        };
        assert_eq!(
            p.metadata(3., vec![m.clone()]).unwrap(),
            json!({"game":"minecraft","server":"test","world":"wild","title":"","durationS":3.,"events":[{"kind":"kill","offsetS":3.5}]})
        );
        for n in [0., f64::NAN, 601.] {
            assert!(p.metadata(n, vec![]).is_err());
        }
        assert!(p.metadata(2.99, vec![m.clone()]).is_err());
        assert!(p.metadata(3., vec![m; 51]).is_err());
        assert!(p
            .metadata(
                3.,
                vec![Marker {
                    kind: " ".into(),
                    offset_s: 0.
                }]
            )
            .is_err());
        p.title = "🌙".repeat(41);
        assert!(p.metadata(3., vec![]).is_err());
        p.title.clear();
        p.world = " ".into();
        assert!(p.metadata(3., vec![]).is_err());
        p.world = "x".into();
        p.server = "x".repeat(41);
        assert!(p.metadata(3., vec![]).is_err());
    }
    #[tokio::test]
    async fn cancel_only_matching_transfer() {
        let result = cancellable("new".into(), "master".into(), async {
            assert!(protected("master"));
            clips_cancel("old".into());
            assert!(ACTIVE.lock().unwrap().as_ref().unwrap().stop.is_some());
            clips_cancel("new".into());
            std::future::pending().await
        })
        .await;
        assert_eq!(result.unwrap_err().to_string(), "cancelled");
        assert!(!protected("master"));
    }
    #[tokio::test]
    #[ignore = "runs with an isolated master and local v2 validation server"]
    async fn real_multipart() {
        let port: u16 = std::env::var("CLIP_TEST_PORT").unwrap().parse().unwrap();
        let request = std::env::var("CLIP_TEST_REQUEST").ok();
        let id = std::env::var("CLIP_ID").unwrap();
        let (_, path) = editor::master(&id).await.unwrap();
        let original = std::fs::read(&path).unwrap();
        let endpoint = format!("http://127.0.0.1:{port}/api/clips");
        for (expected, cap) in [
            ("token", 300),
            ("limit", 300),
            ("network", 25),
            ("success", 25),
        ] {
            let publication: Publication = match &request {
                Some(s) => serde_json::from_str(s).unwrap(),
                None => Publication {
                    edit: Edit {
                        id: id.clone(),
                        start: 1.,
                        end: 4.,
                        cap,
                        codec: Codec::H264,
                    },
                    server: "Singleplayer".into(),
                    world: "Overworld".into(),
                    title: String::new(),
                },
            };
            assert_eq!(publication.edit.id, id);
            let result = cancellable(
                "integration".into(),
                id.clone(),
                publish(
                    publication,
                    &endpoint,
                    || async { Ok(Some(format!("fmc_{}", "a".repeat(43)))) },
                    |n| println!("upload {n}"),
                ),
            )
            .await;
            assert_eq!(original, std::fs::read(&path).unwrap());
            println!("result {}", serde_json::to_string(&result).unwrap());
            if request.is_some() {
                break;
            }
            if expected == "success" {
                assert_eq!(
                    result.unwrap(),
                    "https://fullmoon.ink/clips/clp_0123456789abcdef"
                );
            } else {
                assert_eq!(result.unwrap_err().to_string(), expected);
            }
        }
    }
}
