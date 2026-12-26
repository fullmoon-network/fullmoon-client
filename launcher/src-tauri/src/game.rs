//! Game profiles and OS-level discovery.
//!
//! Nothing in this module reads another process's memory, injects code, hooks a
//! graphics/input API or touches network packets. Process names come from the OS
//! process table, and a window title comes from the window manager. That keeps
//! PUBG capture compatible with BattlEye's "external, non-invasive" boundary.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameKind {
    Minecraft,
    Pubg,
}

impl Default for GameKind {
    fn default() -> Self {
        Self::Minecraft
    }
}

impl GameKind {
    pub fn id(self) -> &'static str {
        match self {
            Self::Minecraft => "minecraft",
            Self::Pubg => "pubg",
        }
    }

    /// Human name for logs and the platform capture property list. This is not
    /// the player-facing badge copy; that lives in the i18n dictionaries.
    pub fn name(self) -> &'static str {
        match self {
            Self::Minecraft => "Minecraft",
            Self::Pubg => "PUBG",
        }
    }

    pub fn window_markers(self) -> &'static [&'static str] {
        match self {
            Self::Minecraft => &["minecraft"],
            Self::Pubg => &["pubg", "tslgame", "playerunknown"],
        }
    }

    pub fn window_matches(self, text: &str) -> bool {
        let low = text.to_ascii_lowercase();
        self.window_markers().iter().any(|m| low.contains(m))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedGame {
    pub kind: GameKind,
    pub pid: u32,
    pub title: Option<String>,
}

fn executable_basename(raw: &str) -> String {
    raw.trim_matches('"')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(raw)
        .to_ascii_lowercase()
}

fn process_matches(kind: GameKind, comm: &str, cmdline: &str) -> bool {
    let exe = executable_basename(comm);
    let cmd = cmdline.to_ascii_lowercase();
    match kind {
        GameKind::Pubg => {
            matches!(
                exe.as_str(),
                "tslgame.exe" | "tslgame-win64-shipping.exe" | "tslgame"
            ) || cmd.contains("tslgame.exe")
                || cmd.contains("tslgame-win64-shipping.exe")
        }
        GameKind::Minecraft => {
            exe.contains("minecraft")
                || ((exe == "java" || exe == "java.exe" || exe == "javaw.exe")
                    && (cmd.contains("minecraft") || cmd.contains("net.fabricmc")))
        }
    }
}

/// A stable preference order: when the PUBG bootstrap and shipping processes
/// are both present, capture the shipping process that owns the game window.
fn prefers(kind: GameKind, candidate: &ProcessEntry, current: &ProcessEntry) -> bool {
    if kind != GameKind::Pubg {
        return false;
    }
    let rank = |name: &str| {
        let name = name.to_ascii_lowercase();
        if name.contains("shipping") {
            2
        } else if name == "tslgame.exe" {
            1
        } else {
            0
        }
    };
    rank(&candidate.comm) > rank(&current.comm)
}

#[derive(Debug, Clone)]
struct ProcessEntry {
    pid: u32,
    comm: String,
    cmdline: String,
}

#[cfg(target_os = "linux")]
fn process_table() -> Vec<ProcessEntry> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return out;
    };
    for entry in entries.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let comm = std::fs::read_to_string(entry.path().join("comm")).unwrap_or_default();
        let raw = std::fs::read(entry.path().join("cmdline")).unwrap_or_default();
        let cmdline = String::from_utf8_lossy(&raw).replace('\0', " ");
        if comm.trim().is_empty() && cmdline.trim().is_empty() {
            continue;
        }
        out.push(ProcessEntry {
            pid,
            comm: comm.trim().to_owned(),
            cmdline,
        });
    }
    out
}

#[cfg(windows)]
fn process_table() -> Vec<ProcessEntry> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is checked and closed before returning; the
    // entry size is initialised as the Win32 contract requires.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return out;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let end = entry
                    .szExeFile
                    .iter()
                    .position(|&c| c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let comm = String::from_utf16_lossy(&entry.szExeFile[..end]);
                out.push(ProcessEntry {
                    pid: entry.th32ProcessID,
                    cmdline: comm.clone(),
                    comm,
                });
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
    }
    out
}

#[cfg(not(any(target_os = "linux", windows)))]
fn process_table() -> Vec<ProcessEntry> {
    Vec::new()
}

pub fn detect_process(kind: GameKind) -> Option<u32> {
    let own = std::process::id();
    let mut best: Option<ProcessEntry> = None;
    for entry in process_table() {
        if entry.pid == own || !process_matches(kind, &entry.comm, &entry.cmdline) {
            continue;
        }
        if best.as_ref().is_none_or(|current| prefers(kind, &entry, current)) {
            best = Some(entry);
        }
    }
    best.map(|e| e.pid)
}

#[cfg(windows)]
fn title_for_pid(target: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };

    struct Search {
        pid: u32,
        title: Option<String>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, param: LPARAM) -> i32 {
        // SAFETY: EnumWindows hands back the pointer we supplied below.
        let search = &mut *(param as *mut Search);
        if IsWindowVisible(hwnd) == 0 {
            return 1;
        }
        let mut pid = 0_u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != search.pid {
            return 1;
        }
        let mut buf = [0_u16; 512];
        let len = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            if !title.trim().is_empty() {
                search.title = Some(title);
                return 0;
            }
        }
        1
    }

    let mut search = Search { pid: target, title: None };
    // SAFETY: the callback only lives for the synchronous EnumWindows call and
    // receives a valid pointer to `search`.
    unsafe {
        EnumWindows(Some(visit), &mut search as *mut Search as LPARAM);
    }
    search.title
}

#[cfg(not(windows))]
fn title_for_pid(_target: u32) -> Option<String> {
    None
}

pub fn detect(kind: GameKind) -> Option<DetectedGame> {
    let pid = detect_process(kind)?;
    let title = title_for_pid(pid).filter(|title| kind.window_matches(title));
    Some(DetectedGame { kind, pid, title })
}

/// The external-game watcher only needs PUBG. Minecraft is launched by this
/// launcher and its PID is known at spawn time, avoiding any Java false match.
pub fn detect_external() -> Option<DetectedGame> {
    detect(GameKind::Pubg)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_use_os_level_identity_only() {
        assert_eq!(GameKind::default(), GameKind::Minecraft);
        assert_eq!(GameKind::Pubg.id(), "pubg");
        assert!(GameKind::Pubg.window_matches("PUBG: BATTLEGROUNDS"));
        assert!(GameKind::Pubg.window_matches("TslGame"));
        assert!(!GameKind::Pubg.window_matches("Minecraft 26.1.2"));
        assert!(GameKind::Minecraft.window_matches("Minecraft 26.1.2"));
        assert!(process_matches(GameKind::Pubg, "TslGame.exe", ""));
        assert!(process_matches(GameKind::Pubg, "", r"C:\Games\TslGame.exe -launch"));
        assert!(!process_matches(GameKind::Pubg, "explorer.exe", ""));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn detects_a_tslgame_process_from_proc_without_touching_it() {
        use std::os::unix::fs::symlink;
        let dir = std::env::temp_dir().join(format!(
            "fullmoon-pubg-proc-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let link = dir.join("TslGame.exe");
        symlink("/bin/sleep", &link).unwrap();
        let mut child = std::process::Command::new(&link)
            .arg("20")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn harmless sleep named TslGame.exe");
        let found = (0..40)
            .find_map(|_| {
                if detect_process(GameKind::Pubg) == Some(child.id()) {
                    Some(true)
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(25));
                    None
                }
            })
            .unwrap_or(false);
        let _ = child.kill();
        let _ = child.wait();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(found, "the OS process table should expose pid {}", child.id());
    }
}
