/* BattlEye 100% non-invasive boundary guard.
 *
 * This reads the real launcher tree (Rust core, build script, Cargo manifest,
 * Tauri config and webview) instead of synthetic fixtures: the boundary is a
 * property of the code we ship. It fails if a change adds process-memory
 * access, API/graphics hooking or DLL loading/injection, lets PUBG select OBS
 * game_capture, or enables an invasive windows-sys feature. */
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { relative, join } from "node:path";
import { fileURLToPath } from "node:url";
import test from "node:test";

const launcherRoot = fileURLToPath(new URL("../", import.meta.url));
const rustRoot = join(launcherRoot, "src-tauri", "src");

function walk(dir: string, match: (name: string) => boolean, out: string[] = []): string[] {
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    if (entry.name === "node_modules" || entry.name === "dist" || entry.name === "target") continue;
    const path = join(dir, entry.name);
    if (entry.isDirectory()) walk(path, match, out);
    else if (match(entry.name)) out.push(path);
  }
  return out;
}

const rel = (path: string) => relative(launcherRoot, path);

/* Strip comments so safety prose that names the blocked APIs is not mistaken
   for a use of them; newlines stay put. */
function codeOnly(source: string): string {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, (match) => match.replace(/[^\n]/g, " "))
    .replace(/\/\/[^\n]*/g, "");
}

/* Rust unit tests live in a terminal `#[cfg(test)] mod tests { ... }` block and
   legitimately spell the blocked names in their assertions. */
function rustProduction(source: string): string {
  const index = source.search(/#\[cfg\(test\)\]\s*mod\s+tests\s*\{/);
  return codeOnly(index === -1 ? source : source.slice(0, index));
}

const FORBIDDEN_NATIVE_APIS = [
  "ReadProcessMemory",
  "WriteProcessMemory",
  "OpenProcess",
  "VirtualAlloc",
  "VirtualAllocEx",
  "VirtualProtect",
  "VirtualProtectEx",
  "CreateRemoteThread",
  "CreateRemoteThreadEx",
  "NtCreateThreadEx",
  "NtOpenProcess",
  "NtReadVirtualMemory",
  "NtWriteVirtualMemory",
  "ZwReadVirtualMemory",
  "SetWindowsHookEx",
  "CallNextHookEx",
  "SetWinEventHook",
  "GetAsyncKeyState",
  "ptrace",
  "process_vm_readv",
  "process_vm_writev",
  "PTRACE_ATTACH",
  "LoadLibrary",
  "GetProcAddress",
  "dlopen",
  "dlsym",
  "libloading",
  "minhook",
  "detour",
  "retour",
  "frida",
  "hudhook",
] as const;
const FORBIDDEN_NATIVE_RE = new RegExp(
  `\\b(?:${FORBIDDEN_NATIVE_APIS.join("|")})\\b`,
);
const PROC_MEM_RE = /\/proc\/[^\s"')]*\/(?:mem|maps)\b/;

function assertNonInvasive(path: string, source: string, rust = true): void {
  const code = rust ? rustProduction(source) : codeOnly(source);
  const hit = code.match(FORBIDDEN_NATIVE_RE) ?? code.match(PROC_MEM_RE);
  assert.equal(hit, null, `${rel(path)} uses a forbidden invasive API: ${hit?.[0]}`);
}

test("the launcher source contains no memory-read, hooking or DLL-injection API", () => {
  const rustFiles = walk(rustRoot, (name) => name.endsWith(".rs"));
  const webFiles = walk(join(launcherRoot, "src"), (name) => /\.(ts|tsx|js|jsx)$/.test(name));
  const buildScript = join(launcherRoot, "src-tauri", "build.rs");
  assert.ok(rustFiles.length >= 35, `only ${rustFiles.length} Rust files scanned`);
  assert.ok(webFiles.length >= 40, `only ${webFiles.length} web files scanned`);

  const rustBytes = rustFiles.reduce((n, path) => n + readFileSync(path).length, 0);
  assert.ok(rustBytes > 750_000, `Rust scan was unexpectedly small (${rustBytes} bytes)`);

  for (const path of [...rustFiles, buildScript]) {
    assertNonInvasive(path, readFileSync(path, "utf8"));
  }
  for (const path of webFiles) {
    assertNonInvasive(path, readFileSync(path, "utf8"), false);
  }
});

test("the native manifest never enables memory, threading or loader APIs", () => {
  const cargo = readFileSync(join(launcherRoot, "src-tauri", "Cargo.toml"), "utf8");
  const win = cargo.split("\n").find((line) => /^\s*windows-sys\s*=/.test(line));
  assert.ok(win, "windows-sys dependency is missing");
  const features = [...win.matchAll(/"([^"]+)"/g)]
    .map((match) => match[1] ?? "")
    .filter((feature) => feature.startsWith("Win32_"));
  const allowed = new Set([
    "Win32_Foundation",
    "Win32_Storage_FileSystem",
    "Win32_System_SystemInformation",
    "Win32_System_Diagnostics_ToolHelp",
    "Win32_UI_WindowsAndMessaging",
  ]);
  assert.ok(features.length >= 4, "the metadata-only windows-sys features are missing");
  for (const feature of features) {
    assert.ok(allowed.has(feature), `windows-sys feature outside the metadata set: ${feature}`);
  }

  for (const crate of [
    "libloading",
    "detour",
    "retour",
    "frida",
    "hudhook",
    "minhook",
    "winapi",
    "windows",
    "d3d11",
    "obfstr",
    "memlib",
    "read-process-memory",
  ]) {
    const name = crate.replace("-", "[-_]");
    assert.doesNotMatch(
      cargo,
      new RegExp(`^\\s*${name}\\s*=`, "mi"),
      `${crate} must not be a native dependency`,
    );
  }
  assert.doesNotMatch(
    cargo,
    /Win32_System_Memory|Win32_System_Threading|Win32_System_Diagnostics_Debug|Win32_System_LibraryLoader/i,
  );
});

test("PUBG capture profiles and event readers never hook or inject the game", () => {
  const rustFiles = walk(rustRoot, (name) => name.endsWith(".rs"));
  for (const path of rustFiles) {
    if (path.endsWith("recorder.rs")) continue;
    const code = rustProduction(readFileSync(path, "utf8"));
    assert.doesNotMatch(
      code,
      /game_capture|d3d11|window_capture|graphics_capture/i,
      `${rel(path)} references an invasive capture input`,
    );
  }

  const recorder = rustProduction(readFileSync(join(rustRoot, "recorder.rs"), "utf8"));
  const profile = recorder.match(/fn capture_profile\(kind: GameKind\)[\s\S]*?\n}\n/)?.[0] ?? "";
  assert.ok(profile.length > 0, "capture_profile is missing");
  const pubgLines = profile.split("\n").filter((line) => line.includes("GameKind::Pubg"));
  assert.ok(pubgLines.length > 0, "the PUBG capture profile arm is missing");
  for (const line of pubgLines) {
    assert.doesNotMatch(
      line,
      /game_capture|d3d11|window_capture|graphics_capture/i,
      `PUBG profile chose an invasive input: ${line.trim()}`,
    );
  }
  assert.match(pubgLines.join("\n"), /monitor_capture/, "Windows PUBG capture must stay external monitor_capture");
  const minecraftStart = profile.indexOf("GameKind::Minecraft");
  const pubgStart = profile.indexOf("GameKind::Pubg");
  assert.ok(minecraftStart >= 0 && pubgStart > minecraftStart, "the game profile arms are out of order");
  assert.match(
    profile.slice(minecraftStart, pubgStart),
    /game_capture/,
    "only the launcher-spawned JVM may use game_capture",
  );
  assert.doesNotMatch(profile.slice(pubgStart), /game_capture/);

  const events = rustProduction(readFileSync(join(rustRoot, "pubg_events.rs"), "utf8"));
  for (const reader of ["x11grab", "gdigrab", "wlr-screencopy"]) {
    assert.ok(events.includes(reader), `PUBG screen reader is missing ${reader}`);
  }
  assert.doesNotMatch(events, /game_capture|d3d11|window_capture|graphics_capture|inject/i);
});

test("the build script and bundled resources stay free of native hook payloads", () => {
  const build = codeOnly(readFileSync(join(launcherRoot, "src-tauri", "build.rs"), "utf8"));
  assert.match(build, /tauri_build::build\(\)/);
  assert.doesNotMatch(build, /Command::new|bindgen|cmake|cc::|napi/i);
  assert.doesNotMatch(build, FORBIDDEN_NATIVE_RE);

  const config = readFileSync(join(launcherRoot, "src-tauri", "tauri.conf.json"), "utf8");
  assert.doesNotMatch(config, /\.(dll|so|dylib)\b/i, "no native library may be bundled as a resource");
});
