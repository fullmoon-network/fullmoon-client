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

/// Publication failures cross into the webview. Keep the stable protocol
/// codes the upload queue maps; log any raw I/O or transport detail natively
/// and collapse it to `network`.
fn publish_ui_error(e: Error) -> Error {
    let raw = e.to_string();
    let stable = raw == "rate"
        || raw.strip_prefix("rate:").is_some_and(|wait| {
            !wait.is_empty() && wait.bytes().all(|b| b.is_ascii_digit())
        })
        || matches!(
            raw.as_str(),
            "token"
                | "vault"
                | "limit"
                | "metadata"
                | "encode"
                | "network"
                | "unavailable"
                | "interrupted"
                | "busy"
                | "cancelled"
        );
    if stable {
        invalid(&raw)
    } else {
        eprintln!("[clips] publish failed: {raw}");
        invalid("network")
    }
}
const VAULT_SERVICE: &str = "dev.fullmoon.launcher.clips";
const VAULT_ACCOUNT: &str = "upload";

/// Read, replace, or clear one OS-vault entry. Validation stays outside the
/// blocking keyring call so a bad token never reaches the OS service.
async fn credential_in(
    service: &str,
    account: &str,
    change: Option<String>,
) -> Result<Option<String>> {
    let change = match change {
        Some(s) if s.is_empty() => Some(String::new()),
        Some(s) if valid(&s) => Some(s),
        Some(_) => return Err(invalid("token")),
        None => None,
    };
    let service = service.to_owned();
    let account = account.to_owned();
    tokio::task::spawn_blocking(move || {
        let entry = keyring::Entry::new(&service, &account).map_err(|_| invalid("vault"))?;
        let value = match change {
            Some(s) if s.is_empty() => entry.delete_credential().map(|_| None),
            Some(s) => entry.set_password(&s).map(|_| Some(s)),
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
async fn credential(change: Option<String>) -> Result<Option<String>> {
    credential_in(VAULT_SERVICE, VAULT_ACCOUNT, change).await
}
#[tauri::command]
pub async fn clips_connection(token: Option<String>) -> Result<bool> {
    Ok(credential(token).await?.is_some())
}

fn minecraft_game() -> String {
    "minecraft".into()
}

/// A publication as the UI sends it. The `game` discriminator picks the v2
/// metadata shape; older payloads without it stay Minecraft.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Publication {
    edit: Edit,
    #[serde(default = "minecraft_game")]
    game: String,
    // Minecraft
    #[serde(default)]
    server: String,
    #[serde(default)]
    world: String,
    // PUBG
    #[serde(default)]
    map: String,
    #[serde(default)]
    game_mode: String,
    #[serde(default)]
    clip_start_utc: Option<String>,
    #[serde(default)]
    match_id: Option<String>,
    #[serde(default)]
    title: String,
}
impl Publication {
    fn metadata(&self, duration: f64, events: Vec<Marker>) -> Result<Value> {
        let title = self.title.trim();
        let game = self.game.trim();
        if title.encode_utf16().count() > 80
            || !(0.0..=600.).contains(&duration)
            || duration == 0.
            || events.len() > 50
            || events
                .iter()
                .any(|m| m.kind.trim().is_empty() || !(0.0..=duration + 0.5).contains(&m.offset_s))
        {
            return Err(invalid("metadata"));
        }
        match game {
            "minecraft" => {
                let server = self.server.trim();
                let world = self.world.trim();
                if !(1..=40).contains(&server.encode_utf16().count())
                    || !(1..=60).contains(&world.encode_utf16().count())
                {
                    return Err(invalid("metadata"));
                }
                Ok(json!({"game":"minecraft","server":server,"world":world,"title":title,"durationS":duration,"events":events}))
            }
            "pubg" => {
                let map = self.map.trim();
                let game_mode = self.game_mode.trim();
                let clip_start = self.clip_start_utc.as_deref().map(str::trim).unwrap_or("");
                if !(1..=60).contains(&map.encode_utf16().count())
                    || !(1..=40).contains(&game_mode.encode_utf16().count())
                    || clip_start.is_empty()
                    || time::OffsetDateTime::parse(
                        clip_start,
                        &time::format_description::well_known::Rfc3339,
                    )
                    .is_err()
                {
                    return Err(invalid("metadata"));
                }
                let mut meta = json!({
                    "game": "pubg",
                    "map": map,
                    "gameMode": game_mode,
                    "clipStartUtc": clip_start,
                    "durationS": duration,
                    "events": events,
                });
                // An absent or empty title asks the server to derive one
                // (`에란겔 · 3킬`); omit the key entirely for that case.
                if !title.is_empty() {
                    meta["title"] = json!(title);
                }
                if let Some(id) = self.match_id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    meta["matchId"] = json!(id);
                }
                Ok(meta)
            }
            _ => Err(invalid("metadata")),
        }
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
    let _master_lease = crate::clip_storage::lease(&publication.edit.id).await;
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
    .map_err(publish_ui_error)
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
        429 => {
            let wait = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.trim().parse::<u64>().ok())
                .map(|s| s.clamp(1, 600))
                .unwrap_or(60);
            return Err(invalid(&format!("rate:{wait}")));
        }
        400 | 415 => return Err(invalid("metadata")),
        503 => return Err(invalid("unavailable")),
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
    fn synthetic_token() -> String {
        let raw = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        format!("fmc_{}", &raw[..43])
    }

    fn tree_contains(path: &std::path::Path, needle: &[u8]) -> bool {
        let Ok(entries) = std::fs::read_dir(path) else {
            return false;
        };
        for entry in entries.flatten() {
            let item = entry.path();
            if item.is_dir() {
                if tree_contains(&item, needle) {
                    return true;
                }
            } else if let Ok(meta) = item.metadata() {
                if meta.len() <= 4 * 1024 * 1024 {
                    if let Ok(bytes) = std::fs::read(&item) {
                        if bytes.windows(needle.len()).any(|window| window == needle) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    #[tokio::test]
    #[ignore = "needs an unlocked OS keyring (run through keyring-harness/run.sh)"]
    async fn real_os_vault() {
        assert_eq!(
            std::env::var("FULLMOON_KEYRING_ISOLATED").as_deref(),
            Ok("1"),
            "refusing to exercise the real OS vault outside the isolated harness"
        );
        let data_home = std::env::var("XDG_DATA_HOME")
            .expect("the harness must point XDG_DATA_HOME at an isolated keyring");
        let root = std::path::PathBuf::from(data_home);
        let service = format!("dev.fullmoon.clips.test.{}", uuid::Uuid::new_v4());
        let token = synthetic_token();
        let replacement = synthetic_token();
        assert_eq!(token.len(), 47);
        assert_ne!(token, replacement);

        assert_eq!(credential_in(&service, "upload", None).await.unwrap(), None);
        assert_eq!(
            credential_in(&service, "upload", Some(token.clone()))
                .await
                .unwrap()
                .as_deref(),
            Some(token.as_str())
        );
        assert_eq!(
            credential_in(&service, "upload", None)
                .await
                .unwrap()
                .as_deref(),
            Some(token.as_str())
        );
        assert!(root.join("keyrings").is_dir(), "no keyring store under XDG_DATA_HOME");
        assert!(
            !tree_contains(&root, token.as_bytes()),
            "the token was stored in plaintext under XDG_DATA_HOME"
        );

        assert!(credential_in(&service, "upload", Some("not-a-token".into()))
            .await
            .is_err());
        assert_eq!(
            credential_in(&service, "upload", None)
                .await
                .unwrap()
                .as_deref(),
            Some(token.as_str())
        );
        assert_eq!(
            credential_in(&service, "upload", Some(replacement.clone()))
                .await
                .unwrap()
                .as_deref(),
            Some(replacement.as_str())
        );
        assert_eq!(
            credential_in(&service, "upload", None)
                .await
                .unwrap()
                .as_deref(),
            Some(replacement.as_str())
        );
        assert!(!tree_contains(&root, replacement.as_bytes()));
        assert_eq!(
            credential_in(&service, "upload", Some(String::new()))
                .await
                .unwrap(),
            None
        );
        assert_eq!(credential_in(&service, "upload", None).await.unwrap(), None);
        println!("vault roundtrip ok: store/read/replace/clear, no plaintext under XDG_DATA_HOME");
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
    #[test]
    fn pubg_v2_contract() {
        let mut p: Publication = serde_json::from_value(json!({
            "edit": {"id":"x","start":0,"end":3,"cap":300,"codec":"h264"},
            "game": "pubg",
            "map": " Erangel ",
            "gameMode": " squad-fpp ",
            "clipStartUtc": "2026-07-09T12:30:41.000Z",
            "title": "  ",
            "matchId": " match.bro.official.1 "
        }))
        .expect("pubg publication");
        let events = vec![
            Marker { kind: "kill".into(), offset_s: 2.0 },
            Marker { kind: "headshot".into(), offset_s: 2.1 },
            Marker { kind: "chicken_dinner".into(), offset_s: 3.0 },
        ];
        let meta = p.metadata(3., events.clone()).expect("valid pubg meta");
        assert_eq!(
            meta,
            json!({
                "game": "pubg",
                "map": "Erangel",
                "gameMode": "squad-fpp",
                "clipStartUtc": "2026-07-09T12:30:41.000Z",
                "durationS": 3.0,
                "events": [
                    {"kind":"kill","offsetS":2.0},
                    {"kind":"headshot","offsetS":2.1},
                    {"kind":"chicken_dinner","offsetS":3.0}
                ],
                "matchId": "match.bro.official.1"
            })
        );

        // A non-empty title is trimmed and sent as-is.
        p.title = "  달빛 아래 치킨  ".into();
        let titled = p.metadata(3., vec![]).unwrap();
        assert_eq!(titled["title"], "달빛 아래 치킨");
        assert!(titled.get("matchId").is_some());

        // Required PUBG fields and the shared limits.
        let base = serde_json::to_value(&json!({
            "edit": {"id":"x","start":0,"end":3,"cap":300,"codec":"h264"},
            "game": "pubg",
            "map": "Erangel",
            "gameMode": "squad",
            "clipStartUtc": "2026-07-09T12:30:41.000Z",
            "title": ""
        }))
        .unwrap();
        for (key, bad) in [
            ("map", json!(" ")),
            ("map", json!("x".repeat(61))),
            ("gameMode", json!("")),
            ("gameMode", json!("x".repeat(41))),
            ("clipStartUtc", json!("not-a-time")),
            ("clipStartUtc", json!("")),
            ("title", json!("y".repeat(81))),
        ] {
            let mut value = base.clone();
            value[key] = bad;
            let broken: Publication = serde_json::from_value(value).unwrap();
            assert!(broken.metadata(3., vec![]).is_err(), "{key} should be rejected");
        }
        let mut unknown = base.clone();
        unknown["game"] = json!("apex");
        let broken: Publication = serde_json::from_value(unknown).unwrap();
        assert!(broken.metadata(3., vec![]).is_err());
        assert!(p.metadata(3., vec![events[0].clone(); 51]).is_err());
        assert!(p.metadata(601., vec![]).is_err());
        assert!(p
            .metadata(
                3.,
                vec![Marker { kind: "kill".into(), offset_s: 3.6 }]
            )
            .is_err());
        assert!(p
            .metadata(3., vec![Marker { kind: " ".into(), offset_s: 1.0 }])
            .is_err());
    }

    #[test]
    fn minecraft_payload_without_game_stays_minecraft() {
        let p: Publication = serde_json::from_value(json!({
            "edit": {"id":"x","start":0,"end":3,"cap":300,"codec":"h264"},
            "server": "survival",
            "world": "wild",
            "title": ""
        }))
        .unwrap();
        assert_eq!(p.metadata(3., vec![]).unwrap()["game"], "minecraft");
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
                    game: "minecraft".into(),
                    server: "Singleplayer".into(),
                    world: "Overworld".into(),
                    map: String::new(),
                    game_mode: String::new(),
                    clip_start_utc: None,
                    match_id: None,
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

    /// End-to-end PUBG v2 upload: the real trimmed MP4 + thumbnail go to a
    /// local server that validates with the Clips SNS ``clipsCore.validateMeta``
    /// and sniffs the file magic bytes. Set CLIP_TEST_PORT, CLIP_ID and
    /// CLIP_PUBG_REQUEST (the Publication JSON the UI would send).
    #[tokio::test]
    #[ignore = "runs with an isolated PUBG clip and local v2 validation server"]
    async fn real_pubg_multipart() {
        let port: u16 = std::env::var("CLIP_TEST_PORT").unwrap().parse().unwrap();
        let id = std::env::var("CLIP_ID").unwrap();
        let request = std::env::var("CLIP_PUBG_REQUEST").expect("CLIP_PUBG_REQUEST");
        let publication: Publication = serde_json::from_str(&request).unwrap();
        assert_eq!(publication.game, "pubg");
        assert_eq!(publication.edit.id, id);
        assert_eq!(publication.map, "Erangel");
        assert_eq!(publication.game_mode, "squad-fpp");
        assert!(publication.clip_start_utc.is_some());
        let (_, path) = editor::master(&id).await.unwrap();
        let original = std::fs::read(&path).unwrap();
        let endpoint = format!("http://127.0.0.1:{port}/api/clips");
        let token = format!("fmc_{}", "b".repeat(43));
        let result = cancellable(
            "pubg-integration".into(),
            id.clone(),
            publish(
                publication,
                &endpoint,
                || async { Ok(Some(token.clone())) },
                |n| println!("upload {n}"),
            ),
        )
        .await;
        assert_eq!(original, std::fs::read(&path).unwrap());
        println!("result {}", serde_json::to_string(&result).unwrap());
        assert_eq!(
            result.unwrap(),
            "https://fullmoon.ink/clips/clp_0123456789abcdef"
        );
    }
}
