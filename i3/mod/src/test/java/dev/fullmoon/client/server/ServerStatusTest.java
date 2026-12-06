package dev.fullmoon.client.server;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;

import dev.fullmoon.client.network.BridgeProtocol;
import dev.fullmoon.client.network.BridgeState;

import org.junit.jupiter.api.Test;

/**
 * What the 서버 pane reads off the two feeds it exists for: {@code welcome}, which is the
 * handshake's own result, and {@code hud_sync}, whose figures used to ride a one-line chip.
 *
 * <p>Every case is built through {@link BridgeState#apply}, the same path a real payload takes, so
 * this holds the pane to the snapshot the channel actually keeps rather than to a state the test
 * invented. The staleness case is the one that matters most: a server that stops sending must stop
 * being drawn as healthy, and the pane is not allowed to keep a figure alive past the window the
 * HUD chip already honours.
 */
final class ServerStatusTest {
    private static final BridgeProtocol.Waypoint GATE =
        new BridgeProtocol.Waypoint("palace_gate", "Fullmoon Palace Gate", "moon",
            500, 72, -140, "lobby", "palace", "warp.palace");
    private static final BridgeProtocol.Waypoint KEEP =
        new BridgeProtocol.Waypoint("north_keep", "North Keep", "moon",
            -80, 64, 240, "world", "keep", "");

    @Test
    void beforeAHandshakeThePaneSaysSoAndInventsNothing() {
        ServerStatus waiting = ServerStatus.of(BridgeState.connected(1_000), 1_000);

        assertEquals(BridgeState.Mode.WAITING, waiting.mode());
        assertEquals("fullmoon.server.link.waiting", waiting.stateKey());
        assertEquals(0, waiting.protocol());
        assertEquals(0, waiting.waypoints());
        assertTrue(waiting.figures().isEmpty(), "no tick figure before the server has sent one");
        assertFalse(waiting.bridges());
    }

    @Test
    void anActiveSessionReportsTheAcceptedProtocolAndTheRoutesItCarries() {
        BridgeState active = BridgeState.apply(BridgeState.connected(1_000),
            new BridgeProtocol.Welcome(1, List.of(GATE, KEEP)), 1_100);
        ServerStatus status = ServerStatus.of(active, 1_100);

        assertEquals("fullmoon.server.link.active", status.stateKey());
        assertEquals(1, status.protocol());
        assertEquals(2, status.waypoints());
        assertTrue(status.bridges());
    }

    @Test
    void bothWaysOfFallingBackSayWhichOneHappened() {
        ServerStatus older = ServerStatus.of(BridgeState.apply(BridgeState.connected(1_000),
            new BridgeProtocol.Welcome(0, List.of()), 1_100), 1_100);
        ServerStatus newer = ServerStatus.of(BridgeState.apply(BridgeState.connected(1_000),
            new BridgeProtocol.Welcome(2, List.of()), 1_100), 1_100);

        assertEquals("fullmoon.server.link.fallback", older.stateKey());
        assertEquals("fullmoon.server.link.incompatible", newer.stateKey());
        assertEquals(2, newer.protocol(), "the pane names the protocol the server actually speaks");
        assertFalse(older.bridges());
        assertFalse(newer.bridges());
    }

    @Test
    void theTickFiguresAreRoundedTheWayTheHudChipsRoundThem() {
        BridgeState active = BridgeState.apply(BridgeState.connected(1_000),
            new BridgeProtocol.Welcome(1, List.of(GATE)), 1_100);
        BridgeState synced = BridgeState.apply(active,
            new BridgeProtocol.HudSync(1, 4, 19.6, 50.4), 2_000);
        ServerStatus status = ServerStatus.of(synced, 2_000);

        assertEquals(20, status.figures().orElseThrow().tps());
        assertEquals(50, status.figures().orElseThrow().millis());
        assertEquals(0, status.figures().orElseThrow().ageMillis());
        assertEquals(4_999, ServerStatus.of(synced, 6_999).figures().orElseThrow().ageMillis());
    }

    @Test
    void aServerThatStopsSendingLosesItsFiguresEntirely() {
        BridgeState active = BridgeState.apply(BridgeState.connected(1_000),
            new BridgeProtocol.Welcome(1, List.of(GATE)), 1_100);
        BridgeState synced = BridgeState.apply(active,
            new BridgeProtocol.HudSync(1, 4, 19.6, 50.4), 2_000);

        assertTrue(ServerStatus.of(synced, 2_000 + BridgeState.METRICS_STALE_MILLIS - 1)
            .figures().isPresent());
        assertTrue(ServerStatus.of(synced, 2_000 + BridgeState.METRICS_STALE_MILLIS)
            .figures().isEmpty(),
            "past the bridge's own window there is no figure to draw, only an empty row");
        assertTrue(ServerStatus.of(synced, 2_000 + BridgeState.METRICS_STALE_MILLIS).bridges(),
            "the link itself is still up; only the health figures went stale");
    }
}
