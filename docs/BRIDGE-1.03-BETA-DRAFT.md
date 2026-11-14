# `fullmoon:v1` wardrobe extension — 1.03 Beta DRAFT

> **Status: DRAFT for review.** Not approved, not implemented, not merged into
> [BRIDGE.md](./BRIDGE.md). This draft extends the public `fullmoon:v1`
> contract for the 1.03 Beta release (server-authoritative wardrobe,
> unlock/progression events, capability negotiation). It follows the existing
> contract's rules: the server owns all authority, the client renders state
> and sends validated intents, and every client message is treated as forged.
> Feedback and protocol changes land here first; BRIDGE.md is updated only
> after the server plugin and client mod both implement and test a feature.

## Goals and non-goals

Goals (1.03 Beta first increment, per docs/FUTURE_RELEASE_CONCEPTS.md §14.3):

1. A server-authoritative **wardrobe** state the client renders natively:
   owned cosmetic series, per-cosmetic growth stage, equipped state and claim
   state.
2. **Unlock/progression push events** so the client shows growth toasts and
   progress without polling.
3. **Capability negotiation** so old clients and old servers keep working:
   every new event is gated on an advertised feature name, and a session
   without the feature never receives the new messages.

Non-goals for this increment:

- Native screens beyond the wardrobe screen itself (comparison, season
  progress graphs and equipment previews are later increments on the same
  contract).
- Collection sharing, emotes, themed or kill effects (assumed out of 1.03
  Beta).
- Any combat-power coupling: growth stages change appearance only. A cosmetic
  never alters attack, defense, speed or drop tables (FUTURE_RELEASE_CONCEPTS
  §3, §11 invariant 1).

## Versioning and capability negotiation

The existing handshake stays the single negotiation point. This draft adds
**one feature name**: `wardrobe_v1`.

```text
C -> S  {"type":"hello","proto":1,"client":"fullmoon","version":"3.3.0",
         "features":["season_v1","season_hud","wardrobe_v1"],
         "packs":[...],
         "catalog":{"wardrobe":"<server-catalog-etag>"}}
```

Rules:

1. The server sends wardrobe events only to sessions whose `features` include
   `wardrobe_v1`. A session without it gets the existing chest/menu fallback
   and nothing else — same rule as `season_v1` today.
2. `catalog` is optional in the hello. When present it names the client's
   cached cosmetic-catalog generation (an opaque server-issued tag). The
   server compares it with its current catalog generation and may respond with
   `catalog_sync` (below) or simply include full snapshots in
   `wardrobe_open`. Absent or unknown tags are not errors; the server answers
   with a full snapshot, never a delta, in that case.
3. Protocol number stays `1`. All new message types are additive: a peer that
   does not know a type ignores the frame. The existing rule "additive fields
   that old readers can safely ignore do not require a protocol bump" is kept;
   any change that would confuse an old reader gets a `proto` bump instead.
4. There is still no renegotiation within a session: a client that starts
   without `wardrobe_v1` cannot upgrade mid-session. It reconnects to gain the
   capability.

## Catalog sync policy

This answers the open question "how do cached client assets and
server-delivered cosmetic versions stay in sync?" at the contract level:

1. The server owns a monotonically increasing **catalog generation tag** for
   the cosmetic catalog (art, names, stage metadata). The tag travels in every
   `wardrobe_open` and `catalog_sync`.
2. The client caches the catalog content under that tag and reports the tag in
   its handshake `catalog` field.
3. On a tag mismatch the server sends either a full `wardrobe_open` snapshot
   (small drift) or a `catalog_sync` payload carrying the changed catalog
   entries plus the new tag (larger drift, explicit fan-out). The client
   replaces its cached generation atomically and only then renders the new
   content; on parse failure it keeps the old generation and renders the
   fallback, exactly like a malformed field today.
4. The resource-pack channel is unchanged: art still ships through packs with
   the existing SHA-1 handshake; the catalog tag covers *metadata* (names,
   stage ordering, keys), not art files. A pack mismatch follows the existing
   pack rules.

## New messages

All payloads fit the 32,767-byte plugin-message limit like every existing
frame. Every field validation failure rejects the whole snapshot/message the
same way a malformed menu rejects it today.

### `wardrobe_open` (S -> C)

Complete snapshot, same philosophy as `menu_open` and `season_open`: the
server sends the full state, the client never predicts.

```json
{
  "type": "wardrobe_open",
  "proto": 1,
  "catalog": "wgen-20261114-01",
  "series": [
    {
      "id": "moon_sword",
      "name_key": "fullmoon.wardrobe.moon_sword",
      "kind": "sword",
      "stages": ["crescent", "half_moon", "full_moon"],
      "stage": 2,
      "owned": true,
      "claimable": false,
      "equipped": true,
      "source_key": "fullmoon.wardrobe.source.seasonpass",
      "preview_key": "fullmoon.wardrobe.preview.moon_sword"
    },
    {
      "id": "minotaur_sword",
      "name_key": "fullmoon.wardrobe.minotaur_sword",
      "kind": "sword",
      "stages": ["base", "awakened"],
      "stage": 0,
      "owned": false,
      "claimable": false,
      "equipped": false,
      "source_key": "fullmoon.wardrobe.source.later",
      "locked_key": "fullmoon.wardrobe.locked.minotaur"
    }
  ],
  "equipped": {"sword": "moon_sword"}
}
```

Rules:

1. `catalog` is the current generation tag (40-character limit, opaque).
2. `series[].id` matches `[a-z0-9][a-z0-9_-]{0,63}`; duplicates are invalid.
3. `stages` is 1..16 ordered stage ids; `stage` is the owned growth index,
   `0` when unowned or not started. `stage <= stages.length`.
4. `name_key`, `source_key`, `preview_key`, `locked_key` are client lang keys
   resolved at render time (the client never receives player-facing prose from
   the server — the 1.03 localization lesson applied at the protocol level).
5. `owned`, `claimable`, `equipped` are booleans. At most one series per
   `kind` may be `equipped`.
6. `equipped` is the per-`kind` equipped map; the server validates it against
   the series list. Malformed maps reject the snapshot.
7. Snapshot replaces the previous wardrobe state entirely; there are no
   partial wardrobe updates inside `wardrobe_open`.

### `wardrobe_sync` (S -> C)

Delta push for unlock/progression changes while the wardrobe screen is closed.
The client shows a toast (if any) and merges the entry by `id`.

```json
{
  "type": "wardrobe_sync",
  "proto": 1,
  "catalog": "wgen-20261114-01",
  "series": [
    {"id": "moon_sword", "stage": 3, "owned": true,
     "claimable": false, "equipped": true}
  ]
}
```

Rules: same field validation as `wardrobe_open` entries; the merge is by
`id`; an unknown `id` is ignored (it will arrive in the next full open); the
`catalog` tag must match the client's current generation or the client drops
the sync and requests nothing (the next open will be a full snapshot anyway).

### `catalog_sync` (S -> C)

Carries changed catalog entries with the new generation tag (rule 3 above).
The client replaces the cached generation, then applies the entries, then
re-renders. Order inside the payload is authoritative for replay.

### `wardrobe_action` (C -> S)

```text
C -> S  {"type":"wardrobe_action","action":"equip","series":"moon_sword"}
C -> S  {"type":"wardrobe_action","action":"unequip","kind":"sword"}
C -> S  {"type":"wardrobe_action","action":"claim","series":"moon_sword"}
C -> S  {"type":"wardrobe_action","action":"preview","series":"moon_sword"}
```

Rules:

1. The server re-runs all authority checks: ownership, claim availability,
   season bounds (1.10), cooldowns and permissions. The client's message is a
   request, never a state change.
2. `equip`/`unequip` target one `kind` at a time; equipping replaces the
   current `equipped` entry for that kind.
3. A successful action produces a fresh `wardrobe_open` (or `wardrobe_sync`
   when only counters changed); the client does not predict the result — same
   rule as `menu_action`.
4. `preview` is presentation-only and may be rate-limited by the server
   without consequence.

### `wardrobe_close` (C -> S)

Notifies the server the native wardrobe screen was dismissed, mirroring
`season_close`. The server stops streaming wardrobe syncs to that session
until the next open.

## Server state contract (the 1.10 foundation)

The wardrobe snapshot is deliberately shaped so the 1.10 Beta ten-stage
seasonal gear is a schema extension, not a rewrite:

1. `stages` is already an ordered list; 1.10 turns its length into 10 and adds
   `season_id` + `upgrade_until` fields per series (season-bounded upgrades).
2. Stage retention at season end = the server freezes `stage` while clearing
   `claimable`; no schema change, only a lifecycle rule.
3. The free base-set grant is an `owned:true, stage:0` row created by a
   server-side grant at season start — an authority event, not a client
   concept.
4. Per-item stage tracking (the open §4 question) stays open; the current
   schema supports either by changing whether `stage` sits on the series or
   the item.

## Invariants carried over

1. Server authority is untouched: the wardrobe never grants gameplay power;
   every action is re-validated; snapshots are presentation.
2. Vanilla fallback: a player without the client, without `wardrobe_v1`, or
   with a failed handshake uses the existing chest/menu path. The server keeps
   that path working for as long as the optional client exists.
3. Player-facing text never travels in protocol frames — only lang keys
   (client-side localization, the 1.03 localization correction's lesson).
4. Payload size limits, malformed-field rejection, replay/stale rejection and
   the no-renegotiation rule are inherited from BRIDGE.md unchanged.

## Open questions before implementation

1. Does `wardrobe_open` need pagination when the series count grows beyond the
   packet limit (e.g. a `page` field), or is the 1..16-stage × small-series
   count safely under 32 KB?
2. Should `preview` also be available for unowned series (the draft allows
   it), or restricted to owned ones to keep locked content hidden?
3. Does the client need a `wardrobe_nack` (rejection notice) so the screen can
   show why an action failed, or does the server simply answer with a fresh
   snapshot and let the chat line carry the reason (the casino pattern)?
4. Toast policy: which `wardrobe_sync` changes should surface a toast, and is
   that a client-side preference or a server flag on the sync?

## Verification plan (before leaving DRAFT)

1. Contract tests server-side: snapshot validation, authority re-checks,
   idempotent actions, stale/replay rejection.
2. Contract tests client-side: render from real lang tables, fallback without
   `wardrobe_v1`, malformed-field rejection, catalog generation swap.
3. A real-account session proving: equip → server snapshot → client render →
   vanilla fallback for the same player on a vanilla client.
4. Payload-size check with a realistic catalog (16 stages × 12 series) under
   the 32,767-byte frame limit.
