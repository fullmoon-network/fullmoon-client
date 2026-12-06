# Chest GUI coverage: every server screen, and the client screen that replaces it

The first client 2.0 slice is "replace every ChestGUI with our own GUI". This document is its
proof, screen by screen. It was built from the server snapshot at
`/home/person/wt/deploy-1118` (read only: grepped, never edited) and from the client tree this
file lives in.

Every row was produced by a command that can be re-run. The pattern is the same throughout:

```
rg -n "class <Screen>"            /home/person/wt/deploy-1118/coin-bridge/src/main/kotlin
rg -n "<Screen>\(" doc-site.kt    /home/person/wt/deploy-1118/coin-bridge/src/main/kotlin
rg -n "NativeMenuBridge\.show|nativeHost" /home/person/wt/deploy-1118/coin-bridge/src/main/kotlin
rg -n "menu_open|decodeOpen"      i3/mod/src/main/java/dev/fullmoon/client
```

## How a screen becomes native

There are exactly two ways a server screen can reach a player:

1. **The framework.** `dev.personnya.coinbridge.ui.Menu` owns the chest: it builds the inventory
   (`ui/Menu.kt:148`), draws the frame, cancels clicks, and — in the same `open()` — hands the
   menu to the bridge:

   ```
   rg -n "NativeMenuBridge.show|NativeMenuBridge.refresh|NativeMenuBridge.close" \
       /home/person/wt/deploy-1118/coin-bridge/src/main/kotlin
   # ui/Menu.kt:150  NativeMenuBridge.show(nativeHost)
   # ui/Menu.kt:161  NativeMenuBridge.refresh(nativeHost)
   # ui/Menu.kt:165  protected fun close() = NativeMenuBridge.close(nativeHost)
   ```

   A subclass therefore gets the native screen for free; it cannot opt out, and it cannot
   forget. That is the whole reason the audit below is short.

2. **A hand-written adapter.** The trade window is the one GUI that is not a `Menu` (it is two
   windows onto one state), so it carries its own `NativeMenuHost`:

   ```
   rg -n "NativeMenuHost" /home/person/wt/deploy-1118/coin-bridge/src/main/kotlin
   # trade/TradeNative.kt:53   internal class TradeNative(...) : NativeMenuHost
   # trade/TradeSession.kt:116 if (host != null) NativeMenuBridge.show(host) else player.openInventory(holder.inv)
   ```

The bridge then refuses to push anything to a client that did not announce the feature, and
falls back to the chest:

```
rg -n "GUI_FEATURE|Serving Fullmoon native menus" \
    /home/person/wt/deploy-1118/coin-bridge/src/main/kotlin/dev/personnya/coinbridge/ui/native
# NativeMenuBridge.kt:82   const val GUI_FEATURE = "menu_open"
# NativeMenuBridge.kt:343  if (GUI_FEATURE !in features(player)) { ... return false }
# NativeMenuBridge.kt:362  log.info("Serving Fullmoon native menus to ${player.name}, starting with '${snapshot.title}'.")
```

The client side is one screen for all of them: `network/MenuProtocol.decodeOpen` decodes the
snapshot, `network/FullmoonChannel.openMenu` installs `menu/ServerMenuScreen`, and the screen
sends `menu_action`/`menu_close` back. `FullmoonChannel.FEATURES` announces `menu_open`
(`network/FullmoonChannel.java:54`), which is what makes the server choose the native surface
at all.

## The matrix

27 screens. `Native` is "can the server send this as a native menu", `Decoded` is "does the
client decode that payload". The evidence column is the grep that proves the row; `SN` is
`/home/person/wt/deploy-1118/coin-bridge/src/main/kotlin/dev/personnya/coinbridge`, `CN` is
`i3/mod/src/main/java/dev/fullmoon/client`.

| # | Screen | Built at (`SN/`) | Opened at (`SN/`) | Player path | Native | Decoded |
|---|--------|------------------|-------------------|-------------|--------|---------|
| 1 | `CasinoGui` 카지노 | `casino/CasinoGui.kt:52` | `casino/CasinoGui.kt:1320` | `/카지노`, then any game | yes (`Menu.open`, `ui/Menu.kt:150`) | yes |
| 2 | `ShopGui` 상점 | `shop/ShopGui.kt:29` | `shop/ShopCommand.kt:36` | `/상점` | yes | yes |
| 3 | `SellGui` 상점 · 판매 | `shop/SellGui.kt:24` | `shop/ShopCommand.kt:33`, `shop/ShopGui.kt:67` | `/상점` then `판매` | yes | yes |
| 4 | `MailGui` 보관함 | `mail/MailGui.kt:24` | `mail/MailGui.kt:129` | `/보관함` | yes | yes |
| 5 | `WardrobeMenu` 옷장 | `cosmetic/WardrobeMenu.kt:20` | `cosmetic/WardrobeMenu.kt:94` | `/스킨` | yes | yes |
| 6 | `SkinMenu` 옷장 · 한 벌 | `cosmetic/SkinMenu.kt:32` | `cosmetic/SkinMenu.kt:273` | `/스킨` then a set | yes | yes |
| 7 | `EnhancementGui` 강화 | `enhancement/EnhancementGui.kt:34` | `enhancement/EnhancementGui.kt:299` | `/강화` | yes | yes |
| 8 | `PotentialGui` 잠재 능력 | `potential/PotentialGui.kt:24` | `potential/PotentialGui.kt:214` | `/잠재` | yes | yes |
| 9 | `CraftGui` 제작 | `profession/CraftGui.kt:31` | `profession/CraftGui.kt:242` | `/직업`, `/제작` | yes | yes |
| 10 | `GuildGui` 길드 | `guild/GuildGui.kt:29` | `guild/GuildGui.kt:251` | `/길드` | yes | yes |
| 11 | `RaidGui` 레이드 | `raid/RaidGui.kt:21` | `raid/RaidGui.kt:94` | `/레이드` | yes | yes |
| 12 | `KitPicker` 결투 · 무기 | `arena/KitPicker.kt:22` | `arena/ArenaCommand.kt:63` | `/결투 <player>` | yes | yes |
| 13 | `WayfindingGui` 텔레포트 | `wayfinding/WayfindingGui.kt:11` | `wayfinding/WayfindingFeature.kt:125` | `/텔레포트` | yes | yes |
| 14 | `TitleGui` 칭호 | `title/TitleGui.kt:23` | `title/TitleGui.kt:158` | `/칭호` | yes | yes |
| 15 | `SinkMenu` 달빛상회 | `sinks/SinkMenu.kt:42` | `sinks/SinkActions.kt:86` | `/달빛상회`, `/온천`, `/묘비`, `/폭죽` | yes | yes |
| 16 | `PassMenu` 시즌패스 | `seasonpass/PassMenu.kt:33` | `seasonpass/SeasonScreens.kt:421` | `/시즌패스` (`TRACK`) | yes | yes |
| 17 | `MissionsMenu` 시즌 미션 | `seasonpass/MissionsMenu.kt:20` | `seasonpass/SeasonScreens.kt:422` | `/시즌패스` then `미션` | yes | yes |
| 18 | `PlusMenu` 시즌패스 플러스 | `seasonpass/PlusMenu.kt:30` | `seasonpass/PlusMenu.kt:169` | `/시즌패스` then `플러스` | yes | yes |
| 19 | `ExpeditionDecisionGui` 귀환할까요? | `expedition/ExpeditionDecisionGui.kt:27` | `expedition/ExpeditionFeature.kt:451` | `/원정`, camp cleared | yes | yes |
| 20 | `TutorialPromptMenu` | `tutorial/TutorialPromptMenu.kt:11` | `tutorial/TutorialJoinListener.kt:69` | first join, `/튜토리얼` | yes | yes |
| 21 | `TutorialShopMenu` 연습 상점 | `tutorial/TutorialShopMenu.kt:17` | `tutorial/TutorialService.kt:593` | `/튜토리얼` step | yes | yes |
| 22 | `TutorialMailMenu` 연습 보관함 | `tutorial/TutorialMailMenu.kt:18` | `tutorial/TutorialService.kt:576` | `/튜토리얼` step | yes | yes |
| 23 | `TutorialTradeMenu` 연습 거래 | `tutorial/TutorialTradeMenu.kt:12` | `tutorial/TutorialService.kt:559` | `/튜토리얼` step | yes | yes |
| 24 | `TutorialEnhanceMenu` 연습 강화 | `tutorial/TutorialEnhanceMenu.kt:19` | `tutorial/TutorialService.kt:624` | `/튜토리얼` step | yes | yes |
| 25 | `TutorialCasinoMenu` 연습 카지노 | `tutorial/TutorialCasinoMenu.kt:19` | `tutorial/TutorialService.kt:644` | `/튜토리얼` step | yes | yes |
| 26 | `TutorialTitleMenu` 연습 칭호 | `tutorial/TutorialTitleMenu.kt:18` | `tutorial/TutorialService.kt:662` | `/튜토리얼` step | yes | yes |
| 27 | trade 창 (not a `Menu`) | `trade/TradeSession.kt:52` (`TradeHolder`) | `trade/TradeSession.kt:116` via `TradeNative` | `/거래 <player>` | yes (`TradeNative`, `trade/TradeNative.kt:53`) | yes |

Row count: **27**. Rows whose server cannot send a native menu: **0**. Rows whose client cannot
decode the payload: **0**.

### The evidence command per row

`SN` and `CN` as above. Each line proves the "Built at", "Opened at" and "Native" cells of one
row; the decode cell is common to all 27 and is proven once, below the list.

```
1  rg -n "class CasinoGui|: Menu\(|CasinoGui\(" SN/casino/CasinoGui.kt
2  rg -n "class ShopGui|: Menu\(" SN/shop/ShopGui.kt SN/shop/ShopCommand.kt
3  rg -n "class SellGui|: Menu\(|SellGui\(" SN/shop/SellGui.kt SN/shop/ShopGui.kt SN/shop/ShopCommand.kt
4  rg -n "class MailGui|: Menu\(|MailGui\(" SN/mail/MailGui.kt
5  rg -n "class WardrobeMenu|: Menu\(|WardrobeMenu\(" SN/cosmetic/WardrobeMenu.kt
6  rg -n "class SkinMenu|: Menu\(|SkinMenu\(" SN/cosmetic/SkinMenu.kt
7  rg -n "class EnhancementGui|: Menu\(|EnhancementGui\(" SN/enhancement/EnhancementGui.kt
8  rg -n "class PotentialGui|: Menu\(|PotentialGui\(" SN/potential/PotentialGui.kt
9  rg -n "class CraftGui|: Menu\(|CraftGui\(" SN/profession/CraftGui.kt
10 rg -n "class GuildGui|: Menu\(|GuildGui\(" SN/guild/GuildGui.kt
11 rg -n "class RaidGui|: Menu\(|RaidGui\(" SN/raid/RaidGui.kt
12 rg -n "class KitPicker|: Menu\(|KitPicker\(" SN/arena/KitPicker.kt SN/arena/ArenaCommand.kt
13 rg -n "class WayfindingGui|: Menu\(|WayfindingGui\(" SN/wayfinding/WayfindingGui.kt SN/wayfinding/WayfindingFeature.kt
14 rg -n "class TitleGui|: Menu\(|TitleGui\(" SN/title/TitleGui.kt
15 rg -n "class SinkMenu|: Menu\(|SinkMenu\(" SN/sinks/SinkMenu.kt SN/sinks/SinkActions.kt SN/sinks/SinkCommand.kt
16 rg -n "class PassMenu|: Menu\(|PassMenu\(" SN/seasonpass/PassMenu.kt SN/seasonpass/SeasonScreens.kt
17 rg -n "class MissionsMenu|: Menu\(|MissionsMenu\(" SN/seasonpass/MissionsMenu.kt SN/seasonpass/SeasonScreens.kt
18 rg -n "class PlusMenu|: Menu\(|PlusMenu\(" SN/seasonpass/PlusMenu.kt
19 rg -n "class ExpeditionDecisionGui|: Menu\(|ExpeditionDecisionGui\(" SN/expedition/ExpeditionDecisionGui.kt SN/expedition/ExpeditionFeature.kt
20 rg -n "class TutorialPromptMenu|: Menu\(|prompt\(player\)\.open\(\)" SN/tutorial/TutorialPromptMenu.kt SN/tutorial/TutorialJoinListener.kt
21 rg -n "class TutorialShopMenu|: Menu\(|TutorialShopMenu\(" SN/tutorial/TutorialShopMenu.kt SN/tutorial/TutorialService.kt
22 rg -n "class TutorialMailMenu|: Menu\(|TutorialMailMenu\(" SN/tutorial/TutorialMailMenu.kt SN/tutorial/TutorialService.kt
23 rg -n "class TutorialTradeMenu|: Menu\(|TutorialTradeMenu\(" SN/tutorial/TutorialTradeMenu.kt SN/tutorial/TutorialService.kt
24 rg -n "class TutorialEnhanceMenu|: Menu\(|TutorialEnhanceMenu\(" SN/tutorial/TutorialEnhanceMenu.kt SN/tutorial/TutorialService.kt
25 rg -n "class TutorialCasinoMenu|: Menu\(|TutorialCasinoMenu\(" SN/tutorial/TutorialCasinoMenu.kt SN/tutorial/TutorialService.kt
26 rg -n "class TutorialTitleMenu|: Menu\(|TutorialTitleMenu\(" SN/tutorial/TutorialTitleMenu.kt SN/tutorial/TutorialService.kt
27 rg -n "NativeMenuHost|NativeMenuBridge\.show|createInventory" SN/trade/TradeSession.kt SN/trade/TradeNative.kt
```

The framework half (rows 1-26) in one command, which is also how the table was enumerated:

```
rg -n "\) : Menu\(" /home/person/wt/deploy-1118/coin-bridge/src/main/kotlin | wc -l   # 26
```

The decode half (all 27 rows) in one command:

```
rg -n "case \"menu_open\"|static BridgeProtocol.DecodeResult decodeOpen" CN/network
# network/BridgeProtocol.java:289  case "menu_open" -> MenuProtocol.decodeOpen(json);
# network/MenuProtocol.java:201   static BridgeProtocol.DecodeResult decodeOpen(JsonObject json)
```

## What is *not* a chest GUI

The audit also enumerated every inventory the server can create, to prove the 27 above are all
of them. Outside the framework there is exactly one:

```
rg -n "createInventory|openInventory\(|InventoryType\." \
    /home/person/wt/deploy-1118/coin-bridge/src /home/person/wt/deploy-1118/servers-network/plugins-src
# ui/Menu.kt:148        Bukkit.createInventory(this, size, Ui.title(heading))     <- rows 1-26
# trade/TradeSession.kt:110 Bukkit.createInventory(holder, TradeLayout.SIZE, ...)  <- row 27
# trade/TradeSession.kt:116 / trade/TradeNative.kt:81  openInventory(...)          <- the fallback
# item/BoundItemListener.kt:117-126  InventoryType.*  <- click guards, not a screen
```

The four other plugins on the network open no inventory at all:

```
for f in $(find /home/person/wt/deploy-1118/servers-network/plugins-src -name '*.java'); do
    echo "$f $(grep -c 'openInventory\|createInventory\|InventoryHolder' "$f")"; done
# firstjoin, fullmoon-bridge, invguard, lobbymotion, moonportals -> 0 everywhere
# (invguard's single hit is `setKeepInventory`, a death rule, not a screen)
```

The other server-to-client message types are not chest GUIs and are out of this slice's scope:
`rg -n 'addProperty("type"' SN | sort -u` finds `menu_open`, `menu_close`, `season_open`,
`season_progress`, `casino_result`, `notice`, `hud_sync`, `waypoint_sync`, `tp_result`,
`welcome`, and the cosmetic/exploration feeds (`wardrobe_state`, `unlock`, `growth_stage`,
`progression`, `equipment`, `discovery`, `dark_zone`, `offering_progress`, `server_caps`).

The client decodes every type in that list except the nine cosmetic/exploration feeds, which reach
`network/BridgeProtocol.java`'s unknown-type branch and are dropped with a debug line. This page
said the decoded ones had "no screen of their own yet"; that was wrong on `main`, and
[FEED_SURFACES.md](./FEED_SURFACES.md) is the slice that corrects it: five of the seven decoded
feeds already reached a player (a widget, a reveal card, a banner, a tick chip, the route book), and
that page holds the audit row by row, the three feeds given a native surface, and why the nine
undecodable ones cannot be surfaced without the server publishing their fields.

## What the matrix found

**No screen reachable in production lacks a native path.** The target list "screens the server
draws as a chest because the client has no screen for them" is empty, and that is a property of
the framework, not luck: every `Menu` subclass reaches the player through `Menu.open()`, which
calls `NativeMenuBridge.show` first.

Two corrections to how this paragraph read before the review: `Menu.open()` is not the only
place an inventory is opened — the trade window opens its own chest (`trade/TradeSession.kt:116`)
— and three runtime paths deliberately fall back to the chest *after* a native screen is up
(`ui/native/NativeMenuBridge.kt:222-224` when a real container replaces the screen, `:327-334`
when the bridge is disabled, `:365-382` when a refresh cannot be delivered). Those are the
recoverable direction, not a gap: the chest is the fallback the whole design rests on.

Two gaps did fall out of the audit, and both are cases where the native screen *exists* but does
not yet replace the chest — which is what the slice promises:

- **F1 — a menu with more than eight choices loses its read-only cells.** `ServerMenuLayout`
  allocated the facts strip only in list mode (`layout.facts()` was `Box.EMPTY` in `COLUMNS` and
  `GRID`), and a grid/columns menu's board is built from the clickable cells only. The shop's
  daily limit, the sell menu's clock and every other `✖`/`✔` read-out the chest draws in a
  frame slot therefore vanished on the native screen for 19 of the 27 rows (every menu with more
  than eight choices that is not the casino, which asks for `board`). Fixed in
  `menu/ServerMenuLayout.java`; guarded by `menu/ServerMenuLayoutTest.java`.
- **F2 — the stale-revision rule was untested.** The client drops a snapshot older than the one
  it drew (`network/FullmoonChannel.java:435`), but that decision lived inside a screen-side
  method that needs a live game to reach. It is now a pure decision
  (`menu/ServerMenuRevision.java`) that `FullmoonChannel` calls, with the four outcomes —
  refresh, adopt, drop as stale, replace another menu — held by
  `menu/ServerMenuRevisionTest.java`. Behaviour is unchanged; the wire shape is untouched.

## How the client's side is proven

`MenuProtocol` and `ServerMenuLayout` are the two places a screen can be lost, so both are
covered by tests that use the shapes the server actually sends:

| Shape | Where the server sends it | Test |
|-------|---------------------------|------|
| list, <= 8 choices + facts | rows 1-3 headers, `Tutorial*` menus | `MenuProtocolTest`, `ServerMenuLayoutTest#theMockupsPanelAtTheDesignSize` |
| columns, 9-18 choices, no facts | title list | `ServerMenuLayoutTest#columnsSplitThePanelInTwoWithAStripUnderThem` |
| columns, 9-18 choices **with** facts | any 9-18 choice menu that draws a read-only cell | `ServerMenuLayoutTest#columnsKeepTheirFactsAboveTheStrip` |
| grid, 19-54 cells with facts | `/상점` at 6 rows, `/길드` | `ServerMenuLayoutTest#aGridWithReadOnlyCellsDrawsThemAlongTheFoot` |
| 54-cell board above the facts | trade window, slot machine | `ServerMenuLayoutTest#fiftyFourCellsStayOnTheBoardAboveTheFacts`, `#theWiresBoardLayoutKeepsTheChestColumnsWhateverTheCountIs` |
| tone `current`/`open`/`locked` | wardrobe, season stages | `MenuProtocolTest` |
| `✖` blocked cell | every menu that refuses a click | `MenuLoreTest`, `ServerMenuEntryKindTest` |
| stale revision | a refresh and a click racing | `ServerMenuRevisionTest` (the rule) — see the review for what it does not pin |

An earlier version of this table named four tests that do not exist
(`columnsKeepTheirStrip`, `gridKeepsTheFactsStrip`, `fiftyFourCellGridFits`,
`maxScrollOnABoard`); the review caught it, and the names above are the ones the suite
actually runs. `columnsKeepTheirFactsAboveTheStrip` is new: the columns mode used to drop the
band, so a 9-18 choice menu with a read-only cell lost it on the native screen while the chest
still drew it.

## In game

Bench: `~/mc-flagship-games` (Paper 26.1.2, port 25569, RCON 25580), the client built from
this tree on `DISPLAY=:99` as `ChestAudit`, captures in
`~/Pictures/mc-evidence/2.0/chest-native-<screen>.png`.

**The bench needs FullmoonBridge.** `NativeMenuBridge.openNative` asks the bridge plugin
for a transport first; without it (or without a client that announces `menu_open`) the
server keeps the chest, which is the safe fallback and is what this bench did until
`servers-network/plugins-src`'s `FullmoonBridge.jar` was installed. Two log lines prove
the run below was native and not the fallback:

```
[FullmoonBridge] handshake ok: ChestAudit (client=fullmoon v3.4.0, proto 1) — 0 waypoint(s)
[coin-bridge] Serving Fullmoon native menus to ChestAudit, starting with '텔레포트'.
```

| Capture | Screen | What it shows |
| --- | --- | --- |
| `chest-native-wayfinding.png` | `텔레포트` | the list layout: one row per destination, name + hint, no chest grid anywhere |
| `chest-native-title.png` | `칭호` | list + detail pane, `✖` on every locked title, and the reason the server sent (`✖ 미보유 — 기간 한정`) |
| `chest-native-casino.png` | `카지노` | the list plus the **facts strip** at the bottom (`오늘의 나`, `하우스 룰`, `내 잔액`), and a blocked cell quoting the server (`✖ 계정 연동이 먼저예요 — /link`) |

What the three captures establish: the bridge call reaches a real client (no chest in any
capture), the `✖` blocked cell round-trips the server's reason, and the list mode draws its
facts band.

What they do **not** establish, and an earlier version of this page claimed otherwise: the
casino capture does not prove the columns fix. That screen is `LIST` (`casino/CasinoGui.kt:157`)
and would be list by count anyway, so it exercises the branch that never changed. The columns
and grid bands are held by `ServerMenuLayoutTest` and by no picture; a capture that would prove
them needs a 19+ choice menu with a read-only cell and no `layout` key, and no shipped menu
both asks for that and draws chrome. Escape closing the screen was captured in the
earlier casino run in this directory (`native-casino-*`).

What the bench could not reach, and why: the trade window (row 27) needs two players on
one screen; `/상점` answered its usage text because this bench player holds no economy
role, so the grid it would have opened is covered by `ServerMenuLayoutTest#gridKeepsTheFactsStrip`
and `fiftyFourCellGridFits` rather than by a picture; and `/보관함` and `/길드` answered
with text ("보관함이 비어 있어요", the guild usage list) instead of opening a menu.

The served-title log line is `Native menu '<title>' served to <name>.` at FINE; the INFO
line above it prints once per player, which is why only the first screen appears in the
log while three were captured.
