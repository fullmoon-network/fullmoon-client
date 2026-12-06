package dev.fullmoon.client.network;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertSame;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.Optional;

import org.junit.jupiter.api.Test;

/**
 * What a session does with the two exploration feeds: the mark is a state, the discovery is a card.
 *
 * <p>The mark arrives only when it changes, so the interesting rule is the other direction: a
 * payload that says the same thing must not build a new snapshot, or every surface that compares
 * identity re-renders a strip that did not move. The discovery is the opposite — it is an event, a
 * newer one replaces the card on screen, and the card expires on its own.
 */
final class PresenceFeedTest {
    @Test
    void theMarkIsAStateSoOnlyAChangeIsNews() {
        BridgeState active = BridgeState.apply(BridgeState.connected(0),
            new BridgeProtocol.Welcome(1), 0);

        BridgeState entered = BridgeState.apply(active, new BridgeProtocol.DarkZone(1, true), 10);
        assertTrue(entered.darkZone());
        assertSame(entered, BridgeState.apply(entered, new BridgeProtocol.DarkZone(1, true), 20),
            "the same mark twice is not a change");

        BridgeState left = BridgeState.apply(entered, new BridgeProtocol.DarkZone(1, false), 30);
        assertFalse(left.darkZone());
        assertTrue(left.discovery().isEmpty(), "leaving a zone says nothing about a discovery card");
    }

    @Test
    void aMarkBeforeTheHandshakeOrFromAnotherGenerationIsIgnored() {
        BridgeState waiting = BridgeState.connected(0);
        assertSame(waiting, BridgeState.apply(waiting, new BridgeProtocol.DarkZone(1, true), 10));

        BridgeState active = BridgeState.apply(waiting, new BridgeProtocol.Welcome(1), 20);
        assertSame(active, BridgeState.apply(active, new BridgeProtocol.DarkZone(2, true), 30),
            "a v2 mark would be a message this session never negotiated");
    }

    @Test
    void aNewerDiscoveryReplacesTheCardOnScreen() {
        BridgeState active = BridgeState.apply(BridgeState.connected(0),
            new BridgeProtocol.Welcome(1), 0);
        BridgeState first = BridgeState.apply(active, discovery("bench", "첫 번째 풍경"), 100);
        BridgeState second = BridgeState.apply(first, discovery("ruin", "바람 언덕"), 200);

        assertEquals("ruin", second.discovery().orElseThrow().discovery().zone());
        assertEquals(200, BridgeState.liveDiscovery(second, 300).orElseThrow().receivedAt());
    }

    @Test
    void theCardLivesItsOwnWindowAndThenIsGone() {
        BridgeState active = BridgeState.apply(BridgeState.connected(0),
            new BridgeProtocol.Welcome(1), 0);
        BridgeState found = BridgeState.apply(active, discovery("bench", "첫 번째 풍경"), 1_000);
        long life = BridgeState.DISCOVERY_CARD_MILLIS;

        assertTrue(BridgeState.liveDiscovery(found, 1_000 + life - 1).isPresent());
        assertTrue(BridgeState.liveDiscovery(found, 1_000 + life).isEmpty(),
            "a card that never leaves is a card that covers the next discovery");
    }

    @Test
    void aLoginAndADisconnectClearBoth() {
        BridgeState active = BridgeState.apply(BridgeState.connected(0),
            new BridgeProtocol.Welcome(1), 0);
        BridgeState marked = BridgeState.apply(
            BridgeState.apply(active, new BridgeProtocol.DarkZone(1, true), 10),
            discovery("bench", "첫 번째 풍경"), 20);

        assertFalse(BridgeState.connected(30).darkZone());
        assertTrue(BridgeState.connected(30).discovery().isEmpty());
        assertFalse(BridgeState.disconnected().darkZone());
        assertTrue(BridgeState.disconnected().discovery().isEmpty());
        assertTrue(marked.darkZone(), "the state itself keeps what it was given");
    }

    private static BridgeProtocol.Discovery discovery(String zone, String title) {
        return new BridgeProtocol.Discovery(1, zone, title, "", "normal", false,
            Optional.empty(), 0, false, Optional.empty());
    }
}
