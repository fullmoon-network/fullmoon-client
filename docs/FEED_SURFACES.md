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

`Decoded` is `fullmoon:v1` in `network/BridgeProtocol.java` (the decode switch). `Today` is what a
player can actually see: on `main` before the first slice for rows 1-7, and as of the second slice
for the two rows marked so. `Intent` is the contract's own wording in `docs/BRIDGE.md`, the
emitter's for the nine (§8), or the decoded shape where both are silent.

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
| 13 | `discovery` | was **no**; yes since the second slice (`decodeDiscovery`) | The 발견 card (`hud/DiscoveryCard.java`): the zone's title, its line, the tier, who found it first, the cap and any title. `reward` and `title_granted` are decoded and not drawn (§9). | A paid, one-shot moment whose fallback title the server suppresses for a handshaken client (`ExplorationRuntime.kt:271-273`). |
| 14 | `dark_zone` | was **no**; yes since the second slice (`decodeDarkZone`) | The 다크존 strip (`hud/DarkZoneHud.java`): one line that the ground allows PvP and denies breaking. | The whole message is `active`; the action-bar fallback is suppressed for a handshaken client (`DarkZonePresence.kt:69-70`). |
| 15 | `offering_progress` | **no**, same path | Nothing. | A ruin's restoration, stage by stage, with lanterns and the full-moon bonus (§8). |
| 16 | `server_caps` | **no**, same path | Nothing. | The v2 families this server implements, its limits, and its catalogue generation (§8). |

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

## 5. Still unsurfaced, and why

> **Corrected in the second slice.** The paragraphs here used to say the nine feeds could not be
> decoded because no field list existed in this repository. That was true of *this* repository and
> false of the server: every one of the nine has an emitter, and the shapes are now written down in
> [BRIDGE.md](./BRIDGE.md) from that code (see §8 below for what was found and §9 for the two that
> were surfaced). Two claims are also withdrawn: `discovery`'s shape needed a `zone` id and a prose
> line rather than the name-and-novelty guessed here, and `notice` / `hud_sync` are **not** "decoded
> and drawn by both ends" — the server has no emitter for either. The original table is kept below
> because it is what the next reader would otherwise re-derive, but read the second column as
> "what the emitter turned out to send".

| Message | What the emitter actually sends |
|---------|----------------------------------|
| `wardrobe_state` | A paged snapshot with `id`/`revision`/`seq`, a `pack` object, `degraded`, an optional `notice`, optional `season`, and items carrying `id`, `name`, `kind`, `source`, `stage`, `stages`, `stage_name`, `progress`, `goal`, `threshold`, `worn`, and `model`/`icon`/`equipment_asset` when the assets resolve. `bounds` is always null. |
| `unlock` | `item` (an id, **no display name**), `source`, `season` (parsed from a `seasonpass:` source), `stage` (always 1), `stages`, `at`. |
| `growth_stage` | `item` (an id, no display name), `from`, `to`, `progress`, `threshold`, `goal`, `stage_name` (already in the player's language), `at`. |
| `progression` | `item` (an id, no display name), `progress`, `delta`, `stage`, `goal`. |
| `equipment` | `item` (an id), `kind`, `scope` (`worn`/`held`), `stage`, `model`, `equipment_asset`. No display name. |
| `discovery` | `zone` (opaque id), `title`, `line`, `difficulty`, `first`, `first_discoverer`, `reward` in ledger units, `capped`, `title_granted`. No `proto` at all. |
| `dark_zone` | `active`, one boolean, and nothing else. No coordinates by design. |
| `offering_progress` | `ruin`, `title`, `progress` and `threshold`s as decimals in ledger units, `stage`, `stages[]`, `next_threshold`, `lanterns`, `full_moon`, optional `offering{donor, wish, kind, weight, large}`. No `proto`. |
| `server_caps` | `protocol.min/max`, `families[]` (`name`, `versions`, `max_bytes`), `limits` (payload, features, packs), `assets` (pack, catalog revision, model prefix, equipment namespace). |

What remains true from the first version of this section: a surface built over an invented decoder is
worse than none. What was wrong was the conclusion. The shapes were one `worktree add` away, and the
second slice took it.

**`notice` and `hud_sync` are messages nobody sends.** They are decoded, drawn and tested on both of
this client's last two slices, and coin-bridge at `ae0221d7` has no code that writes either: the only
`notice` in the plugin is a nested object inside `season_open` and `wardrobe_state`, and `hud_sync`
appears in the server repository solely as prose in `docs/FUTURE_IMPLEMENTATION_STATUS.md`. Their
shapes are in [BRIDGE.md](./BRIDGE.md) as the client's decoder bounds, which is the only definition
that exists. If a server is ever meant to send them, that is a server change, and the fields are
already written down for it.

**Three feeds were already surfaced before the first slice and are left exactly as they were**:
`season_progress` (the season widget), `casino_result` (the reveal card) and `waypoint_sync` (the
route book, the map and the pause-menu row). `hud_sync` keeps its two chips as well: the 서버 pane is
an addition for a player who wants the figures and their age, not a replacement for a chip somebody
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
5. **The dark-zone strip, entered and left.** That walking into an operator-marked chunk raises the
   strip and walking out clears it, and that the strip and the settled-bet card do not overlap at the
   bottom of the screen. The server sends the flag only on change, so a missed payload would leave
   the strip up; only a live session can show that it does not.
6. **A real discovery card.** Whether the two body lines hold a 200-character line at the design
   scale, and whether the card arrives instead of the fallback title. `ExplorationRuntime.kt:271-273`
   suppresses that title as soon as the bridge accepts the payload, so a client that refuses the
   message shows its player nothing at all — which is the case this slice closes.

## 7. Current totals

`i3/mod`: `JAVA_HOME=/usr/lib/jvm/java-25-openjdk GRADLE_USER_HOME=<repo>/.gradle-home ./gradlew
--offline test --rerun-tasks` — **622 tests, 0 failures** (564 before the first slice, 598 after it,
622 after the second; the second added 24: `ExplorationProtocolTest` 6, `PresenceFeedTest` 5,
`DarkZoneHudTest` 3, `DiscoveryCardTest` 5, `PresenceWiringTest` 5). The relative `.gradle-home` this repository's other documents show does
not resolve from `i3/mod` on a clean checkout; the repository's own `.gradle-home` does.

`launcher`: `npm test` — **86 tests, 0 failures**, the same count as before the slice, and every one
of them had to be satisfied again: the launcher mirrors the client's HUD list, so `hud-contract`
parses each element's constructor in the mod and compares it with `src/core/hud.ts`, the shipped
`catalog.json`, the mock's dev layout, the editor's fixed size and both name tables. Adding the strip
turned three of those red until all six were updated. A surface that skipped this would be one the
player can see but cannot move.

## 8. The nine shapes, and where they came from

The second slice read the emitters in a detached worktree of the server repository —
`git -C /home/person/wt/deploy-1118 worktree add --detach /home/person/wt/feeds-server origin/main`,
HEAD `ae0221d7` — and wrote every field into [BRIDGE.md](./BRIDGE.md) with a `file:line` citation.
The server's own `docs/BRIDGE.md` already carried `discovery`, `offering_progress` and `dark_zone`;
the v2 family is specified in its `docs/BRIDGE_V2_WARDROBE.md`. Neither was edited. The emitters are
what the client was written against, because a specification can lag a plugin and this one does:
`unlock.item` is an id with no display name, and `wardrobe_state.bounds` is emitted as a literal null
while the family's document describes it as a season window.

| Message | Emitter | Gate | Client today |
|---|---|---|---|
| `server_caps` | `cosmetic/WardrobePayloads.kt:171-204` | `caps_v2` | not decoded |
| `wardrobe_state` | `cosmetic/WardrobePayloads.kt:382-437` | `wardrobe_v2` | not decoded |
| `equipment` | `cosmetic/WardrobePayloads.kt:245-270` | `equip_v2` | not decoded |
| `growth_stage` | `cosmetic/WardrobePayloads.kt:279-302` | `growth_v2` | not decoded |
| `unlock` | `cosmetic/WardrobePayloads.kt:314-324` | `unlock_v2` | not decoded |
| `progression` | `cosmetic/WardrobePayloads.kt:334-347` | `prog_v2` | not decoded |
| `dark_zone` | `zone/DarkZone.kt:62-66` | none (handshake) | **decoded and drawn** |
| `discovery` | `exploration/ClientPayloads.kt:23-34` | none (handshake) | **decoded and drawn** |
| `offering_progress` | `exploration/ClientPayloads.kt:36-63` | none (handshake) | not decoded |

Two facts about the v2 family that decide how it can be built, and that no client document had:

1. It carries `proto: 2` while the handshake carries 1 (`WardrobePayloads.kt:102`, `:108`). This
   client gates every message on `message.proto() == state.serverProtocol()`, so the family is
   refused before any decoder could see it; a slice that wants it must give the family its own
   protocol check first.
2. Each message needs its own hello feature (`WardrobeBridge.kt:40-55`), and the hello's features
   list is capped at 32 and fixed for the session. Advertising them is a one-way door per login.

## 9. The second slice: `dark_zone` and `discovery`

Ranked by what missing them costs, weighted by what the server does when the client handshakes.

| Rank | Feed | Why it is here |
|---|---|---|
| 1 | `dark_zone` | The only feed in the set whose loss is dangerous. The zone guard allows PvP and denies block breaking, and `DarkZonePresence.kt:69-70` sends the action-bar warning *only when the push fails*. A handshaken client that drops the type therefore tells its player nothing at all — worse than a vanilla client — while the ground under them allows PvP. |
| 2 | `discovery` | Money, and a one-shot moment. The find is paid before the payload leaves (`exploration/ClientPayloads.kt:31`), and the fallback title is suppressed for a handshaken client exactly as above (`ExplorationRuntime.kt:271-273`). The card also carries the prose the player is meant to read, which no other surface repeats. |
| 3 | `offering_progress` | Real state, and the next feed to surface: a ruin's restoration with stage names, lantern count and the full-moon bonus. It waits because its two numbers are ledger-unit decimals and the frame carries no scale or unit, so a panel would have to show a ratio and leave the amounts to chat. |

What was built:

- **`dark_zone` → `hud/DarkZoneHud.java`**, a HUD element like the other readouts: a warn-ruled strip
  that says the player is in a dark zone and what that means, on by default, movable and switchable
  in the editor, seated at the bottom centre above the hotbar and above the settled-bet card. It is a
  state, so the strip appears on `active:true`, clears on `active:false`, and takes no input, no key
  and no pointer. Empty state: with no mark the element measures zero and draws nothing.
- **`discovery` → `hud/DiscoveryCard.java`**, a card on the top band, stacked under the notice and the
  warp receipt, fading in and out over its eight-second life. It draws the server's `title`, its
  `line` over two lines, a difficulty chip for the tiers this client has words for, `first` /
  `first_discoverer`, `capped` and the fact of a granted title. Empty state: no live card draws
  nothing and touches no graphics.

Guards, and what turns each one red:

| Surface | Guard | Mutation that reddens it |
|---|---|---|
| both | `hud/PresenceWiringTest#theDecoderRoutesBothMessages` | deleting either `case "dark_zone"` / `case "discovery"` line |
| both | `PresenceWiringTest#theSessionKeepsBoth` | deleting either `instanceof BridgeProtocol.*` branch in `BridgeState` |
| strip | `PresenceWiringTest#theSurfacesAreReached` | deleting `register(new DarkZoneHud())` |
| card | `PresenceWiringTest#theSurfacesAreReached` | deleting the card from the per-screen hook or from the world layer |
| both | `PresenceWiringTest#bothSurfacesReadTheLiveSnapshot`, `#everyLineTheSurfacesAskForIsInBothLanguages` | pointing a surface at a copy, or dropping a lang key |
| decode | `network/ExplorationProtocolTest` (6) | refusing an unknown tier; requiring a `proto` the emitter never writes |
| state | `network/PresenceFeedTest` (5) | rebuilding the snapshot on an unchanged mark; keeping a card past its window |
| strip | `hud/DarkZoneHudTest` (3) | measuring or drawing with no mark |
| card | `hud/DiscoveryCardTest` (5) | a chip for an unknown tier; an empty card that touches the painter |

**What could not be drawn honestly, and is therefore not drawn.** Each of these is a field the
emitter writes and this client shows nothing of:

| Field | Why it stays out | What would unblock it |
|---|---|---|
| `discovery.reward` | Ledger units. The server document says a client must multiply by `currency.scale` and print `currency.unit` from `display_terms` — neither is in the frame, and the client holds no display terms at all. | Send the finished display string in `discovery`, the way `season_open.me.balance` does, or publish the terms on the channel. |
| `discovery.title_granted` | A titles.yml id. Resolving it needs the server's title table; the card says a title was granted and never names one. | Send the title's display name beside the id, as `season_open` does for rewards. |
| `unlock.item`, `growth_stage.item`, `progression.item`, `equipment.item` | Ids. None of the four frames carries a display name, and `wardrobe_state` — the only message that does — is a different, larger payload. A toast would print `moon_sword` to a player. | Add `name` (and `stage_name` for `equipment`) to the four event frames, or let the client hold the catalogue. |
| `offering_progress.progress`, `.threshold`, `next_threshold`, `offering.weight` | The same ledger-unit decimals with no scale; the ruin panel waits on this. | As `discovery.reward`. |
| `wardrobe_state.bounds` | Emitted as a literal null (`:435`) — the read path has no season start. Nothing to draw, and nothing to draw around. | The season join the emitter's own comment waits for. |

The dark-zone message has nothing left over: three fields, all three used.
