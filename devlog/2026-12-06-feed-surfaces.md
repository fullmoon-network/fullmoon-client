# Feed surfaces — 2026-12-06

Scope: the client 2.0 companion workstream, slice after `docs/CHEST_GUI_COVERAGE.md`. Branch
`feat/feed-surfaces` off `main` at `09f9dc0`. Mod only; the launcher is untouched, no protocol
change, no new handshake feature, no server change.

- Audited all sixteen feeds the chest page named as "no screen of their own yet". Seven are decoded
  (`network/BridgeProtocol.java:281-294`) and five of those already reached a player — the page's
  sentence was wrong on `main`, and `docs/CHEST_GUI_COVERAGE.md` now says so instead of pointing the
  next slice at work that was already done. The other nine are not decoded at all and have no field
  list anywhere in this repository.
- Surfaced three, ranked in `docs/FEED_SURFACES.md` §2: `notice` (drawn over every surface, not only
  the HUD layer), `tp_result` (a refused warp's reason survives the route book closing), and
  `welcome`/`hud_sync` (the 서버 pane, opened from the in-game menu).
- Each surface carries the three properties the chest review asked for: a test that fails when the
  wiring is dropped, an empty state that returns before it touches a painter, and a way back to the
  game. The wiring tests were mutation-checked: deleting either card draw from either layer, the
  pause-menu row, the `liveMetrics` call, or `setScreen(parent)` each turned a named test red.
- `i3/mod`: 598 tests, 0 failures (564 before; 34 added). `launcher`: 86 tests, 0 failures,
  unchanged.
- Not verified here: the three surfaces against a live backend. A bench needs to show a `notice`
  over a server menu, a refusal landing with no route book open, and the pane in `FALLBACK` and
  `INCOMPATIBLE` — the two modes no unit test can produce from a real payload.
