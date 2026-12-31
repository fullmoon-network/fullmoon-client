//! Parse PUBG's locally stored replay metadata. The game writes these files
//! itself; reading them is ordinary filesystem I/O and never touches the running
//! game process.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    time::SystemTime,
};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayMeta {
    pub map: Option<String>,
    pub game_mode: Option<String>,
    pub kills: Option<u32>,
    pub rank: Option<u32>,
    pub total_players: Option<u32>,
    pub match_id: Option<String>,
    pub started_at_utc: Option<String>,
}

impl ReplayMeta {
    fn score(&self) -> usize {
        self.map.is_some() as usize
            + self.game_mode.is_some() as usize
            + self.kills.is_some() as usize
            + self.rank.is_some() as usize
            + self.total_players.is_some() as usize
            + self.match_id.is_some() as usize
    }

    fn merge_missing(&mut self, other: ReplayMeta) {
        macro_rules! fill {
            ($field:ident) => {
                if self.$field.is_none() {
                    self.$field = other.$field;
                }
            };
        }
        fill!(map);
        fill!(game_mode);
        fill!(kills);
        fill!(rank);
        fill!(total_players);
        fill!(match_id);
        fill!(started_at_utc);
    }
}

pub fn canonical_map(raw: &str) -> String {
    let text = raw.trim();
    let low = text.to_ascii_lowercase();
    let known = [
        ("erangel", "Erangel"),
        ("miramar", "Miramar"),
        ("taego", "Taego"),
        ("sanhok", "Sanhok"),
        ("vikendi", "Vikendi"),
        ("karakin", "Karakin"),
        ("paramo", "Paramo"),
        ("deston", "Deston"),
        ("rondo", "Rondo"),
        ("haven", "Haven"),
        ("camp jackal", "Training"),
        ("training", "Training"),
        ("에란겔", "Erangel"),
        ("미라마", "Miramar"),
        ("태이고", "Taego"),
        ("사녹", "Sanhok"),
        ("비켄디", "Vikendi"),
        ("카라킨", "Karakin"),
        ("파라모", "Paramo"),
        ("데스턴", "Deston"),
        ("론도", "Rondo"),
        ("헤이븐", "Haven"),
    ];
    for (needle, name) in known {
        if low.contains(needle) || text.contains(needle) {
            return name.to_owned();
        }
    }
    text.chars().take(60).collect()
}

pub fn canonical_mode(raw: &str) -> String {
    let text = raw.trim();
    let low = text.to_ascii_lowercase();
    let fpp = low.contains("fpp") || low.contains("first person");
    let tpp = low.contains("tpp") || low.contains("third person");
    for team in ["squad", "duo", "solo", "1man", "1-man"] {
        if low.contains(team) {
            let base = if team == "1man" || team == "1-man" { "solo" } else { team };
            return match (fpp, tpp) {
                (true, _) => format!("{base}-fpp"),
                _ => base.to_owned(),
            };
        }
    }
    if low == "fpp" {
        return "squad-fpp".into();
    }
    if low == "tpp" {
        return "squad".into();
    }
    text.chars().take(40).collect()
}

fn known_number(value: &Value) -> Option<u32> {
    match value {
        Value::Number(n) => n.as_u64().and_then(|v| u32::try_from(v).ok()),
        Value::String(s) => s.trim().trim_end_matches('.').parse().ok(),
        _ => None,
    }
}

fn known_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => {
            let t = s.trim();
            (!t.is_empty()).then(|| t.to_owned())
        }
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn find<'a>(value: &'a Value, keys: &[&str], depth: usize) -> Option<&'a Value> {
    if depth > 5 {
        return None;
    }
    let object = value.as_object()?;
    for (key, child) in object {
        if keys.iter().any(|want| key.eq_ignore_ascii_case(want)) {
            return Some(child);
        }
    }
    // PUBG replay summaries often wrap the same fields in match/player/result
    // objects. Looking a bounded depth deeper keeps the parser useful across
    // game versions without wandering through an entire replay tree.
    for child in object.values() {
        if child.is_object() {
            if let Some(hit) = find(child, keys, depth + 1) {
                return Some(hit);
            }
        }
    }
    None
}

fn from_json(value: &Value) -> ReplayMeta {
    let map = find(value, &["mapName", "map", "mapId", "MapName"], 0)
        .and_then(known_text)
        .map(|s| canonical_map(&s))
        .filter(|s| !s.is_empty());
    let game_mode = find(value, &["gameMode", "matchMode", "mode", "GameMode"], 0)
        .and_then(known_text)
        .map(|s| canonical_mode(&s))
        .filter(|s| !s.is_empty());
    let kills = find(
        value,
        &["kills", "killCount", "playerKills", "myKills", "Kills"],
        0,
    )
    .and_then(known_number);
    let rank = find(
        value,
        &[
            "winPlace",
            "rank",
            "place",
            "teamRank",
            "finalRank",
            "placement",
            "WinPlace",
        ],
        0,
    )
    .and_then(known_number)
    .filter(|v| (1..=200).contains(v));
    let total_players = find(
        value,
        &["totalPlayers", "playerCount", "players", "maxPlayers", "TotalPlayers"],
        0,
    )
    .and_then(known_number)
    .filter(|v| (1..=200).contains(v));
    let match_id = find(
        value,
        &["matchId", "match_id", "MatchId", "matchID"],
        0,
    )
    .and_then(known_text);
    let started_at_utc = find(
        value,
        &[
            "matchStartTime",
            "startedAt",
            "startTime",
            "startTimeUtc",
            "timestamp",
        ],
        0,
    )
    .and_then(known_text);
    ReplayMeta {
        map,
        game_mode,
        kills,
        rank,
        total_players,
        match_id,
        started_at_utc,
    }
}

/// Pull every balanced JSON object out of arbitrary replay bytes. The input is
/// bounded by the caller, so this stays linear and never interprets the binary
/// replay payload.
fn json_objects(text: &[u8]) -> Vec<Value> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    let limit = 512 * 1024;
    for (i, &byte) in text.iter().enumerate() {
        if let Some(s) = start {
            if quoted {
                if escaped {
                    escaped = false;
                } else if byte == b'\\' {
                    escaped = true;
                } else if byte == b'"' {
                    quoted = false;
                }
            } else {
                match byte {
                    b'"' => quoted = true,
                    b'{' => depth += 1,
                    b'}' => {
                        depth = depth.saturating_sub(1);
                        if depth == 0 {
                            if let Ok(value) = serde_json::from_slice::<Value>(&text[s..=i]) {
                                out.push(value);
                            }
                            start = None;
                        }
                    }
                    _ => {}
                }
            }
            if depth > 0 && i - s > limit {
                start = None;
                depth = 0;
                quoted = false;
                escaped = false;
            }
        } else if byte == b'{' {
            start = Some(i);
            depth = 1;
            quoted = false;
            escaped = false;
        }
    }
    out
}

fn ascii_from_utf16le(bytes: &[u8]) -> Vec<u8> {
    let pairs = bytes.len() / 2;
    let mut out = Vec::with_capacity(pairs);
    for pair in bytes.chunks_exact(2) {
        let code = u16::from_le_bytes([pair[0], pair[1]]);
        if code == 0 {
            out.push(b' ');
        } else if code < 128 {
            out.push(code as u8);
        } else {
            out.push(b'?');
        }
    }
    out
}

fn text_field(line: &str, keys: &[&str]) -> Option<String> {
    let line = line.trim().trim_start_matches(['{', ',', ' ']);
    for key in keys {
        let lower = line.to_ascii_lowercase();
        let needle = key.to_ascii_lowercase();
        let Some(at) = lower.find(&needle) else {
            continue;
        };
        let mut rest = line[at + key.len()..].trim_start();
        if let Some(after) = rest.strip_prefix('"') {
            rest = after;
        }
        rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix(['=', ':']) else {
            continue;
        };
        let raw = rest.trim_start().trim_end_matches([',', '}', ';']);
        let raw = raw.strip_prefix('"').unwrap_or(raw);
        let raw = raw.strip_suffix('"').unwrap_or(raw).trim();
        if !raw.is_empty() {
            return Some(raw.chars().take(120).collect());
        }
    }
    None
}

fn from_key_values(text: &str) -> ReplayMeta {
    let mut meta = ReplayMeta::default();
    for line in text.lines() {
        if meta.map.is_none() {
            meta.map = text_field(line, &["MapName", "mapName", "map"])
                .map(|v| canonical_map(&v))
                .filter(|v| !v.is_empty());
        }
        if meta.game_mode.is_none() {
            meta.game_mode = text_field(line, &["GameMode", "gameMode", "matchMode"])
                .map(|v| canonical_mode(&v))
                .filter(|v| !v.is_empty());
        }
        if meta.kills.is_none() {
            meta.kills = text_field(line, &["Kills", "kills", "killCount"])
                .and_then(|v| v.parse().ok());
        }
        if meta.rank.is_none() {
            meta.rank = text_field(line, &["WinPlace", "winPlace", "rank"])
                .and_then(|v| v.parse().ok())
                .filter(|v: &u32| (1..=200).contains(v));
        }
        if meta.total_players.is_none() {
            meta.total_players = text_field(line, &["TotalPlayers", "totalPlayers", "playerCount"])
                .and_then(|v| v.parse().ok())
                .filter(|v: &u32| (1..=200).contains(v));
        }
        if meta.match_id.is_none() {
            meta.match_id = text_field(line, &["MatchId", "matchId"]);
        }
    }
    meta
}

pub fn parse_replay_bytes(bytes: &[u8]) -> Option<ReplayMeta> {
    let utf8 = String::from_utf8_lossy(bytes);
    let utf16 = ascii_from_utf16le(bytes);
    let utf16_text = String::from_utf8_lossy(&utf16);
    let mut best = ReplayMeta::default();
    for text in [utf8.as_bytes(), utf16.as_slice()] {
        for value in json_objects(text) {
            let candidate = from_json(&value);
            // A replay splits header (map/mode/matchId) and summary
            // (kills/rank) into separate objects. Keep the richer one and
            // fill whatever it lacks from the others instead of discarding a
            // same-scoring summary.
            if candidate.score() > best.score() {
                let mut merged = candidate;
                merged.merge_missing(best);
                best = merged;
            } else {
                best.merge_missing(candidate);
            }
        }
    }
    for text in [&*utf8, &*utf16_text] {
        let kv = from_key_values(text);
        best.merge_missing(kv);
    }
    (best.score() > 0).then_some(best)
}

fn replay_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Some(over) = std::env::var_os("FULLMOON_PUBG_REPLAY_DIR") {
        if !over.is_empty() {
            dirs.push(PathBuf::from(over));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        for leaf in ["Demos", "Replays", "Replay"] {
            dirs.push(
                PathBuf::from(&local)
                    .join("TslGame")
                    .join("Saved")
                    .join(leaf),
            );
        }
    }
    if let Some(data) = dirs::data_local_dir() {
        for leaf in ["Demos", "Replays", "Replay"] {
            dirs.push(data.join("TslGame").join("Saved").join(leaf));
        }
    }
    if let Some(home) = dirs::home_dir() {
        for leaf in ["Demos", "Replays", "Replay"] {
            dirs.push(home.join(".local/share/TslGame/Saved").join(leaf));
            dirs.push(
                home.join("Library/Application Support/TslGame/Saved")
                    .join(leaf),
            );
        }
    }
    dirs
}

fn replay_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .as_deref(),
        Some("replay" | "rofl" | "json")
    )
}

fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

fn sort_candidates(files: &mut [PathBuf]) {
    files.sort_by(|a, b| modified(b).cmp(&modified(a)).then_with(|| a.cmp(b)));
}

fn latest_in(dirs: &[PathBuf]) -> Option<PathBuf> {
    let mut files = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten().take(500) {
            let path = entry.path();
            if path.is_file() && replay_extension(&path) {
                files.push(path);
            }
        }
    }
    sort_candidates(&mut files);
    files.into_iter().next()
}

fn read_bounded(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    const HEAD: u64 = 4 * 1024 * 1024;
    const TAIL: u64 = 1024 * 1024;
    if len <= HEAD + TAIL {
        let mut bytes = Vec::with_capacity(len as usize);
        file.read_to_end(&mut bytes)?;
        return Ok(bytes);
    }
    let mut bytes = Vec::with_capacity((HEAD + TAIL) as usize + 1);
    file.by_ref().take(HEAD).read_to_end(&mut bytes)?;
    bytes.push(b'\n');
    file.seek(SeekFrom::Start(len - TAIL))?;
    file.by_ref().take(TAIL).read_to_end(&mut bytes)?;
    Ok(bytes)
}

pub fn load_latest_blocking(dirs: &[PathBuf]) -> Option<ReplayMeta> {
    let file = latest_in(dirs)?;
    let bytes = read_bounded(&file).ok()?;
    let mut meta = parse_replay_bytes(&bytes)?;
    if meta.match_id.is_none() {
        meta.match_id = file
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned);
    }
    Some(meta)
}

pub async fn load_latest() -> Option<ReplayMeta> {
    let dirs = replay_dirs();
    tokio::task::spawn_blocking(move || load_latest_blocking(&dirs))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "fullmoon-pubg-replay-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn canonical_names_cover_the_live_maps_and_modes() {
        assert_eq!(canonical_map("Erangel_Main"), "Erangel");
        assert_eq!(canonical_map("에란겔"), "Erangel");
        assert_eq!(canonical_map("Deston"), "Deston");
        assert_eq!(canonical_mode("Squad FPP"), "squad-fpp");
        assert_eq!(canonical_mode("duo-tpp"), "duo");
        assert_eq!(canonical_mode("solo-fpp"), "solo-fpp");
        assert_eq!(canonical_mode("custom"), "custom");
    }

    #[test]
    fn json_payload_inside_a_binary_replay_is_extracted() {
        let mut bytes = b"RREC\x00\x07".to_vec();
        bytes.extend_from_slice(
            br#"{"header":{"matchId":"match.bro.official.pc-2018-42","mapName":"Erangel","gameMode":"squad-fpp"}}
               {"summary":{"kills":7,"winPlace":3,"totalPlayers":64}}"#,
        );
        bytes.extend_from_slice(&[0, 1, 2, 3]);
        let meta = parse_replay_bytes(&bytes).expect("metadata");
        assert_eq!(meta.map.as_deref(), Some("Erangel"));
        assert_eq!(meta.game_mode.as_deref(), Some("squad-fpp"));
        assert_eq!(meta.kills, Some(7));
        assert_eq!(meta.rank, Some(3));
        assert_eq!(meta.total_players, Some(64));
        assert_eq!(
            meta.match_id.as_deref(),
            Some("match.bro.official.pc-2018-42")
        );
    }

    #[test]
    fn utf16le_metadata_from_unreal_is_decoded() {
        let text = r#"{"MapName":"Miramar","GameMode":"duo","Kills":4,"WinPlace":11,"MatchId":"m-u16"}"#;
        let mut bytes = Vec::new();
        for ch in text.encode_utf16() {
            bytes.extend_from_slice(&ch.to_le_bytes());
        }
        let meta = parse_replay_bytes(&bytes).expect("utf16 metadata");
        assert_eq!(meta.map.as_deref(), Some("Miramar"));
        assert_eq!(meta.game_mode.as_deref(), Some("duo"));
        assert_eq!(meta.kills, Some(4));
        assert_eq!(meta.rank, Some(11));
        assert_eq!(meta.match_id.as_deref(), Some("m-u16"));
    }

    fn set_modified(path: &Path, secs: u64) {
        std::fs::OpenOptions::new()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs))
            .unwrap();
    }

    #[test]
    fn key_value_and_sidecar_files_are_supported() {
        let meta = parse_replay_bytes(b"MapName=Taego\nGameMode=squad-fpp\nKills=2\nWinPlace=9\n")
            .unwrap();
        assert_eq!(meta.map.as_deref(), Some("Taego"));
        assert_eq!(meta.game_mode.as_deref(), Some("squad-fpp"));
        assert_eq!(meta.kills, Some(2));
        assert_eq!(meta.rank, Some(9));

        let dir = scratch("sidecar");
        let file = dir.join("match-abc.replay");
        std::fs::write(&file, b"RREC\x00opaque").unwrap();
        let json = dir.join("match-abc.json");
        std::fs::write(
            &json,
            br#"{"mapName":"Rondo","gameMode":"solo","kills":5,"rank":1,"totalPlayers":100}"#,
        )
        .unwrap();
        // Explicit timestamps avoid depending on the filesystem's mtime
        // resolution when the two files are written back-to-back.
        set_modified(&file, 1_700_000_000);
        set_modified(&json, 1_700_000_010);
        let loaded = load_latest_blocking(&[dir.clone()]).expect("latest replay");
        assert_eq!(loaded.map.as_deref(), Some("Rondo"));
        assert_eq!(loaded.match_id.as_deref(), Some("match-abc"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn equal_timestamps_break_ties_by_path_deterministically() {
        let dir = scratch("tiebreak");
        let replay = dir.join("match-abc.replay");
        let json = dir.join("match-abc.json");
        std::fs::write(&replay, b"RREC\x00opaque").unwrap();
        std::fs::write(
            &json,
            br#"{"mapName":"Rondo","gameMode":"solo","kills":5,"rank":1,"totalPlayers":100}"#,
        )
        .unwrap();
        set_modified(&replay, 1_700_000_100);
        set_modified(&json, 1_700_000_100);

        for order in [[&replay, &json], [&json, &replay]] {
            let mut files: Vec<PathBuf> = order.iter().map(|path| (*path).clone()).collect();
            sort_candidates(&mut files);
            assert_eq!(files.first(), Some(&json));
        }
        let loaded = load_latest_blocking(&[dir.clone()]).expect("tiebreak replay");
        assert_eq!(loaded.map.as_deref(), Some("Rondo"));
        assert_eq!(loaded.match_id.as_deref(), Some("match-abc"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_or_unrelated_bytes_are_not_mistaken_for_metadata() {
        assert!(parse_replay_bytes(b"RREC\x00\x01\x02").is_none());
        assert!(parse_replay_bytes(b"<html>not a replay</html>").is_none());
    }
}
