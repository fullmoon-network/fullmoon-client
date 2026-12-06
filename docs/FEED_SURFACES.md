# Feed surfaces: the server's additive feeds, and the three that now have a screen

The chest slice replaced every server menu with a native surface and left one sentence behind: the
other message types are "additive data with no screen of their own yet". This document is the next
slice — an audit of all sixteen of those feeds, the three that were given a surface, and the ones
that are deliberately still unsurfaced.

**How this was read.** Every row below was produced from this repository: `i3/mod`'s source, its
resources, and this directory's own contract documents. The server tree at
`/home/person/wt/deploy-1118` was **not opened for this slice** — another agent is working in it —
so nothing here claims what the server does beyond what `docs/BRIDGE.md`, the client's decoders and
the client's own coverage page already record. Where that leaves a feed unknowable, the row says so
instead of guessing.

Re-run any row with:

```
cd i3/mod
rg -n 'case "' src/main/java/dev/fullmoon/client/network/BridgeProtocol.java      # what is decoded
rg -n 'FullmoonChannel\.(metrics|notice|casino|season|waypoints|warpOutcome)' src/main/java
rg -n '"(wardrobe_state|unlock|growth_stage|progression|equipment|discovery|dark_zone|offering_progress|server_caps)"' src
```

The last of the three returns nothing: those nine names appear only in
`docs/CHEST_GUI_COVERAGE.md`, as the grep that page ran against the server snapshot.

## 1. The audit

`Decoded` is `fullmoon:v1` in `network/BridgeProtocol.java:281-294`. `Today` is what a player can
actually see on `main` before this slice, with the code that shows it. `Intent` is the contract's
own wording in `docs/BRIDGE.md`, or the decoded shape where the contract is silent.

| # | Feed | Decoded? | What the player sees today | What the server clearly intends |
|---|------|----------|----------------------------|---------------------------------|
| 1 | `season_progress` | yes (`SeasonProtocol.decodeProgress`) | The season widget: level as a filling moon, the tracked mission's bar and count, and for a few seconds the stage just finished and the mission that just moved (`hud/SeasonMissionHud.java`, registered `hud/HudElementRegistry.java:38`). Reported back as `season_hud` so the server drops its boss bar. | "Update the level, tracked mission, and short-lived HUD lines" and "`level: 0` means the HUD must not draw" (`BRIDGE.md`, native season pass). |
| 2 | `casino_result` | yes (`CasinoProtocol.decodeResult`) | A reveal card for the bet the server already settled: reels, dice, wheel or coin, the verdict in the display face, the multiplier and the bet (`hud/CasinoResultOverlay.java:78`), drawn over the world **and** over open screens (`hud/HudOverlay.java:43-50`). | "Present one bet the server has already settled … the chat line stays the record" — presentation over a known outcome, 4.5 seconds, and drawn over open screens because a bet is placed from a menu. |
| 3 | `notice` | yes (`BridgeProtocol.decodeNotice`) | A banner across the top: severity rule, title, body, for the duration the server chose. Until this slice it was drawn from the HUD layer only, and the game skips that layer whenever a screen is open — so a player in any menu lost the message and the client never queued it. | The contract is silent on this type; the decoded bounds are the statement: one id, a title and a body, one severity, and a life of 1-10 seconds. A message that lives seconds and is never repeated is meant to be seen where the player is. |
| 4 | `hud_sync` | yes (`BridgeProtocol.decodeHudSync`) | A tick figure beside the frame rate in the FPS chip (`hud/FpsHud.java:53`) and, if the player enables it, a `tps`/`ms` chip of its own (`hud/ServerTickHud.java:54`). Dropped after 5 seconds without a new one (`BridgeState.METRICS_STALE_MILLIS`). | Same silence in the contract; the decoded shape is a revision, ticks a second and milliseconds a tick. A second-by-second health figure with a 0-20 and 0-1000 band, meant to be read, not parsed. |
| 5 | `waypoint_sync` | yes (`decodeWaypointSync`) | Replaces the route snapshot: the route book re-installs itself over the new list (`network/FullmoonChannel.java` `refreshWarpScreen`), and the map and pause-menu row read the same list. | "Replace the full waypoint snapshot." |
| 6 | `tp_result` | yes (`decodeTpResult`) | The route screen's status line, translated through `fullmoon.warp.reason.*` (`warp/WarpScreen.java:284-300`), and the same outcome on the map (`map/MapScreen.java:487`). If neither screen is open — which is the state the player is in right after pressing 이동 and closing the book — the answer was decoded, translated, held for four seconds and drawn nowhere. | "Report an accepted or rejected teleport request", plus server authority requirement 3: every denied teleport gets `ok:false` "so the client does not infer outcomes". The client is the only place that reason can reach a player. |
| 7 | `welcome` | yes (`decodeWelcome`) | The waypoint list it carries feeds the route book, the map and the pause-menu row. The handshake's own result — protocol accepted, bridge live, how many routes — has no surface at all; a player who gets chests back has no way to find out why. | "Complete the handshake and provide the full waypoint snapshot." The mode it selects is the entire difference between this client's native screens and a vanilla chest. |
| 8 | `wardrobe_state` | **no** — falls to `decodeUnknown` (`BridgeProtocol.java:294`) and is dropped with a debug line | Nothing. | Unknown: the shape is not in this repository (see §5). |
| 9 | `unlock` | **no**, same path | Nothing. | Unknown. |
| 10 | `growth_stage` | **no**, same path | Nothing. | Unknown. |
| 11 | `progression` | **no**, same path | Nothing. | Unknown. |
| 12 | `equipment` | **no**, same path | Nothing. | Unknown. |
| 13 | `discovery` | **no**, same path | Nothing. | Unknown. |
| 14 | `dark_zone` | **no**, same path | Nothing. | Unknown. |
| 15 | `offering_progress` | **no**, same path | Nothing. | Unknown. |
| 16 | `server_caps` | **no**, same path | Nothing. | Unknown. |

### What the audit corrects

`docs/CHEST_GUI_COVERAGE.md` says the feeds "are additive data with no screen of their own yet".
On `main` that is true of two of the seven decoded feeds (`welcome`, and `tp_result` outside its two
screens) and false of five: `season_progress`, `casino_result`, `notice`, `hud_sync` and
`waypoint_sync` all reach a player today. The distinction the page was reaching for is real, though:
none of them is a *screen* — four are HUD chips or cards and one is a list inside someone else's
screen. This slice treats "surface" as the smaller claim: a place the player sees the feed, drawn in
this client's own vocabulary, with the three properties §4 lists.

## 2. Ranking: which three, and why

The rule the slice was given is that a feed with a money or a season consequence outranks a
cosmetic one. Applied literally it ranks `casino_result` first and `season_progress` second — and
both are already surfaced, with a reveal card and a live widget, and `BRIDGE.md` deliberately keeps
chat as the record of a settled bet. Giving them a second surface would be building a surface for
the feeds that needed one least.

So the ranking is: consequence of missing it × how much of the decoded payload the client throws
away × whether the snapshot holds enough to draw it without inventing anything. That gives:

| Rank | Feed | Consequence | What is thrown away today | Enough data to draw? |
|------|------|-------------|---------------------------|----------------------|
| 1 | `notice` | Operational and money-adjacent: a purchase, a maintenance window, a rule, a moderator's line. | Everything, whenever a screen is open — which is where a player is when a message about a menu arrives. The payload is fully decoded and survives 1-10 seconds; it is never queued. | Yes: id, title, body, severity, duration. |
| 2 | `tp_result` | Access: a refusal, and the cooldown keeps running whatever the player believes. | The reason, the moment the route book or the map closes — the two states a player is in right after asking for a warp. | Yes: the opaque id, `ok`, the reason. The name comes from the snapshot; a route that has left it keeps its id. |
| 3 | `welcome` (with `hud_sync`) | Diagnosis, but of the client's headline feature: why the native screens are not there. | The whole handshake result — mode and protocol are read by every surface's guards and shown by none. `hud_sync` keeps its figures but only as a number in a chip nobody opts into. | Yes: mode, server protocol, the waypoint snapshot's length, and the last tick figures with their age. |

`notice` outranks `tp_result` because a lost notice has no other record and no visible consequence
until much later, while a refused warp at least leaves the player standing where they were. `welcome`
sits third because it costs the player no money and no access — it costs them the ability to tell a
broken server from a working one.

## 3. What was implemented

Three surfaces, no new feature name in the handshake and no new message type: every one of them
reads a feed the client already decoded.

### 3.1 서버 알림 — the notice card, on every surface

`hud/ServerNoticeOverlay.java`; wired in `hud/HudOverlay.java:43-50` and `:83-85`.

The card keeps its shape (severity rule, title in strong ink, body under it) and gains the client's
motion: it fades in and out over `Tokens.Duration.BASE` instead of appearing for one frame. The fix
that matters is the second call site: it is drawn from the per-screen hook, beside the casino card,
so it reaches the player inside a server menu, this client's own panes and the map.

### 3.2 이동하지 못했어요 — the warp receipt

`hud/WarpOutcomeCard.java`; wired in the same two places.

A refusal that the route book or the map is not already showing becomes a card in the notice band,
stacked under a live notice. A success deliberately gets no card. A reason the client does not know
is shown as the server's own refusal (`WarpRoutes.reasonKey`), never guessed at.

### 3.3 서버 — the handshake result, on a pane

`server/ServerStatus.java` (the facts), `server/ServerStatusLayout.java` (the geometry),
`server/ServerStatusScreen.java` (the pane); reachable from the pause menu
(`pause/PauseMenuScreen.java:103`, label `fullmoon.pause.server`).

Four facts, read fresh every frame: the link (one line per `BridgeState.Mode`, each with its own
colour and its own sentence), the protocol the server answered with beside the client's own, the
route count, and the tick figures with their age. Under them, one note that changes with the mode —
what the server is doing for this client, and what to do when it is not. There is no retry button:
the protocol has no renegotiation, so a client that offered one would be inventing a message.

## 4. The three things every surface has

The review of the chest slice is the precedent (its D6 and D2 findings): a surface needs a test that
fails when the wiring is dropped, an empty state that cannot throw, and a way back to the game.

| Surface | Test that fails if the wiring is dropped | Empty state | Way out |
|---------|------------------------------------------|-------------|---------|
| Notice card | `hud/FeedCardsWiringTest#theNoticeIsDrawnOverScreensAndNotOnlyOverTheWorld` — reads `HudOverlay` and requires the draw in the per-screen hook **and** in the world layer. | No live notice → `draw` returns before it touches the painter; `hud/ServerNoticeOverlayTest#anEmptyCardDrawsNothingAndTouchesNoGraphics` proves it with a painter over no graphics. | A card, not a dialog: it takes no pointer and no keys, expires with its own duration, and Esc keeps doing what it did. |
| Warp receipt | `FeedCardsWiringTest#aRefusedWarpIsDrawnOverScreensAndNotOnlyOverTheWorld`, plus `#theReceiptStandsDownWhereTheRouteBookOrTheMapAlreadySaysIt` for the two screens that already print the answer. | No refusal, or a refusal the open screen already shows → nothing is drawn and no graphics are touched (`WarpOutcomeCardTest#anEmptyCardDrawsNothingAndTouchesNoGraphics`). | Same: a card that fades out on its own within `BridgeState.WARP_OUTCOME_MILLIS`; it can never hold the player. |
| 서버 pane | `server/ServerStatusWiringTest#theInGameMenuOffersThePane` (the row exists and opens the pane), `#thePaneReadsTheSnapshotAndNotACopyOfIt` (it reads `FullmoonChannel.state()` and goes through `ServerStatus`, whose staleness is `BridgeState.liveMetrics`). | No handshake → the pane still draws, with "아직 응답 없음" and a note that says the handshake fills it (`ServerStatusTest#beforeAHandshakeThePaneSaysSoAndInventsNothing`), and a pane with zero facts still lays out (`ServerStatusLayoutTest#aPaneWithNoFactsStillHasSomewhereToPutThem`). | Esc, the ✕ in the header, and the row that opened it — `ServerStatusWiringTest#escAndTheCrossLeadBackToTheGame` requires `setScreen(parent)` and the close glyph. |

Mutation checks that were actually run against these guards (each turned the named test red, then
the tree was restored):

| Mutation | Red |
|----------|-----|
| delete the notice and receipt draws from the per-screen hook | `FeedCardsWiringTest` (both card tests) |
| delete them from the world layer instead | `FeedCardsWiringTest` (both card tests) |
| delete the pause-menu row | `ServerStatusWiringTest#theInGameMenuOffersThePane` |
| `ServerStatus` reads `state.metrics()` instead of `BridgeState.liveMetrics` | `ServerStatusTest#aServerThatStopsSendingLosesItsFiguresEntirely`, `ServerStatusWiringTest#thePaneReadsTheSnapshotAndNotACopyOfIt` |
| `onClose` returns to `null` instead of `parent` | `ServerStatusWiringTest#escAndTheCrossLeadBackToTheGame` |

## 5. Deliberately still unsurfaced, and why

**Nine feeds cannot be surfaced from this repository at all.** `wardrobe_state`, `unlock`,
`growth_stage`, `progression`, `equipment`, `discovery`, `dark_zone`, `offering_progress` and
`server_caps` are named in `docs/CHEST_GUI_COVERAGE.md` as message types the server adds; nothing in
the client, in `docs/BRIDGE.md`, or in any other document here records a single field of them. The
client drops all nine at `BridgeProtocol.java:294` with a debug line.

Writing a decoder for them would mean inventing a wire shape, and a surface over an invented decoder
is a surface that renders nothing or, worse, renders something plausible and wrong. What would
unblock each one, named as the task requires:

| Message | What the client needs published before it can decode |
|---------|------------------------------------------------------|
| `wardrobe_state` | the frame's field list: one row per cosmetic series (an id, a display name, the owned growth stage and its ordered stage list, owned / claimable / equipped flags) and the per-kind equipped map. `docs/BRIDGE-1.03-BETA-DRAFT.md` proposes exactly that shape but calls the message `wardrobe_open` and is explicitly a DRAFT, "not approved, not implemented" — implementing either name guesses which one the server sends. |
| `unlock` | the unlocked thing's id, its kind, a display name, and whether the line is a fresh unlock or a replay. |
| `growth_stage` | the series or item id, the stage reached, the stage count, and the effect (cosmetic only, per the draft's invariant 4). |
| `progression` | which counter, its value, its target, and its unit. |
| `equipment` | the equipped slot plus the item or series id in it. |
| `discovery` | the discovered entry's id, its name, and whether it is new. |
| `dark_zone` | the zone id and which side of the boundary the player is on. |
| `offering_progress` | the offering's id, the amount given, the amount required, and whether it is complete. |
| `server_caps` | the capability names the server offers, so the client can stop guessing from the protocol number and can announce features it knows the server will honour. |

Two of these are also contract changes rather than code: `notice` and `hud_sync` are decoded and
drawn by both ends, and neither appears in `docs/BRIDGE.md`'s message table. The client treats the
decoded bounds as the contract; the table should carry them before a third implementation reads
this file and assumes they are private.

**Three feeds were already surfaced before this slice and are left exactly as they were**:
`season_progress` (the season widget), `casino_result` (the reveal card) and `waypoint_sync` (the
route book, the map and the pause-menu row). `hud_sync` keeps its two chips as well: the pane is an
addition for a player who wants the figures and their age, not a replacement for a chip somebody
already reads.

**`screen_open`** is decoded and only `"warp"` is honoured (`FullmoonChannel.openScreen`). Protocol 1
defines no other screen, so any other name is logged at debug and ignored, which is the contract's
own instruction rather than a gap.

## 6. What this slice cannot prove without a server

Everything above is held by the two suites and by reading the code back. These four need a bench
with a server that speaks `fullmoon:v1`:

1. **The notice card over a server menu.** That a `notice` arriving while `ServerMenuScreen` is up
   is drawn above it, and not clipped by the menu's scrim. The code path is `ScreenEvents.afterExtract`,
   the same one the casino card uses; the pixels are unverified here.
2. **A refused warp while the world is showing.** That `tp_result{ok:false}` with the route book
   closed produces the receipt, and that the same answer with the book or the map open produces only
   their own status line. Both depend on `Minecraft.getInstance().screen` at the moment the payload
   lands.
3. **The 서버 pane against each mode.** `ACTIVE` is easy; `FALLBACK` needs a backend that answers
   with protocol 0 or not at all, and `INCOMPATIBLE` needs one that answers with a newer protocol.
   Only a bench can produce the three side by side, and the pane's five sentences are the thing a
   player reads when they are already confused.
4. **The route count on the pane against the handshake.** That `welcome`'s snapshot length matches
   what the server believes it published, on a server with a permission-filtered waypoint list.

## 7. Current totals

`i3/mod`: `GRADLE_USER_HOME=<repo>/.gradle-home ./gradlew --offline test` — **598 tests, 0
failures** (564 before this slice; 34 added: `ServerNoticeOverlayTest` 5, `WarpOutcomeCardTest` 8,
`FeedCardsWiringTest` 5, `ServerStatusTest` 5, `ServerStatusLayoutTest` 6,
`ServerStatusWiringTest` 5). The relative `.gradle-home` this repository's other documents show does
not resolve from `i3/mod` on a clean checkout; the repository's own `.gradle-home` does.

`launcher`: `npm test` — **86 tests, 0 failures**, unchanged: this slice touches no launcher code.
