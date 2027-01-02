# Clips (capture, library, editor, clip SNS, Discord)

The **클립 / Clips** screen is the visible surface of the clip feature: it shows capture
status, saves the replay buffer on a button or hotkey, browses the local library, trims and
exports copies, and publishes a clip to the Fullmoon clip SNS with a share link that can be
handed to Discord. Capture, testing, and editing happen on the machine; a clip leaves the
machine only when the player explicitly publishes it.

## What the player does

1. **Play.** The capture engine starts with the game session and stops after it ends. The
   player configures nothing and never sees OBS, WebSocket, or ffmpeg terms in the UI.
2. **Save.** **지금 클립 저장** (or the global hotkey, `F8` by default) writes a clip and a
   thumbnail into the library. The hotkey works from any screen; the mod side shows a toast
   acknowledgement in-game, and the launcher toasts when the save came from another screen.
   When the capture-status poll is stale, the save button re-reads `clips_status` first and
   never calls `clips_save` from the last-known replay flag alone. A successful manual
   capture toggle returns a fresh status straight from the core, so it clears the stale
   banner immediately instead of waiting for the next 2.5 s poll.
3. **Browse.** Cards show the stored thumbnail (or a generated cover), duration, local
   timestamp, size, and the first event kind. Actions are edit/trim, reveal in the folder,
   and delete. Delete is held while an upload for that clip is still in the queue.
4. **Trim & copy.** The editor previews the clip, draws server-marked events on the
   timeline (clicking a marker seeks there), and trims between 0.25 s and 600 s; **copy** and
   **share** both stay disabled outside that range. The **copy**
   action encodes a new file at the chosen target size (8/10/25/300 MB) and codec
   (H.264/HEVC/AV1, H.264 High CRF 20 preset medium, HEVC fast, AV1 cpu-used 7, AAC 112 kbps
   stereo, `+faststart`) and registers it in the library. The master is never modified.
5. **Publish to the clip SNS.** **클립 SNS에 공유** opens the publish form (title ≤ 80, server
   1–40, world 1–60; empty title becomes the site's automatic title) and requires a
   connected upload token. A background queue encodes the trimmed range from the master,
   uploads it, and shows progress. Publishing always produces an H.264 copy with the 300 MB
   budget (the editor's size/codec selectors apply to the local copy), re-encoding after a
   413 with a smaller budget instead of touching the master.
6. **Share.** Once the upload is confirmed the queue shows the public link with **링크 복사**,
   **Discord**, and **게시물 열기**. **Discord** copies the link and opens Discord's direct
   messages so the player pastes it into the chat; the launcher does not post through a bot.
   If the clipboard is refused, the link field is focused and fully selected so the manual
   copy instruction can be followed immediately.

## Capture engine (zero setup)

- The launcher provisions its own capture runtime under `<data root>/obs`: a portable OBS
  (Windows `studio-32.0.4`, archive SHA-256 pinned in `portable.rs`), a generated WebSocket
  password and a non-default port (starting at 4466, 20 attempts) stored in
  `<data root>/obs/runtime.json`, its own `fullmoon` profile and scene collection, and a
  child-only config-root environment variable. OBS runs with `--multi`, so an installed
  OBS, Dor, or Outplayed session is untouched. The credentials are never logged, printed by
  `Debug`, or sent over IPC.
- Encoder selection prefers hardware encoders (NVENC/AMF/QSV/VideoToolbox/VA-API) when the
  engine is present, and limits background encoding to 2 threads while the game is active.
- On Linux without an `obs` engine (or with no hardware encoder), the built-in `xreplay`
  path captures only the launched game window: closed 1-second GOPs in RAM via X11, or an
  `xdg-desktop-portal` ScreenCast (PipeWire) on Wayland-only sessions. Game audio is captured
  from the PulseAudio/PipeWire monitor source (or ALSA `default`) when one is available and
  falls back to video-only, never to a microphone or desktop audio source.
- A cancelled Wayland screen-share prompt is treated as a decision: the launcher stops
  retrying, explains what happened, and waits for the next game start or an explicit
  **캡처 시작** press. A Wayland-only session without a portal points at the portal prompt or
  an X11 session instead of blaming the network.
- Manual and automatic saves share one in-flight boundary. A manual save that overlaps an
  automatic burst save joins the in-flight capture instead of failing as busy, while an
  automatic burst save only coalesces with a clip whose captured end reaches the event. A
  save that started before the event therefore cannot suppress its clip.
- The Clips screen polls `clips_status` every 2.5 s and updates the engine/buffer/hotkey
  badges and the status message (`idle`, `preparing`, `wayland`, `wayland-cancelled`,
  `retry`).

## Where things live

- **Clips:** `<data root>/clips/` — master video files (mp4, webm, mkv, mov, m4v, flv, avi,
  ts), `index.json` (newest first), and `thumbs/` (JPEG/PNG/WebP covers).
- **Clip settings:** `<data root>/clips/settings.json` — `enabled`, `automatic`, `hotkey`,
  kept separate from the main launcher settings so clip work never rewrites that file. The
  native model also carries `obsUrl`, `obsPassword`, and `ffmpegPath`; those stay in the
  core process. `clips_settings_get`/`clips_settings_set` return only the three UI-facing
  fields (`ClipSettingsView` in Rust, rebuilt through a whitelist in the webview adapter).
- **Capture runtime:** `<data root>/obs/` — `runtime.json` (port + generated password), the
  isolated OBS config root, and the `xreplay` inbox for one-second segments. Temporary
  encode scratch directories live under `<data root>/clips/.encode-*` and are removed on
  drop.
- **Upload token:** the OS credential vault (`dev.fullmoon.launcher.clips` / `upload`), not
  the clip settings file. Token shape (`fmc_` + 43 base64url characters) is validated before
  the blocking keyring call and again on the Rust side; the token is never returned to the
  webview, put in a toast, or written to logs. Disconnecting clears the vault entry for this
  device and does not revoke the site token.
- **Upload queue:** webview `localStorage` key `clips.uploads.v2` (jobs, states, errors,
  rejected metadata snapshots, rate-limit cooldown instants, confirmed share URLs). No file
  path in it is read from disk by the UI; the core resolves clips by index id.
- The webview has no filesystem access: thumbnails are read over IPC as `data:` URLs,
  previews come from the asset protocol after the core allows exactly that file, and every
  other operation takes a clip id or a bounded `Edit` — never a file path, codec name, or
  raw ffmpeg flag.

## Upload contract (clip SNS v2)

- **Endpoint:** `POST https://fullmoon.ink/api/clips` with `Authorization: Bearer fmc_…`.
  Redirects are refused; connect timeout is 10 s and the request timeout is 600 s.
- **Multipart order:** `meta` (JSON text) → `file` (`clip.mp4`, `video/mp4`) → optional
  `thumbnail` (`cover.jpg`, `image/jpeg`, skipped when larger than 5 MiB).
- **`meta` JSON:** `{"game":"minecraft","server","world","title","durationS","events":[{"kind","offsetS"}]}`.
  Events inside the trim range are rebased to the trim start and capped at 50. Bounds match
  the server: `server` trimmed 1–40, `world` trimmed 1–60, `title` trimmed ≤ 80 (empty means
  automatic title), `0 < durationS ≤ 600`, `events ≤ 50`, event `kind` non-blank, event
  offset within `0 … durationS + 0.5`. Lengths are counted in UTF-16 code units on both
  sides. `zone`, `gameMode`, `clipStartUtc`, and event `label` are optional for Minecraft
  and are not sent by the launcher.
- **Video:** always re-encoded from the master into a temporary file with the H.264 path
  described above, at most 1920 wide and at most 1080 high, 300 MB budget (2-pass when the
  bitrate is below 6000 kbps). The upload is refused locally above 300 MiB. The master is
  only read; a failed or cancelled attempt deletes only the derived file. A thumbnail for
  the post is captured from the trimmed output at half its duration — never the master's
  thumbnail, which could show a trimmed-out frame.
- **Response:** `201 {"clip":{"id":"clp_<16 hex>"}}` becomes
  `https://fullmoon.ink/clips/clp_<16 hex>`. Status mapping: 401 → `token`, 413 → `limit`,
  429 → `rate` (cooldown from `Retry-After` seconds, clamped 1..600, or 60 s when absent),
  400/415 → `metadata`, 503 → `unavailable`, anything else (or a transport failure) →
  `network`. Response bodies and server error text are never shown to the player.
- **Concurrency & cancellation:** the core allows one transfer at a time and rejects a
  second with `busy`; cancellation targets the attempt id, so a late cancel cannot stop the
  next job. The token is re-read from the vault after encoding and the upload aborts with
  `token` if it changed mid-flight. Dropping the transfer kills the encoder child and
  removes derived files.
- **Queue rules:** only an explicit action starts an attempt. After a crash or app restart
  an in-flight job comes back as `failed`/`interrupted` and is never automatically re-posted;
  a deliberate cancellation stays `cancelled`. A job becomes `done` only with a URL matching
  `https://fullmoon.ink/clips/clp_<16 hex>`. Retrying a `limit` failure shrinks the cap
  (300 → 25 → 10 → 8 MB) and re-encodes from the master; retrying `token`/`vault` first asks
  the player to reconnect. A `metadata` job stores the rejected `server`/`world`/`title`
  snapshot: retrying the same fields stays blocked, while the row's inline editor can amend
  those fields (UTF-16 bounds 1–40 / 1–60 / ≤ 80, title empty for automatic) and retry
  without dismissing the row. A `rate` job records `retryAt` and cannot be re-posted until
  that cooldown passes, including after a restart; the row's status counts down and the
  retry button enables when the cooldown ends. A pending job cannot be dismissed, and a
  failed/cancelled job keeps its clip's delete button held until it is dismissed so the
  queue never points at a deleted master.

## Discord

- There is no webhook or bot token in the launcher. After the clip SNS returns a share URL,
  **Discord** copies that URL to the clipboard and opens `https://discord.com/channels/@me`;
  the player chooses the chat and pastes. If opening Discord fails, the link is already on
  the clipboard and the toast says so. **링크 복사** copies without opening anything, and
  **게시물 열기** opens the public post in the default browser (with a localized error toast
  if the browser cannot be opened).

## Storage management and event library

- Settings default to `maxStorageGb: 10` (decimal GB), `retentionDays: 30` and
  `autoTrimEvents: true`. Existing settings and clip indexes migrate with these
  defaults and `pinned: false`; native capture wiring is still not sent to the webview.
  Limits are editable in the clip settings (0.1–10000 GB and 1–36500 days).
- The gallery header shows actual indexed video and thumbnail usage, protected
  bytes, an over-limit explanation, and a confirmed **Clean up old clips** action.
  The lock on each card moves it into **Archive** without copying the file.
  Unpin explicitly before deleting a locked clip.
- Cleanup runs after a save, on policy changes, when upload references synchronize
  at startup/change, and hourly. It waits for the first upload-queue synchronization
  after startup to avoid racing legacy browser-only queue references. Expired clips
  are eligible regardless of quota; otherwise oldest-first deletion stops at the
  limit. Pinned clips, unfinished upload references (including failed/cancelled rows
  until removed), active transfers, exports and event-extraction masters are excluded.
  Protection is persisted as `clips/upload-holds.json`; unreadable protection fails
  closed. All index/pin/delete/cleanup mutations share the same native lock. Only
  indexed videos and thumbnails are counted or deleted; temporary files, settings,
  credentials and files outside the canonical clip directory are never swept.
- New replay saves with markers automatically schedule single-threaded,
  low-priority H.264/AAC event excerpts, independently of the capture-save result.
  Each interval is `[max(0, marker - 8s), min(duration, marker + 5s)]`.
  Audio is optional; invalid markers are ignored; output is an MP4 with rebased
  markers and `sourceClipId`. A failed encoder never replaces or unregisters the
  original, and partial encoder files are removed. The original still follows
  ordinary retention policy later (pin it to keep it indefinitely).
- **Extract events** on a marked source supports older recordings or retries.
  Extraction is serialized and repeat calls reuse the same source/marker IDs;
  excerpts are never recursively extracted. Normal manual exports keep the existing
  wait-for-game-idle policy; short event excerpts can encode during gameplay with
  one encoder/decoder thread and do not hold up capture saving.
- **All / Event clips / Manual clips / Archive** and the event-type selector compose
  as filters. Event clips include marked sources and extracted excerpts; manual
  means clips without markers or an event source. Archive overlaps either category.
  Empty filters have a dedicated empty state. Korean and English strings cover all
  controls and errors; raw native errors remain hidden.
- `clips://updated` refreshes the gallery after automatic extraction or cleanup. `clips://saved`
  retains its original capture-save meaning; excerpts do not trigger repeated save
  toasts.

## Privacy

- Local capture, thumbnails, exports, queue state, and settings never leave the machine.
- Only pressing **공개 게시** uploads: the trimmed H.264 MP4, one JPEG thumbnail, the metadata
  above, and the upload token to the fixed endpoint `https://fullmoon.ink/api/clips`. The
  publish form repeats that the chosen video, audio, place, and events become public and may
  be posted to Discord.
- Telemetry is unrelated to clips and off by default.

## IPC surface

`launcher/src/core/bindings.ts` is the frozen interface contract for the sixteen read/control
commands (implemented by the Rust core and by `MockCore` for browser builds):

| Command | Purpose |
| --- | --- |
| `clips_pin(id, pinned)` | persist the archive lock; pinned clips cannot be deleted or cleaned automatically |
| `clips_storage_stats()` | actual indexed video + thumbnail bytes, storage limit, protected bytes and clip count |
| `clips_cleanup()` | permanently remove expired clips, then oldest unprotected clips until under quota |
| `clips_extract_event_clips(id)` | non-destructive FFmpeg excerpts around each marker; reuses existing excerpts |
| `clips_upload_holds(ids)` | mirror all unfinished upload references to native storage before publishing or cleaning |
| `clips_list()` | list saved clips, newest first |
| `clips_status()` | capture engine state, replay buffer, hotkey registration, status message |
| `clips_save()` | save the replay buffer now; rejects with `failed` (the raw capture reason stays in the native log) |
| `clips_replay_start()` / `clips_replay_stop()` | start or pause the capture buffer |
| `clips_open(id)` / `clips_reveal(id)` | open a clip or reveal it in the file manager |
| `clips_delete(id)` | remove a clip, its thumbnail, and its index entry (busy while a transfer holds the master) |
| `clips_settings_get()` / `clips_settings_set(patch)` | read and write clip settings |
| `clips_thumbnail(id)` | the stored thumbnail as a `data:` URL, or `null` |

Six desktop-only commands are invoked through `launcher/src/core/video.ts` rather than the
mock contract, so a browser build never fakes an encode or an upload:

| Command | Purpose |
| --- | --- |
| `clips_preview(id)` | allow exactly this master in the asset protocol and return its URL |
| `clips_preview_proxy(id)` | serve the cached VP8/Opus preview as raw IPC bytes so WebKitGTK can play it as a Blob URL |
| `clips_export(edit)` | encode a trimmed copy, register it in the library, return the new `Clip` |
| `clips_connection(token?)` | read, replace, or clear the vault token; returns whether one is stored |
| `clips_publish(job, publication, progress)` | encode and upload one job; streams 0–99 progress over a Tauri channel and resolves with the share URL |
| `clips_cancel(job)` | ask the matching active transfer to stop; a stale id is ignored |

Events: `clips://saved` (payload: `Clip`) refreshes the gallery and toasts when the save came
from another screen; `clips://error` carries only the stable code `{ message: "failed" }`
(any detailed OBS/transport reason stays in the native log) and maps to a localized error
toast and a status refresh. Clip command rejections are normalized the same way: the
contract commands expose only `hotkey`/`busy`/`failed`, the desktop preview/export throw
`failed`, and publish keeps its protocol codes with anything unknown collapsed to
`network`. The screen never prints raw core errors.

## Storage/events verification (2027-01-02)

- Full Rust gate: `cargo test --offline -j 2`, **124 passed / 0 failed / 19 ignored**.
  The three new isolated-runtime tests were also explicitly run and passed:
  real FFmpeg clamping/idempotence/failure preservation, automatic extraction
  enabled/disabled/fail-safe behavior, and native storage cleanup with persisted
  pin/upload protection. The remaining 16 ignored tests retain their hardware,
  credential-vault or external-service prerequisites.
- Frontend closeout rerun: `npm test` **127 passed / 0 failed**, standalone
  `npx tsc --noEmit` and `npm run build` (TypeScript checking plus Vite production
  bundle) all passed with exit 0.
- UI: **40 headless Chromium screenshots** (10 states × ko/en × dark/light), with
  assertions for tabs, intersected filters, pin/unpin, numeric settings and the
  auto-trim toggle, event extraction success/failure, confirmed cleanup and storage
  errors. Native invoke calls were mocked in this UI run; the Rust/FFmpeg tests
  above exercised the native implementations separately.
- Final evidence: `/mnt/ssd120/evidence/fullmoon-clips/storage-and-event-clips/`;
  `sha256sum -c SHA256SUMS` passed with no mismatches. Original run evidence remains
  in `/mnt/ssd120/evidence/fullmoon-clips/storage-events-20270102/`. All implementation
  and test bytes match the tested snapshot; only these docs and STATUS.md differ.
  Rust builds ran in a disposable 2-vCPU sandbox; media fixtures were silent,
  synthetic videos. No real OBS/Minecraft desktop roundtrip or Windows/macOS
  packaging run is claimed by this change.

## Earlier clip SNS verification

Recorded in `STATUS.md` (evidence under `/mnt/ssd120/evidence/fullmoon-clips/`, outside git):

- Earlier unit and build gates: `cargo test` 111 passed / 0 failed / 16 ignored (historical full Rust
  run; the ignored ones need an unlocked OS vault, a local v2 validation server, a real
  game client, or hardware that this host does not have), `npm test` 110 passed,
  `tsc --noEmit`, and the Vite build.
- End-to-end upload: a real v2 validation server and the real core pipeline (multipart,
  thumbnail sniff, H.264 sniff) with 16 uploads across 401 → 413 → 503 → 201, 413 cap
  shrinking, retry, and no auto-repost on restart (`m5-post.log`, `m5-contract.log`,
  `m6.log`); the master was byte-identical after every attempt.
- Transcodes: real 29 s clip exported by the production `clips_export` path for H.264,
  HEVC (`hvc1`), and AV1 (`av01`) at 8/25/300 MB, each `+faststart` with a thumbnail and an
  untouched master (`codec-real.log`, `codec-measure.log`).
- UI: 68 headless Chromium renders (17 states × ko/en × dark/light, including the publish
  form, queue, 401/413/503 states, done link, and Discord state) with automated checks and
  visual review (`m6.log`, `m6/`).
- Linux OS vault: isolated gnome-keyring roundtrip (store → read → reject bad shape →
  replace → clear → none), token absent from plaintext on disk, keyring files `0600`
  (`keyring.log`).
- Not verified on this host: Windows/macOS runtime capture, packaging, and OS vault; real
  hardware encoders (NVENC/AMF/QSV/VideoToolbox); a live upload with a real account token to
  production `fullmoon.ink`; a real Discord client send. Those runs used the local v2
  validation server and a user-side copy/paste by design.

The clip SNS server contract (v2) lives in the Fullmoon SNS repository
(`web/docs/clips-api.md`, `web/server/clipsCore.ts`); this repository does not carry a copy.
