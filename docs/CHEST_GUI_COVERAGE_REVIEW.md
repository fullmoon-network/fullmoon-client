# Review: docs/CHEST_GUI_COVERAGE.md

Scope: `main`, commits `e494429..e2e50cc` (58a0eb5, 365b94b, 70c25d8, merge e2e50cc).
Server side read only at `/home/person/wt/deploy-1118`. Client side
`i3/mod/src/main/java/dev/fullmoon/client/**`. Captures from `~/Pictures/mc-evidence/2.0/`.

This review is adversarial by construction: it looks for what the slice got wrong.

## What happened to these findings

This page is the review as delivered; the fixes are tracked here so a later reader is not
left wondering whether a finding is still open.

| Finding | Fixed in | How |
| --- | --- | --- |
| D1 the trade renders as a list, not the board | server `643c46b4` | the trade names `layout:"board"`; `TradeNativeTest` asserts both the snapshot and the payload |
| D2 columns still drops the facts band | client `864e0eb` | the band sits above the detail strip; `columnsKeepTheirFactsAboveTheStrip` pins it, and the old columns test now records the row the band costs |
| D3 four cited tests do not exist | client `864e0eb` | the table names the tests the suite runs, and says the earlier names were wrong |
| D4 the casino capture sold as proof of F1 | client `864e0eb` | the page states what the pictures prove and what they do not |
| D5 the "only place a chest is shown" claim | client `864e0eb` | corrected, with the three deliberate fallbacks named |
| D6 `ServerMenuRevisionTest` cannot fail on its own | client `ec871d5` | `MenuWiringTest` reads `FullmoonChannel.openMenu` for the three things that make the rule live: it asks `ServerMenuRevision.decide`, it compares `STALE`, and it returns before any `setScreen`. Mutation-checked: replacing the `decide` call with a constant turns it red |
| D7 evidence provenance | partly | the two log lines are labelled by run; the title capture's later timestamp is disclosed in the coverage page |
| D8-D10 low | partly | D8 closed: `MenuProtocolTest` now decodes `layout:"board"` (`81eb5b7`). D9 closed by `ec871d5`: `CLOSE` is slot-bound like `BACK` (server `ui/Ui.kt:453-454`, 0 and 8), and `theCloseButtonIsTheCornerAndNotEveryBarrierNamedClose` is red without it. D10 line-number drift is open and is the price of citing lines at all |

## Verdict

The matrix half holds: the server does route all 27 enumerated screens through
`NativeMenuBridge.show`, and the trade is the only hand-written `NativeMenuHost`. That claim
survives, and the three captures do show native surfaces rather than chests.

The half the slice presents as its *new work* does not hold. Both gaps it reports as findings
are misdescribed:

- **F1 is not a defect any player can reach.** Every server menu whose choice count varies and
  which draws a read-only cell sends `layout:"list"`, which pins the client to the one mode that
  never lost the strip. The 19-of-27 figure is not reachable in either direction: not the 19 rows
  claimed broken, and not the fixed grid path either. Meanwhile the mode that *is* still broken
  (`COLUMNS`) is left broken and unmentioned as broken.
- **All four test names cited as proof do not exist** — `columnsKeepTheirStrip`,
  `gridKeepsTheFactsStrip`, `fiftyFourCellGridFits`, `maxScrollOnABoard` — and the first of them,
  if it existed as named, would fail, because columns still returns `Box.EMPTY`.

Plus a delivery defect the doc does not mention at all: the trade window, the row the slice
singles out as its hand-written adapter, renders on a Fullmoon client as a short list, not the
mirrored 54-cell board.

Ranked defects are at the end.

## How this was checked

- `git log`/`git diff e494429..e2e50cc`, read in full.
- `grep -rn` over `deploy-1118/coin-bridge/src` and `deploy-1118/servers-network/plugins-src`.
- `GRADLE_USER_HOME=.gradle-home ./gradlew --offline test` in `i3/mod`: **43 tests, 0 failures**
  (`build/test-results/test`: ServerMenuCopyTest 3, ServerMenuEntryKindTest 6,
  ServerMenuLayoutTest 15, ServerMenuRevisionTest 5, ServerMenuSampleTest 3, MenuProtocolTest 11).
- A throwaway probe compiled against `i3/mod/build/classes/java/main` at `e2e50cc` (source kept
  outside the tree, nothing in the repo was modified) calling `ServerMenuLayout.fit` directly:

```
14 choices, no layout key -> mode=COLUMNS facts.empty=true  facts=Box[x=0, y=0, w=0, h=0]
20 choices, no layout key -> mode=GRID    facts.empty=false
trade-shaped,  3 clickable cells -> mode=LIST    columns=1
trade-shaped,  6 clickable cells -> mode=LIST    columns=1
trade-shaped,  9 clickable cells -> mode=COLUMNS columns=2
trade-shaped, 12 clickable cells -> mode=COLUMNS columns=2
trade-shaped, 19 clickable cells -> mode=GRID    columns=9
```

- Pictures opened and read: `chest-native-casino.png`, `chest-native-wayfinding.png`,
  `chest-native-title.png`, `chest-native-mail.png`, `chest-native-guild.png`,
  `native-casino-lobby.png`.
- Logs: `~/mc-flagship-games/logs/latest.log` and `~/mc-flagship-games/logs/2026-12-05-11.log.gz`.

## 1. Does any production screen still reach a player as a chest when a native screen exists?

**As a question about screens: no.** The audit holds up. Every `Menu` subclass is opened through
`Menu.open()`, and `open()` cannot skip the bridge
(`deploy-1118/coin-bridge/src/main/kotlin/dev/personnya/coinbridge/ui/Menu.kt:145-153`):

```
148  inv = Bukkit.createInventory(this, size, Ui.title(heading))
149  draw()
150  NativeMenuBridge.show(nativeHost)
```

`nativeHost` is a final `internal val` (`ui/Menu.kt:294`), so no subclass can override it, opt
out, or forget the call. `grep -rn ") : Menu("` returns 26, matching the doc. The only other
`InventoryHolder` in the tree is `TradeHolder` (`trade/TradeSession.kt:52`), and the only other
`NativeMenuHost` implementation is `TradeNative` (`trade/TradeNative.kt:53`).

The trade two-window shape is sound in the way that matters: `TradeSession.openFor` always has a
non-null route in production (`TradeService.kt:157` passes `this`; `TradeSession.kt:115-116`), so
both sides go through `NativeMenuBridge.show`, and the bridge keys sessions by player UUID
(`NativeMenuBridge.kt:354`), which is exactly the two-windows-one-state shape. The two hosts are
per side and never collide.

**As a question about what a player can be handed: the doc's stated reason is false.** Line 186
says "`Menu.open()` is the only place a chest is shown". It is not: `TradeSession.kt:116` opens
one directly, and three runtime paths fall back to a chest *after* a native screen is already up:

- `NativeMenuBridge.kt:365-382` — a refresh whose payload cannot be built or pushed drops the
  session and calls `host.openChest()`. The code's own comment says this is reachable in
  production: "The trade refreshes twice a second during its countdown, so this path is
  reachable." (`NativeMenuBridge.kt:378-380`).
- `NativeMenuBridge.kt:327-334` — disabling `FullmoonBridge` puts every open menu back on the
  chest (`open.forEach { it.host.openChest() }`, line 333).
- `NativeMenuBridge.kt:222-224` — the intended fallback, on every open.

So a player can be moved from a native trade onto a chest mid-countdown. That is a *design*
fallback and not a defence of the matrix, but the doc asserts a property ("only place") that
three lines of the same server contradict.

Client-side gap worth recording: a `menu_open` is dropped outright when
`state.mode() != ACTIVE` or `open.proto() != state.serverProtocol()`
(`i3/mod/src/main/java/dev/fullmoon/client/network/FullmoonChannel.java:422-424`). Decoding
succeeding (the doc's "Decoded" column) is not the same as the screen appearing; nothing in the
matrix tests the second gate.

## 2. Does the casino capture prove F1?

**No.** The capture is list mode, and list mode is the one place the strip was never broken.

- `chest-native-casino.png` is unambiguous: one two-line row per game, with icon, name, hint and
  a chance figure on the right, a detail column beside the list, and the facts band along the
  panel's foot (`오늘의 나`, `하우스 룰`, `내 잔액`) with `✖ 계정 연동이 먼저예요 — /link` in the
  detail column. That is `Mode.LIST`.
- The casino asks for exactly that: `nativeLayout = if (screen == Screen.TABLE) BOARD else LIST`
  (`casino/CasinoGui.kt:157-158`), and the lobby is five or six games, so the count-based rule
  would pick `LIST` anyway (`ServerMenuLayout.java:70-75`).
- The diff never touched the list branch in a way a capture could see. Old
  `facts = hasFacts ? Box.between(panel.x(), panel.bottom() - factsH, panel.right(), panel.bottom()) : Box.EMPTY`
  became `facts = factsBox(panel, hasFacts ? density.facts() : 0)`, which is the same box for the
  same inputs (`git diff e494429..e2e50cc -- .../ServerMenuLayout.java`).

The doc says the capture shows "the facts strip drawn in list mode — which is the F1 defect fixed
above" (line 248). By its own definition of F1 ("allocated the facts strip only in list mode",
line 193) list mode was the working case. The sentence is a proof of the pre-existing behaviour
presented as a proof of the change.

Worse than unproven: **the fixed path has no production caller.** The strip is only reachable in
`COLUMNS`/`GRID` when a menu has nine or more choices, at least one fact cell, and does not send
`layout:"list"`. Reading every menu's `entryCount` and `nativeLayout` in the server snapshot:

- variable count and an explicit layout, always `LIST`: `arena/KitPicker.kt:37,35`,
  `cosmetic/WardrobeMenu.kt:33,31`, `guild/GuildGui.kt:65,63`, `mail/MailGui.kt:39,37`,
  `profession/CraftGui.kt:60,58`, `raid/RaidGui.kt:33,31`, `shop/ShopGui.kt:48,46`,
  `shop/SellGui.kt:40,38`, `title/TitleGui.kt:41,39`, `sinks/SinkMenu.kt:55,53`;
- variable count and no layout: `WayfindingGui` alone (`wayfinding/WayfindingGui.kt:17`), and it
  overrides no `renderChrome`, so it emits no fact cells;
- chrome-only (`entryCount() = 0`), so the strip has nothing to carry: `casino/CasinoGui.kt:140`,
  `enhancement/EnhancementGui.kt:60`, `potential/PotentialGui.kt:39`, `cosmetic/SkinMenu.kt:41`,
  `seasonpass/PlusMenu.kt:44`, `seasonpass/PassMenu.kt:51`, `seasonpass/MissionsMenu.kt:43`, and
  all seven `tutorial/Tutorial*Menu.kt`;
- fixed at two: `expedition/ExpeditionDecisionGui.kt:49`.

Nothing in that list reaches `COLUMNS` or `GRID` with a fact cell.

**What would prove F1:** a capture of a screen that actually reaches `GRID` *with* facts — which
today means a new or changed menu with 19+ choices, a read-only frame cell and no `layout` key.
The casino's board screen cannot serve: `showsFacts()` returns false for `BOARD`
(`ServerMenuScreen.java:319-321`), so a slot-machine capture would show no band at all regardless
of the fix. A pixel comparison against `ServerMenuLayoutTest#aGridWithReadOnlyCellsDrawsThemAlongTheFoot`
(`i3/mod/src/test/java/dev/fullmoon/client/menu/ServerMenuLayoutTest.java:148-164`) is the only
honest proof the slice could have offered, and it should have been offered as a unit test, not a
screenshot claim.

## 3. Are the four tests pinning behaviour or restating implementation?

43 tests run, all green. Per file:

| Test | Verdict | Would it pass on broken code? |
|---|---|---|
| `MenuProtocolTest` (11) | Behaviour. Bounds, refusals, defaults, error text (`MenuProtocolTest.java:79-108`). | Mostly no. But it never decodes `"layout":"board"` — the one non-default value the server really sends (`NativeMenuSnapshot.kt:283`). `layoutIsTheGridUntilTheServerSaysList` (`:52-59`) instead asserts `"columns"`, a word neither end emits. Rename `Layout.BOARD("board")` to any other string and every test in the slice still passes. |
| `ServerMenuEntryKindTest` (6) | Behaviour, and it does pin the classifier (`ServerMenuEntry.java:39-50`). | No, with one hole: both BACK and CLOSE fixtures sit at slot 0/8, so the fact that `BACK` checks the slot and `CLOSE` does not is unpinned. `aBlockedCellIsStillAChoiceSoItsClickTravels` (`:63-70`) does hold `clickable()` together with `kindOf`, because `clickable()` is defined as `kind == CHOICE` (`ServerMenuEntry.java:85-87`). |
| `ServerMenuLayoutTest` (15) | Half behaviour, half transcription of the current geometry into literals (`theMockupsPanelAtTheDesignSize`, `:76-89`). | **Yes, for the defect it is cited against.** All 15 pass with `facts = Box.EMPTY` in `COLUMNS` — which is what ships. No test anywhere reads `layout.facts()` in columns mode. |
| `ServerMenuRevisionTest` (5) | Restating a pure function that exists only to be tested. | **Yes, for the rule it claims to guard.** Delete `FullmoonChannel.java:435-441` (the `STALE` branch) or drop the `decide` call entirely and all five stay green. Nothing exercises `openMenu`. |

Two more test-related facts the doc gets wrong:

- The enum has **three** values, not four: `STALE`, `REFRESH`, `REPLACE`
  (`ServerMenuRevision.java:28-35`). The doc's "four outcomes — refresh, adopt, drop as stale,
  replace another menu" (line 202) counts an `ADOPT` that does not exist; the test's own name
  `aNewerRevisionOfTheSameMenuIsAdoptedInPlace` (`:19`) asserts `REFRESH`.
- Four test names in the doc's proof table (lines 214-217, repeated at 253-254) do not exist in
  the repository: `columnsKeepTheirStrip`, `gridKeepsTheFactsStrip`, `fiftyFourCellGridFits`,
  `maxScrollOnABoard`. `grep -rn` over every `.java` returns nothing for each. The real names are
  `columnsSplitThePanelInTwoWithAStripUnderThem`, `aGridWithReadOnlyCellsDrawsThemAlongTheFoot`,
  `fiftyFourCellsStayOnTheBoardAboveTheFacts`, `theWiresBoardLayoutKeepsTheChestColumnsWhateverTheCountIs`.

## 4. Stated as fact but only assumed, or asserted without evidence

1. **"`Menu.open()` is the only place a chest is shown"** (line 186) — false, see answer 1.
2. **"the shop's daily limit … vanished"** (lines 195-196) — the cell is
   `오늘 남은 획득 한도`, drawn by `shop/SellGui.kt:112`, and that label is one of the four
   `CONTEXT_KEYS` (`ServerMenuEntry.java:23`) that the client draws in the *header*, in every
   mode (`ServerMenuEntry.java:186-199`, `ServerMenuScreen.java:258-266`). SellGui also sends
   `LIST`. The strip cannot lose it.
3. **"19 of the 27 rows"** (line 196) — the count of rows that can lose the strip in `COLUMNS` or
   `GRID` is zero on the deployed server, for the reason in answer 2. Eleven rows have variable
   choice counts; ten of those send `layout:"list"`, and the eleventh (`WayfindingGui`) has no
   fact cells.
4. **"The four other plugins on the network open no inventory at all … invguard's single hit is
   `setKeepInventory`"** (lines 167-171) — the command printed immediately above yields 0 for
   every file, `InvGuard.java` included: `setKeepInventory` is at
   `servers-network/plugins-src/invguard/src/dev/fullmoon/invguard/InvGuard.java:56` and matches
   none of the three patterns in the command's own grep. The parenthetical describes a hit the
   printed command cannot produce.
5. **"27 screens … rows whose server cannot send a native menu: 0"** (lines 112-113) — the audit
   greps two source trees, and `deploy-1118` contains no directory of installed plugins
   (`find . -name plugins -type d` finds only `velocity/plugins`), so the completeness of the
   server's plugin inventory is assumed, not shown.
6. **"Two log lines prove the run below was native"** (line 231) — the two lines exist verbatim,
   but in a different run: `~/mc-flagship-games/logs/2026-12-05-11.log.gz` at `19:12:35` and
   `19:13:03`, i.e. the wayfinding capture (`chest-native-wayfinding.png`, 19:13:06). The
   December 6 session that produced the casino and title captures left only seven lines in
   `~/mc-flagship-games/logs/latest.log` (01:24:29 to 01:51:30) — three commands, a disconnect —
   and no handshake and no `Serving Fullmoon native menus` line at all. The claim "the INFO line
   prints once per player, which is why only the first screen appears in the log" (253-255)
   therefore does not explain the December 6 log; that log has no such line to explain.
7. **`chest-native-title.png` postdates the document.** `docs/CHEST_GUI_COVERAGE.md` was committed
   at `2026-12-06 01:48:59` (70c25d8). The file the table cites carries a birth time of
   `01:51:06` (`stat`: Birth 2026-12-06 01:51:06), two minutes later — so either it did not exist
   when the doc was written, or it was replaced afterwards; either way the artefact on disk is not
   the one the commit was made with. It does now match the description — list rows with a red
   `✖` per locked title and `✖ 미보유 — 기간 한정` in the detail column.
8. **"Escape closing the screen was captured in the earlier casino run"** (line 248) — no such
   artefact. The twelve `native-casino-*` captures are named for opening, linking, betting,
   blocking and spinning; the one opened here (`native-casino-lobby.png`) shows the menu open, and
   none is named or shaped like a post-close world shot. The behaviour exists in code
   (`ServerMenuScreen.java:159-170` sends `menu_close`), the capture does not.
9. **Cited line numbers drift.** `NativeMenuBridge.kt:343` is 342; `NativeMenuBridge.kt:362` is
   358; `FullmoonChannel.java:54` is 55; `TradeNative.kt:53` is the `) : NativeMenuHost {` line,
   with `internal class TradeNative(` at 48. `Menu.kt:148/150/161/165`, `MenuProtocol.java:201`,
   `BridgeProtocol.java:289`, `CasinoGui.kt:1320` all check out.

## Defects, ranked

### D1 — High: the trade window does not arrive as a board

The doc's row 27 says the trade is covered ("Native: yes, Decoded: yes", line 97) and cites
`ServerMenuLayout#fiftyFourCellGridFits` (line 217) as its proof. The test does not exist, and the
shape it describes cannot occur.

`TradeNativeFrame` sends `NativeMenuLayout.GRID` (`trade/TradeNative.kt:104-109`) whose stated
purpose is the mirroring: "The layout is GRID because the two sides are mirrored … A row list
would put the halves in sequence and lose the mirroring" (`TradeNative.kt:35-38`). But `GRID` is
the value the server *omits* (`NativeMenuSnapshot.kt:283`), and on the client an absent key means
"no opinion, choose by count" (`MenuProtocol.java:236-238`, `ServerMenuLayout.java:83-91`). The
count is `boardCells.size()`, which for a non-`BOARD` layout is the *choice* list
(`ServerMenuScreen.java:81-85`, fitted at `:175-176`). Filler panes never travel — a blank display
name makes `NativeMenuItem.of` return null (`NativeMenuSnapshot.kt:79-80`, `:118`) — so what
arrives is the offer button, ready, cancel and whatever is currently offered: three to eighteen
cells.

Probe at `e2e50cc`: three clickable cells render as `LIST`, nine to twelve as `COLUMNS`, and only
nineteen or more reach `GRID`. Since eighteen is the maximum the trade can advertise
(sixteen `MINE` cells plus ready and cancel, `trade/TradeSession.kt:26`, `:134-146`), **the trade
can never reach the board.** The mirrored halves, the seam, and their-readiness pane are replaced
by a short list plus a text strip.

To be precise about blame: the root cause is server-side (`TradeNative.kt:109` should send
`BOARD`), which this slice does not own. What the slice owns is presenting row 27 as covered and
backing it with a test name that does not exist and a shape (54 *choices*, `ServerMenuLayoutTest.java:166-189`;
54 *items* in `MenuProtocolTest.java:149-173`) that the server cannot send.

### D2 — High: F1 is misdescribed and half-fixed

- `COLUMNS` still returns `Box.EMPTY` (`ServerMenuLayout.java:132`). Probe: 14 choices, no layout
  key, `facts.empty=true`. The doc says F1 is "Fixed in `menu/ServerMenuLayout.java`" (line 197).
- The test the doc names for that mode, `columnsKeepTheirStrip` (line 214), would fail against
  this code. Its real counterpart, `columnsSplitThePanelInTwoWithAStripUnderThem`
  (`ServerMenuLayoutTest.java:103-121`), asserts the detail strip's geometry and never mentions
  `facts`.
- The impact figure is unreachable (answer 2): the ten variable-count menus that are not
  Wayfinding all pin `LIST`, and in list mode the band was already there.
- The justification the fix leaves in the code is not true either: "The columns mode keeps its
  own foot: its detail strip already carries the focused choice's figures and the clock"
  (`ServerMenuLayout.java:25-26`, `:126-128`). The detail strip carries the *focused entry's*
  lore. A menu-level read-out that is not one of the four `CONTEXT_KEYS` is drawn nowhere in
  columns mode — which is the bug, restated as a design decision.

### D3 — High: the proof table cites four non-existent tests

Lines 214-217 and 253-254 name `columnsKeepTheirStrip`, `gridKeepsTheFactsStrip`,
`fiftyFourCellGridFits`, `maxScrollOnABoard`. Zero hits in the repository. A reader cannot check
the claim that `MenuProtocol` and `ServerMenuLayout` "are the two places a screen can be lost, so
both are covered by tests that use the shapes the server actually sends" (line 208). One of the
four names, if it existed as named, would go red.

### D4 — High: the casino capture is offered as proof of a change it cannot distinguish

See answer 2. The picture is real and is list mode; list mode's strip is unchanged by the slice.
The sentence at line 248 presents it as "the F1 defect fixed above, seen working rather than
asserted". It is neither fixed above for the modes shown, nor a mode the fix touched.

### D5 — Medium: three chest fallbacks can take a live native screen

Lines 222-224, 327-334 and 365-382 of `ui/native/NativeMenuBridge.kt`. The second and third hand a
player the chest *after* they were already on a native surface, and the third is documented in
place as reachable during a trade countdown. The doc's claim that the chest is only ever shown
from `Menu.open()` (line 186) hides all three.

### D6 — Medium: `ServerMenuRevisionTest` cannot fail for the rule it guards

The decision was extracted so it could be tested without a game (`ServerMenuRevision.java:22-23`),
but nothing tests that `FullmoonChannel` asks it. Removing the `STALE` branch or the whole `decide`
call from `FullmoonChannel.java:429-447` leaves all 43 tests green. The doc calls the stale rule
"now … held by `menu/ServerMenuRevisionTest.java`" (line 203); what is held is the trivial function,
not the drop.

### D7 — Medium: evidence provenance

`chest-native-title.png` postdates the doc's commit (claim 7 above), the quoted
log lines belong to the December 5 wayfinding run (claim 6), and the Escape-closing capture does
not exist (claim 8). Each is a small thing; together they mean the "In game" section cannot be
audited from the artefacts it points at.

### D8 — Low: `MenuProtocolTest` does not read the value the server actually sends

`"board"` is never decoded in a test; `"columns"`, which neither end emits, is
(`MenuProtocolTest.java:52-59`). The `BOARD` wire name can change without a red test, and the
`BOARD`-specific classification in `ServerMenuScreen.java:81-85` is exercised only through a
hand-built `MenuProtocol.Layout.BOARD`, never through JSON.

### D9 — Low: `CLOSE` is slot-blind while `BACK` is slot-bound

`ServerMenuEntry.java:42-48`: `BACK` requires slot 0, `CLOSE` requires only material and label. A
barrier named `✖ 닫기` anywhere is reclassified as chrome and disappears from a board. Both
fixtures use slots 0 and 8 (`ServerMenuEntryKindTest.java:26-35`), so the asymmetry is invisible
to the suite.

### D10 — Low: citation drift and the invguard parenthetical

Claim 9 above and claim 4. Neither changes a conclusion; both lower trust in the rest.

## What would change this verdict

- A capture or test of a `GRID` screen that reaches the strip — which requires a production menu
  with 19+ choices, a fact cell and no `layout` key. None exists today.
- Changing `TradeNative.kt:109` to `BOARD` and photographing the trade. That both fixes D1 and
  gives row 27 the evidence the doc claims for it.
- A test that drives `FullmoonChannel.openMenu` (or a seam through it) so the stale drop can go
  red. Until then F2 is code motion, not a guarded rule.
- Filling `COLUMNS` with the same band as `GRID`, or deleting the `COLUMNS` mode, and stating
  which of the two the client intends.
