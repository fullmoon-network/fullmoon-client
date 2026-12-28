/* Mod delivery.

   The catalogue the UI reads is product copy; this is where a listed mod turns
   into a jar in `<instance>/minecraft/mods`. Three kinds of source:

   - `bundled` — Pinion's own mod, shipped inside the launcher, no network;
   - `maven`   — Fabric's maven, newest build carrying the game version;
   - `modrinth`— whatever the author published for this version + loader.

   What ended up on disk is written back into `instance.json`, so a later sync
   knows which files it owns and can take away a mod the user switched off
   without ever touching a jar the user dropped in by hand. A mod with no build
   for the instance's game version is skipped, not faked: the catalogue lists a
   product, the version index decides what exists. */
use std::{collections::BTreeMap, path::PathBuf, sync::Arc};

use serde::{Deserialize, Serialize};

use crate::{
    catalog,
    download::{self, Item, Progress},
    error::{Error, Result},
    paths, store,
};

/// Per-instance mod bookkeeping, stored in `<instance>/instance.json`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceModState {
    #[serde(default)]
    pub disabled: Vec<String>,
    #[serde(default)]
    pub favorites: Vec<String>,
    /// mod id → the jar this launcher put in `mods/` for it.
    #[serde(default)]
    pub managed: BTreeMap<String, String>,
    /// default-off catalogue entries (Iris) have been copied into `disabled`.
    /// Without this, every `state()` read would put Iris back after the user
    /// turned it on but before the jar landed in `managed`.
    #[serde(default)]
    pub defaults_seeded: bool,
}

pub async fn state(instance_id: &str) -> InstanceModState {
    let mut st: InstanceModState =
        store::read_or(&paths::instance_state_file(instance_id), InstanceModState::default).await;
    if !st.defaults_seeded {
        seed_default_off(&mut st);
        st.defaults_seeded = true;
        let _ = save_state(instance_id, &st).await;
    }
    st
}

/// Mods that default off (Iris) must sit in `disabled` until the user turns
/// them on. Otherwise `apply` would treat an empty list as "install everything".
fn seed_default_off(st: &mut InstanceModState) {
    for m in &catalog::get().mods {
        if m.default_enabled {
            continue;
        }
        if st.managed.contains_key(&m.id) {
            continue;
        }
        if !st.disabled.contains(&m.id) {
            st.disabled.push(m.id.clone());
        }
    }
}

pub async fn save_state(instance_id: &str, st: &InstanceModState) -> Result<()> {
    store::write(&paths::instance_state_file(instance_id), st).await
}

/// Which managed jars are on disk this second, by catalogue id. The state file
/// records intent; only the directory can say what a launch would actually
/// load, and a user is free to delete a jar behind our back.
pub async fn installed(instance_id: &str) -> BTreeMap<String, String> {
    let dir = paths::instance_mods_dir(instance_id);
    let mut present = BTreeMap::new();
    for (id, file) in state(instance_id).await.managed {
        if safe_jar_file(&file) && tokio::fs::metadata(dir.join(&file)).await.is_ok() {
            present.insert(id, file);
        }
    }
    present
}

/// `sodium-fabric-0.9.1+mc26.1.2.jar` → `0.9.1+mc26.1.2`. The catalogue's
/// version is product copy written months ago; this is the build that shipped.
/// The version starts at the first dash followed by a digit, which is the one
/// convention every artifact here follows.
pub fn version_from_file(file: &str) -> Option<String> {
    let stem = file.strip_suffix(".jar")?;
    stem.as_bytes()
        .windows(2)
        .position(|w| w[0] == b'-' && w[1].is_ascii_digit())
        .map(|i| stem[i + 1..].to_string())
}

/// A managed jar is one plain file name inside `mods/`. Remote metadata
/// (Modrinth filenames, maven versions) and the saved state must never be able
/// to name a path that leaves that folder.
fn safe_jar_file(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.len() > 4
        && name.ends_with(".jar")
        && !name.contains('/')
        && !name.contains('\\')
        && !name.contains('\0')
}

#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ModSource {
    /// Shipped with the launcher — `resources/mods/<file>`.
    Bundled { file: String },
    Maven { group: String, artifact: String },
    Modrinth { project: String },
}

/// One resolved jar: where to get it, what to call it, how to check it.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub file: String,
    pub url: Option<String>,
    pub sha1: Option<String>,
    pub local: Option<PathBuf>,
    pub size: u64,
}

pub async fn resolve(
    client: &reqwest::Client,
    source: &ModSource,
    game: &str,
    resources: &std::path::Path,
) -> Result<Option<Resolved>> {
    match source {
        ModSource::Bundled { file } => {
            if !safe_jar_file(file) {
                return Err(Error::Invalid(format!(
                    "bundled mod {file} is not a plain jar file name"
                )));
            }
            let local = resources.join("mods").join(file);
            if !local.is_file() {
                return Err(Error::NotFound(format!(
                    "bundled mod {} is missing from the install ({})",
                    file,
                    local.display()
                )));
            }
            let size = tokio::fs::metadata(&local).await.map(|m| m.len()).unwrap_or(0);
            Ok(Some(Resolved {
                file: file.clone(),
                url: None,
                sha1: None,
                local: Some(local),
                size,
            }))
        }
        ModSource::Maven { group, artifact } => maven(client, group, artifact, game).await,
        ModSource::Modrinth { project } => modrinth(client, project, game).await,
    }
}

/// Newest maven build whose version carries `+<game>` — Fabric's convention for
/// "this build is for that game version".
async fn maven(
    client: &reqwest::Client,
    group: &str,
    artifact: &str,
    game: &str,
) -> Result<Option<Resolved>> {
    let base = format!(
        "https://maven.fabricmc.net/{}/{artifact}",
        group.replace('.', "/")
    );
    let meta = client.get(format!("{base}/maven-metadata.xml")).send().await?;
    if !meta.status().is_success() {
        return Err(Error::Invalid(format!(
            "{group}:{artifact} maven-metadata → HTTP {}",
            meta.status()
        )));
    }
    let xml = meta.text().await?;

    let suffix = format!("+{game}");
    // maven-metadata lists oldest first, so the last match is the newest build
    let Some(version) = xml
        .split("<version>")
        .skip(1)
        .filter_map(|chunk| chunk.split("</version>").next())
        .filter(|v| v.ends_with(&suffix))
        .last()
        .map(str::to_string)
    else {
        return Ok(None);
    };

    let file = format!("{artifact}-{version}.jar");
    if !safe_jar_file(&file) {
        return Err(Error::Invalid(format!(
            "{group}:{artifact} maven metadata produced an unsafe jar name: {file}"
        )));
    }
    let url = format!("{base}/{version}/{file}");
    let sha1 = client
        .get(format!("{url}.sha1"))
        .send()
        .await
        .ok()
        .filter(|r| r.status().is_success());
    let sha1 = match sha1 {
        Some(r) => r.text().await.ok().map(|s| s.trim().to_string()),
        None => None,
    };

    Ok(Some(Resolved {
        file,
        url: Some(url),
        sha1,
        local: None,
        size: 0,
    }))
}

#[derive(Debug, Deserialize)]
struct MrVersion {
    files: Vec<MrFile>,
}

#[derive(Debug, Deserialize)]
struct MrFile {
    url: String,
    filename: String,
    primary: bool,
    hashes: MrHashes,
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Deserialize)]
struct MrHashes {
    sha1: Option<String>,
}

fn modrinth_loaders_query(loaders: &[&str]) -> String {
    let inner = loaders
        .iter()
        .map(|l| format!("%22{l}%22"))
        .collect::<Vec<_>>()
        .join("%2C");
    format!("%5B{inner}%5D")
}

/// The primary Modrinth file, or the first one, but only among safe names.
fn choose_jar(files: &[MrFile]) -> Option<&MrFile> {
    let safe: Vec<&MrFile> = files.iter().filter(|f| safe_jar_file(&f.filename)).collect();
    safe.iter().copied().find(|f| f.primary).or_else(|| safe.first().copied())
}

async fn modrinth(client: &reqwest::Client, project: &str, game: &str) -> Result<Option<Resolved>> {
    modrinth_with(client, project, game, &["fabric"]).await
}

pub(crate) async fn modrinth_with(
    client: &reqwest::Client,
    project: &str,
    game: &str,
    loaders: &[&str],
) -> Result<Option<Resolved>> {
    let url = format!(
        "https://api.modrinth.com/v2/project/{project}/version\
         ?game_versions=%5B%22{game}%22%5D&loaders={}",
        modrinth_loaders_query(loaders)
    );
    let res = client.get(&url).send().await?;
    if !res.status().is_success() {
        return Err(Error::Invalid(format!(
            "modrinth {project} → HTTP {}",
            res.status()
        )));
    }
    let versions: Vec<MrVersion> = res.json().await?;
    let Some(first) = versions.into_iter().next() else {
        return Ok(None);
    };
    let Some(file) = choose_jar(&first.files) else {
        return Ok(None);
    };

    Ok(Some(Resolved {
        file: file.filename.clone(),
        url: Some(file.url.clone()),
        sha1: file.hashes.sha1.clone(),
        local: None,
        size: file.size,
    }))
}

/// Bring the instance's `mods/` in line with what is switched on, and record
/// what we put there. The single entry point — install and the mod toggles all
/// go through here, so there is one description of "what should be on disk".
pub async fn apply(
    client: &reqwest::Client,
    resources: &std::path::Path,
    instance_id: &str,
    game: &str,
    loader: &str,
    concurrency: usize,
) -> Result<()> {
    let mut st = state(instance_id).await;
    let enabled: Vec<String> = catalog::get()
        .mods
        .iter()
        .map(|m| m.id.clone())
        .filter(|id| !st.disabled.contains(id))
        .collect();

    st.managed = sync(
        client,
        resources,
        instance_id,
        game,
        loader,
        &enabled,
        &st.managed,
        concurrency,
    )
    .await?;
    save_state(instance_id, &st).await
}

/// Make `<instance>/minecraft/mods` match `enabled`, and return the new
/// managed map for `instance.json`.
async fn sync(
    client: &reqwest::Client,
    resources: &std::path::Path,
    instance_id: &str,
    game: &str,
    loader: &str,
    enabled: &[String],
    managed: &BTreeMap<String, String>,
    concurrency: usize,
) -> Result<BTreeMap<String, String>> {
    let dir = paths::instance_mods_dir(instance_id);
    paths::ensure_dir(&dir).await?;

    let sources = &catalog::get().mod_sources;
    let mut next: BTreeMap<String, String> = BTreeMap::new();
    let mut fetches: Vec<Item> = Vec::new();
    let mut copies: Vec<(PathBuf, PathBuf)> = Vec::new();

    // vanilla instances get no mods at all — there is no loader to run them
    if loader == "fabric" {
        for (id, source) in sources {
            if !enabled.iter().any(|e| e == id) {
                continue;
            }
            /* A host being down is not a reason to ground a launch: if the jar
               this instance already runs is still on disk, keep running it and
               resolve again next time. Only a mod with nothing on disk can
               fail the sync. */
            let res = match resolve(client, source, game, resources).await {
                Ok(res) => res,
                Err(e) => match managed
                    .get(id)
                    .filter(|f| safe_jar_file(f.as_str()) && dir.join(f.as_str()).is_file())
                {
                    Some(file) => {
                        next.insert(id.clone(), file.clone());
                        continue;
                    }
                    None => return Err(e),
                },
            };
            let Some(res) = res else {
                continue; // no build for this game version
            };
            if !safe_jar_file(&res.file) {
                return Err(Error::Invalid(format!(
                    "mod {id} resolved to an unsafe file name: {}",
                    res.file
                )));
            }
            let target = dir.join(&res.file);
            next.insert(id.clone(), res.file.clone());

            match (&res.url, &res.local) {
                (Some(url), _) => fetches.push(Item {
                    url: url.clone(),
                    path: target,
                    sha1: res.sha1.clone(),
                    size: res.size,
                }),
                (None, Some(local)) => copies.push((local.clone(), target)),
                _ => {}
            }
        }
    }

    // anything we put there before and no longer want goes away; a jar the user
    // dropped in by hand was never ours and is left alone
    for (id, file) in managed {
        if safe_jar_file(file) && next.get(id).map(String::as_str) != Some(file.as_str()) {
            let _ = tokio::fs::remove_file(dir.join(file)).await;
        }
    }

    /* Compared by content, not by length: our own mod keeps its file name and
       usually its size across builds, so a length check left every instance
       running whichever jar it happened to install first. */
    for (from, to) in copies {
        if tokio::fs::metadata(&to).await.is_ok()
            && download::sha1_of(&to).await == download::sha1_of(&from).await
        {
            continue;
        }
        tokio::fs::copy(&from, &to).await?;
    }

    if !fetches.is_empty() {
        download::fetch_all(client, fetches, concurrency, Arc::new(Progress::default())).await?;
    }

    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fullmoon-mods-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).expect("scratch dir");
        dir
    }

    #[tokio::test]
    async fn a_bundled_mod_name_cannot_escape_the_mods_folder() {
        let root = scratch("escape");
        let mods = root.join("mods");
        std::fs::create_dir_all(&mods).expect("mods dir");
        // `resources/mods/../escape.jar` exists, so only name validation can stop it
        std::fs::write(root.join("escape.jar"), b"jar").expect("outside jar");
        std::fs::write(mods.join("ok.jar"), b"jar").expect("inside jar");

        let client = reqwest::Client::new();
        let bad = resolve(
            &client,
            &ModSource::Bundled { file: "../escape.jar".into() },
            "26.1.2",
            &root,
        )
        .await;
        assert!(bad.is_err(), "traversal name must be rejected");

        let good = resolve(
            &client,
            &ModSource::Bundled { file: "ok.jar".into() },
            "26.1.2",
            &root,
        )
        .await
        .expect("resolve")
        .expect("present");
        assert_eq!(good.file, "ok.jar");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn a_failed_resolve_cannot_reuse_a_managed_path_outside_mods() {
        let root = scratch("managed-fallback");
        let previous = std::env::var_os("FULLMOON_DATA_ROOT");
        std::env::set_var("FULLMOON_DATA_ROOT", &root);
        let instance_id = "fallback";
        let mods = paths::instance_mods_dir(instance_id);
        std::fs::create_dir_all(&mods).expect("mods dir");
        let outside = mods.parent().unwrap().join("escape.jar");
        std::fs::write(&outside, b"jar").expect("outside jar");
        let managed = BTreeMap::from([(
            "fullmoon-client".to_string(),
            "../escape.jar".to_string(),
        )]);
        let result = sync(
            &reqwest::Client::new(),
            &root.join("missing-resources"),
            instance_id,
            "26.1.2",
            "fabric",
            &["fullmoon-client".to_string()],
            &managed,
            1,
        )
        .await;
        match previous {
            Some(v) => std::env::set_var("FULLMOON_DATA_ROOT", v),
            None => std::env::remove_var("FULLMOON_DATA_ROOT"),
        }
        assert!(result.is_err(), "fallback must not accept an out-of-folder managed jar");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn jar_file_names_stay_inside_the_mods_folder() {
        assert!(safe_jar_file("sodium-fabric-0.9.1+mc26.1.2.jar"));
        assert!(safe_jar_file("mod.jar"));
        assert!(!safe_jar_file("../escape.jar"));
        assert!(!safe_jar_file("..\\escape.jar"));
        assert!(!safe_jar_file("/etc/cron.d/evil.jar"));
        assert!(!safe_jar_file("sub/dir.jar"));
        assert!(!safe_jar_file("mod.zip"));
        assert!(!safe_jar_file(""));
        assert!(!safe_jar_file(".jar"));
        assert!(!safe_jar_file(".."));
    }

    #[test]
    fn modrinth_picks_only_safe_file_names() {
        let mk = |filename: &str, primary: bool| MrFile {
            url: format!("https://cdn.example/{filename}"),
            filename: filename.to_string(),
            primary,
            hashes: MrHashes { sha1: None },
            size: 1,
        };
        let files = vec![mk("../evil.jar", true), mk("good.jar", false)];
        assert_eq!(
            choose_jar(&files).map(|f| f.filename.as_str()),
            Some("good.jar")
        );
        let files = vec![mk("../evil.jar", true)];
        assert!(choose_jar(&files).is_none());
    }

    #[test]
    fn fabric_and_iris_loader_queries_match_modrinth() {
        assert_eq!(modrinth_loaders_query(&["fabric"]), "%5B%22fabric%22%5D");
        assert_eq!(modrinth_loaders_query(&["iris"]), "%5B%22iris%22%5D");
    }

    #[test]
    fn iris_stays_off_until_it_is_managed() {
        let mut st = InstanceModState::default();
        seed_default_off(&mut st);
        st.defaults_seeded = true;
        assert!(st.disabled.iter().any(|id| id == "iris"));
        assert!(!st.disabled.iter().any(|id| id == "sodium"));
        st.disabled.retain(|id| id != "iris");
        // a later read must not put Iris back after the user turned it on
        if !st.defaults_seeded {
            seed_default_off(&mut st);
        }
        assert!(!st.disabled.iter().any(|id| id == "iris"));
    }
}
