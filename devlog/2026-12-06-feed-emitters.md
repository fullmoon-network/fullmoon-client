# Feed emitters and two exploration surfaces — 2026-12-06

Scope: the client 2.0 companion workstream, second slice after `docs/FEED_SURFACES.md`. Branch
`feat/feed-emitters` off `main` at `22419e4`. Mod and docs only; no protocol change (the shapes were
already on the wire), no new handshake feature, no server edit.

- Read the nine feeds from their emitters in a detached worktree of the server repository
  (`/home/person/wt/feeds-server`, HEAD `ae0221d7`); `/home/person/wt/deploy-1118` was never opened
  or written. Every field now carries a `file:line` in `docs/BRIDGE.md`, together with the two
  things no client document had: the v2 family speaks `proto: 2` while the handshake stays at 1, and
  each of its messages needs its own hello feature.
- `notice` and `hud_sync` have no emitter in that tree at all: the only `notice` is a nested object
  of `season_open` and `wardrobe_state`, and `hud_sync` appears nowhere but prose. Both rows were
  added to `docs/BRIDGE.md` from the client's decoder bounds, with the absence stated.
- Surfaced the two that matter: `dark_zone` as a HUD strip and `discovery` as a card. Both are the
  two feeds whose fallback the server suppresses once a client handshakes, so dropping them made the
  client worse than vanilla — dangerous for a PvP zone, and a lost paid find for a discovery.
- 24 tests added (622 total, 0 failures) and each wiring guard mutation-checked: removing either
  decode case, either `BridgeState` branch, the strip's registration or the card's two draw sites
  turns `PresenceWiringTest` red.
- Not verified here: a live mark entered and left, and a real discovery card against a 200-character
  line. The bench is in use; `docs/FEED_SURFACES.md` §6 lists both, plus the amounts neither surface
  can draw honestly (§9).
