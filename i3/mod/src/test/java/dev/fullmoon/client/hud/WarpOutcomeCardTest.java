package dev.fullmoon.client.hud;

import static org.junit.jupiter.api.Assertions.assertDoesNotThrow;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;
import java.util.Optional;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.network.BridgeProtocol;
import dev.fullmoon.client.network.BridgeState;
import dev.fullmoon.client.render.Painter;

import org.junit.jupiter.api.Test;

/**
 * The warp receipt: what a refused {@code tp_result} says, for how long, and in which colour.
 *
 * <p>The point of the card is the case the route screen cannot cover — the player asked to be
 * moved and closed the screen — so the cases that matter are the refusal with a reason, a
 * destination that has left the snapshot, and the two failures the client records itself when no
 * {@code tp_result} ever arrives. A success is deliberately absent: the server moves the player and
 * chat is the record, so a card there would be the client narrating a teleport that already
 * happened.
 */
final class WarpOutcomeCardTest {
    private static final BridgeProtocol.Waypoint GATE =
        new BridgeProtocol.Waypoint("palace_gate", "Fullmoon Palace Gate", "moon",
            500, 72, -140, "lobby", "palace", "warp.palace");

    @Test
    void aRefusalNamesTheDestinationAndTheServersReason() {
        WarpOutcomeCard.Receipt receipt = WarpOutcomeCard.receipt(
            Optional.of(new BridgeState.WarpOutcome("palace_gate", false, "cooldown", 1_000)),
            List.of(GATE)).orElseThrow();

        assertEquals("Fullmoon Palace Gate", receipt.destination());
        assertEquals("cooldown", receipt.reasonKey());
        assertEquals(1_000, receipt.receivedAt());
    }

    @Test
    void aDestinationThatLeftTheSnapshotKeepsTheIdThePlayerAskedFor() {
        WarpOutcomeCard.Receipt receipt = WarpOutcomeCard.receipt(
            Optional.of(new BridgeState.WarpOutcome("old_gate", false, "unloaded", 1_000)),
            List.of(GATE)).orElseThrow();

        assertEquals("old_gate", receipt.destination(),
            "an id is the truth; a name the snapshot no longer holds would be invented");
    }

    @Test
    void aSuccessfulWarpIsNotTheCardsBusiness() {
        assertTrue(WarpOutcomeCard.receipt(
            Optional.of(new BridgeState.WarpOutcome("palace_gate", true, "", 1_000)),
            List.of(GATE)).isEmpty());
        assertTrue(WarpOutcomeCard.receipt(Optional.empty(), List.of()).isEmpty());
    }

    @Test
    void aReasonTheClientDoesNotKnowIsTheServersOwnRefusal() {
        assertEquals("server", WarpOutcomeCard.receipt(
            Optional.of(new BridgeState.WarpOutcome("palace_gate", false, "banned_region", 0)),
            List.of(GATE)).orElseThrow().reasonKey());
    }

    @Test
    void waitsAreAmberAndShutDoorsAreRed() {
        assertEquals(Tokens.Color.STATUS_WARN, WarpOutcomeCard.tone("cooldown"));
        assertEquals(Tokens.Color.STATUS_WARN, WarpOutcomeCard.tone("timeout"));
        assertEquals(Tokens.Color.STATUS_WARN, WarpOutcomeCard.tone("client_send"));
        assertEquals(Tokens.Color.STATUS_DANGER, WarpOutcomeCard.tone("permission"));
        assertEquals(Tokens.Color.STATUS_DANGER, WarpOutcomeCard.tone("world"));
        assertEquals(Tokens.Color.STATUS_DANGER, WarpOutcomeCard.tone("server"));
    }

    @Test
    void theCardFadesInAndOutWithinTheWindowTheBridgeCallsLive() {
        long life = BridgeState.WARP_OUTCOME_MILLIS;

        assertEquals(0.0f, WarpOutcomeCard.opacity(0));
        assertEquals(1.0f, WarpOutcomeCard.opacity(Tokens.Duration.BASE));
        assertEquals(1.0f, WarpOutcomeCard.opacity(life - Tokens.Duration.BASE));
        assertEquals(0.0f, WarpOutcomeCard.opacity(life));
        assertEquals(0.0f, WarpOutcomeCard.opacity(life + 1));
        assertEquals(0.0f, WarpOutcomeCard.opacity(-1));
    }

    @Test
    void inTheWorldTheCardIsTheOnlyCopyOfTheAnswer() {
        assertFalse(WarpOutcomeCard.covered(null),
            "with no screen up the card is the only surface that can say why the warp failed");
    }

    @Test
    void anEmptyCardDrawsNothingAndTouchesNoGraphics() {
        assertDoesNotThrow(() -> WarpOutcomeCard.draw(new Painter(null), 0L, null,
            Optional.empty(), List.of()));
        assertDoesNotThrow(() -> WarpOutcomeCard.draw(new Painter(null), 0L, null,
            Optional.of(new BridgeState.WarpOutcome("palace_gate", true, "", 0)), List.of(GATE)));
    }
}
