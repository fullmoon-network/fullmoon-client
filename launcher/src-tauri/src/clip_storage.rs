//! Storage policy for indexed masters, excerpts and their thumbnails. All
//! decisions and mutations share INDEX with pinning, registration and deletion.
use crate::{
    clips,
    error::{Error, Result},
    model::ClipSettings,
    paths,
};
use serde::{Deserialize, Serialize};
use tauri::Emitter;
static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();
pub fn init(app: tauri::AppHandle) {
    let _ = APP.set(app);
}
use std::{
    collections::{HashMap, HashSet},
    path::Path,
    sync::{LazyLock, Mutex},
};

static QUEUE_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static READERS: LazyLock<Mutex<HashMap<String, usize>>> = LazyLock::new(Default::default);
pub struct Lease(String);
impl Drop for Lease {
    fn drop(&mut self) {
        let mut readers = READERS.lock().unwrap();
        if let Some(count) = readers.get_mut(&self.0) {
            *count -= 1;
            if *count == 0 {
                readers.remove(&self.0);
            }
        }
    }
}
/// Acquire before looking up a master, not after opening its path.
pub async fn lease(id: &str) -> Lease {
    let _index = clips::INDEX.lock().await;
    hold(id)
}
pub(crate) fn hold(id: &str) -> Lease {
    *READERS.lock().unwrap().entry(id.into()).or_default() += 1;
    Lease(id.into())
}

async fn upload_holds(dir: &Path) -> Result<HashSet<String>> {
    match tokio::fs::read(dir.join("upload-holds.json")).await {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashSet::new()),
        Err(e) => Err(e.into()), // never turn unreadable protection into permission to delete
    }
}
pub async fn set_upload_holds(ids: Vec<String>) -> Result<()> {
    let _index = clips::INDEX.lock().await;
    let dir = paths::clips_dir();
    paths::ensure_dir(&dir).await?;
    let bytes = serde_json::to_vec(&ids.into_iter().collect::<HashSet<_>>())?;
    tokio::fs::write(dir.join("upload-holds.json.tmp"), bytes).await?;
    tokio::fs::rename(
        dir.join("upload-holds.json.tmp"),
        dir.join("upload-holds.json"),
    )
    .await?;
    QUEUE_READY.store(true, std::sync::atomic::Ordering::Release);
    drop(_index);
    automatic().await;
    Ok(())
}
pub(crate) async fn protected(dir: &Path, id: &str) -> Result<bool> {
    let reading = READERS.lock().unwrap().contains_key(id);
    Ok(reading || crate::social::protected(id) || upload_holds(dir).await?.contains(id))
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageStats {
    pub used_bytes: u64,
    pub max_storage_bytes: u64,
    pub protected_bytes: u64,
    pub clip_count: usize,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupResult {
    pub deleted_count: usize,
    pub freed_bytes: u64,
    pub stats: StorageStats,
}
async fn bytes(dir: &Path, clip: &crate::model::Clip) -> u64 {
    let mut size = 0;
    let mut seen = HashSet::new();
    // Own paths before awaiting; no iterator borrows survive filesystem I/O.
    let mut targets = vec![std::path::PathBuf::from(&clip.path)];
    if let Some(thumb) = &clip.thumbnail_path {
        targets.push(thumb.into());
    }
    for file in targets {
        if seen.insert(file.clone()) && clips::contained(dir, &file).await {
            if let Ok(meta) = tokio::fs::metadata(&file).await {
                size += meta.len();
            }
        }
    }
    size
}
async fn stats_from(dir: &Path, settings: &ClipSettings) -> Result<StorageStats> {
    let mut stats = StorageStats {
        used_bytes: 0,
        protected_bytes: 0,
        clip_count: 0,
        max_storage_bytes: (settings.max_storage_gb * 1_000_000_000.) as u64,
    };
    for clip in clips::load_index_from(dir).await {
        let size = bytes(dir, &clip).await;
        stats.clip_count += 1;
        stats.used_bytes += size;
        if clip.pinned || protected(dir, &clip.id).await? {
            stats.protected_bytes += size;
        }
    }
    Ok(stats)
}
pub async fn stats() -> Result<StorageStats> {
    let settings = clips::load_settings().await;
    let _index = clips::INDEX.lock().await;
    stats_from(&paths::clips_dir(), &settings).await
}
pub async fn cleanup() -> Result<CleanupResult> {
    let settings = clips::load_settings().await;
    let _index = clips::INDEX.lock().await;
    cleanup_from(
        &paths::clips_dir(),
        &settings,
        time::OffsetDateTime::now_utc(),
    )
    .await
}
async fn cleanup_from(
    dir: &Path,
    settings: &ClipSettings,
    now: time::OffsetDateTime,
) -> Result<CleanupResult> {
    // Check protection state before deleting even the first byte.
    upload_holds(dir).await?;
    let mut stats = stats_from(dir, settings).await?;
    let mut index = clips::load_index_from(dir).await;
    index.sort_by(|a, b| {
        let parse = |clip: &crate::model::Clip| {
            time::OffsetDateTime::parse(
                &clip.created_at,
                &time::format_description::well_known::Rfc3339,
            )
            .ok()
        };
        parse(a)
            .cmp(&parse(b))
            .then(a.created_at.cmp(&b.created_at))
            .then(a.id.cmp(&b.id))
    });
    let mut deleted_count = 0;
    let mut freed_bytes = 0;
    for clip in index {
        let expired = time::OffsetDateTime::parse(
            &clip.created_at,
            &time::format_description::well_known::Rfc3339,
        )
        .is_ok_and(|at| now - at > time::Duration::days(settings.retention_days.into()));
        if (!expired && stats.used_bytes <= stats.max_storage_bytes)
            || clip.pinned
            || protected(dir, &clip.id).await?
        {
            continue;
        }
        let size = bytes(dir, &clip).await;
        // A failed file deletion never reports freed bytes or drops the entry.
        clips::delete_from(dir, &clip.id).await?;
        stats.used_bytes = stats.used_bytes.saturating_sub(size);
        deleted_count += 1;
        freed_bytes += size;
    }
    Ok(CleanupResult {
        deleted_count,
        freed_bytes,
        stats: stats_from(dir, settings).await?,
    })
}
pub async fn pin(id: &str, pinned: bool) -> Result<crate::model::Clip> {
    let _index = clips::INDEX.lock().await;
    pin_from(&paths::clips_dir(), id, pinned).await
}
async fn pin_from(dir: &Path, id: &str, pinned: bool) -> Result<crate::model::Clip> {
    let mut index = clips::load_index_from(dir).await;
    let clip = index
        .iter_mut()
        .find(|clip| clip.id == id)
        .ok_or_else(|| Error::NotFound("clip".into()))?;
    clip.pinned = pinned;
    let result = clip.clone();
    clips::write_index_to(dir, &index).await?;
    Ok(result)
}
pub async fn automatic() {
    if !QUEUE_READY.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    match cleanup().await {
        Ok(result) if result.deleted_count > 0 => {
            if let Some(app) = APP.get() {
                let _ = app.emit("clips://updated", ());
            }
        }
        Ok(_) => {}
        Err(error) => eprintln!("[clips] storage cleanup skipped: {error}"),
    }
}
/// Startup and hourly retention checks also work when no new capture is saved.
pub fn start() {
    tauri::async_runtime::spawn(async {
        loop {
            automatic().await;
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Clip;
    struct Scratch(std::path::PathBuf);
    impl Scratch {
        fn new() -> Self {
            let dir =
                std::env::temp_dir().join(format!("clip-policy-{}", uuid::Uuid::new_v4().simple()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn clip(&self, id: &str, date: &str, pinned: bool) -> Clip {
            let video = self.0.join(format!("{id}.mp4"));
            let thumb = self.0.join(format!("{id}.jpg"));
            std::fs::write(&video, [0; 10]).unwrap();
            std::fs::write(&thumb, [0; 2]).unwrap();
            Clip {
                id: id.into(),
                pinned,
                source_clip_id: None,
                game: "minecraft".into(),
                clip_start_utc: None,
                replay: None,
                path: video.to_string_lossy().into_owned(),
                thumbnail_path: Some(thumb.to_string_lossy().into_owned()),
                created_at: date.into(),
                duration_sec: Some(10.),
                size_bytes: 999999,
                events: vec![],
            }
        }
    }
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    fn now() -> time::OffsetDateTime {
        time::OffsetDateTime::parse(
            "2027-01-02T12:00:00Z",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap()
    }
    #[tokio::test]
    async fn cleanup_applies_retention_then_quota_oldest_first_and_preserves_locks_and_uploads() {
        let dir = Scratch::new();
        let entries = vec![
            dir.clip("expired", "2026-01-01T00:00:00Z", false),
            dir.clip("pinned", "2026-01-01T00:00:00Z", true),
            dir.clip("upload", "2026-01-01T00:00:00Z", false),
            dir.clip("older", "2027-01-01T00:00:00Z", false),
            dir.clip("newest", "2027-01-02T00:00:00Z", false),
        ];
        clips::write_index_to(&dir.0, &entries).await.unwrap();
        std::fs::write(dir.0.join("upload-holds.json"), br#"["upload"]"#).unwrap();
        let settings = ClipSettings {
            max_storage_gb: 36. / 1e9,
            ..ClipSettings::default()
        };
        let before = stats_from(&dir.0, &settings).await.unwrap();
        assert_eq!((before.used_bytes, before.protected_bytes), (60, 24)); // real files, not index hints
        let result = cleanup_from(&dir.0, &settings, now()).await.unwrap();
        assert_eq!(
            (
                result.deleted_count,
                result.freed_bytes,
                result.stats.used_bytes
            ),
            (2, 24, 36)
        );
        assert!(!Path::new(&entries[0].path).exists());
        assert!(!Path::new(entries[0].thumbnail_path.as_ref().unwrap()).exists());
        assert!(!Path::new(&entries[3].path).exists());
        for i in [1, 2, 4] {
            assert!(Path::new(&entries[i].path).exists());
        }
        assert_eq!(clips::read_raw_index(&dir.0).await.len(), 3);
        assert_eq!(
            cleanup_from(&dir.0, &settings, now())
                .await
                .unwrap()
                .deleted_count,
            0
        );
    }
    #[tokio::test]
    async fn pinned_delete_is_refused_and_pin_survives_index_roundtrip() {
        let dir = Scratch::new();
        let clip = dir.clip("locked", "2026-01-01T00:00:00Z", true);
        clips::write_index_to(&dir.0, &[clip.clone()])
            .await
            .unwrap();
        assert!(clips::delete_from(&dir.0, "locked").await.is_err());
        assert!(clips::load_index_from(&dir.0).await[0].pinned);
        assert!(Path::new(&clip.path).exists());
        let unlocked = pin_from(&dir.0, "locked", false).await.unwrap();
        assert!(!unlocked.pinned);
        assert!(!clips::load_index_from(&dir.0).await[0].pinned);
        assert!(pin_from(&dir.0, "missing", true).await.is_err());
        clips::delete_from(&dir.0, "locked").await.unwrap();
        assert!(clips::read_raw_index(&dir.0).await.is_empty());
    }
    #[tokio::test]
    async fn reader_leases_are_reference_counted_and_corrupt_upload_protection_fails_closed() {
        let dir = Scratch::new();
        let id = format!("reader-{}", uuid::Uuid::new_v4().simple());
        let clip = dir.clip(&id, "2026-01-01T00:00:00Z", false);
        clips::write_index_to(&dir.0, &[clip.clone()])
            .await
            .unwrap();
        let a = hold(&id);
        let b = hold(&id);
        drop(a);
        assert_eq!(
            cleanup_from(&dir.0, &ClipSettings::default(), now())
                .await
                .unwrap()
                .deleted_count,
            0
        );
        drop(b);
        std::fs::write(dir.0.join("upload-holds.json"), b"broken").unwrap();
        assert!(cleanup_from(&dir.0, &ClipSettings::default(), now())
            .await
            .is_err());
        assert!(Path::new(&clip.path).exists());
        std::fs::write(dir.0.join("upload-holds.json"), b"[]").unwrap();
        assert_eq!(
            cleanup_from(&dir.0, &ClipSettings::default(), now())
                .await
                .unwrap()
                .deleted_count,
            1
        );
    }
    #[tokio::test]
    async fn locked_storage_can_remain_over_quota_without_deleting_it() {
        let dir = Scratch::new();
        let clip = dir.clip("locked", "2026-01-01T00:00:00Z", true);
        clips::write_index_to(&dir.0, &[clip]).await.unwrap();
        let settings = ClipSettings {
            max_storage_gb: 1. / 1e9,
            ..ClipSettings::default()
        };
        let result = cleanup_from(&dir.0, &settings, now()).await.unwrap();
        assert_eq!(result.deleted_count, 0);
        assert_eq!(result.stats.used_bytes, 12);
        assert!(result.stats.used_bytes > result.stats.max_storage_bytes);
    }
    #[tokio::test]
    async fn failed_file_deletion_keeps_the_index_and_does_not_claim_freed_bytes() {
        let dir = Scratch::new();
        let mut clip = dir.clip("bad", "2026-01-01T00:00:00Z", false);
        let directory = dir.0.join("directory.mp4");
        std::fs::create_dir(&directory).unwrap();
        clip.path = directory.to_string_lossy().into_owned();
        clips::write_index_to(&dir.0, &[clip]).await.unwrap();
        assert!(cleanup_from(&dir.0, &ClipSettings::default(), now())
            .await
            .is_err());
        assert_eq!(clips::read_raw_index(&dir.0).await.len(), 1);
    }
    #[tokio::test]
    async fn retention_cleanup_never_follows_an_outside_thumbnail_or_video() {
        let dir = Scratch::new();
        let outside = Scratch::new();
        let mut clip = dir.clip("outside", "2026-01-01T00:00:00Z", false);
        let original = outside.0.join("outside.mp4");
        std::fs::write(&original, b"private").unwrap();
        clip.path = original.to_string_lossy().into_owned();
        clip.thumbnail_path = Some(original.to_string_lossy().into_owned());
        clips::write_index_to(&dir.0, &[clip]).await.unwrap();
        let result = cleanup_from(&dir.0, &ClipSettings::default(), now())
            .await
            .unwrap();
        assert_eq!(result.freed_bytes, 0);
        assert_eq!(std::fs::read(&original).unwrap(), b"private");
    }
    #[tokio::test]
    #[ignore = "requires an isolated FULLMOON_DATA_ROOT"]
    async fn real_storage_ipc_path_cleans_automatically_and_persists_upload_and_pin_protection() {
        assert!(std::env::var("FULLMOON_DATA_ROOT").is_ok());
        let dir = paths::clips_dir();
        tokio::fs::create_dir_all(&dir).await.unwrap();
        let mut entries = Vec::new();
        for id in ["keep-pin", "keep-upload", "expire"] {
            let path = dir.join(format!("{id}.mp4"));
            let thumb = dir.join(format!("{id}.jpg"));
            tokio::fs::write(&path, [0; 10]).await.unwrap();
            tokio::fs::write(&thumb, [0; 2]).await.unwrap();
            entries.push(Clip {
                id: id.into(),
                path: path.to_string_lossy().into_owned(),
                thumbnail_path: Some(thumb.to_string_lossy().into_owned()),
                created_at: "2000-01-01T00:00:00Z".into(),
                events: vec![],
                pinned: false,
                source_clip_id: None,
                game: "minecraft".into(),
                clip_start_utc: None,
                replay: None,
                duration_sec: None,
                size_bytes: 10,
            });
        }
        clips::write_index_to(&dir, &entries).await.unwrap();
        assert!(pin("keep-pin", true).await.unwrap().pinned);
        // Before renderer upload synchronization, automatic cleanup is deferred.
        automatic().await;
        assert_eq!(clips::load_index().await.len(), 3);
        set_upload_holds(vec!["keep-upload".into()]).await.unwrap();
        let stats = stats().await.unwrap();
        assert_eq!(
            (stats.clip_count, stats.used_bytes, stats.protected_bytes),
            (2, 24, 24)
        );
        assert!(!dir.join("expire.mp4").exists());
        assert!(!dir.join("expire.jpg").exists());
        assert!(upload_holds(&dir).await.unwrap().contains("keep-upload"));
        assert!(clips::delete("keep-upload").await.is_err());
        assert!(clips::delete("keep-pin").await.is_err());
        assert_eq!(cleanup().await.unwrap().deleted_count, 0);
        set_upload_holds(vec![]).await.unwrap();
        assert!(!dir.join("keep-upload.mp4").exists());
        assert!(clips::find_clip("keep-pin").await.unwrap().pinned);
        pin("keep-pin", false).await.unwrap();
        assert_eq!(cleanup().await.unwrap().deleted_count, 1);
        assert!(clips::load_index().await.is_empty());
    }
}
