package dev.fullmoon.client.hud;

import static org.junit.jupiter.api.Assertions.assertDoesNotThrow;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.Optional;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.network.BridgeProtocol;
import dev.fullmoon.client.render.Painter;

import org.junit.jupiter.api.Test;

/**
 * The notice card's own behaviour: the envelope it fades on, the colour severity earns, and the
 * empty state.
 *
 * <p>{@code notice} is drawn on a {@code Painter}, which needs a game to exist, so the seams are
 * the pure ones and one deliberate abuse of the drawing entry point: an empty card must return
 * before it touches the graphics at all, which a {@code Painter} built over no graphics proves
 * better than any assertion about a picture. That is the "an empty state cannot throw" rule for a
 * surface the player never opens and can never close.
 */
final class ServerNoticeOverlayTest {
    private static final int LIFE = 5_000;

    @Test
    void theCardFadesInAndOutOverTheNoticesOwnLife() {
        assertEquals(0.0f, ServerNoticeOverlay.opacity(0, LIFE));
        assertEquals(0.5f, ServerNoticeOverlay.opacity(Tokens.Duration.BASE / 2, LIFE), 1e-6);
        assertEquals(1.0f, ServerNoticeOverlay.opacity(Tokens.Duration.BASE, LIFE));
        assertEquals(1.0f, ServerNoticeOverlay.opacity(LIFE - Tokens.Duration.BASE, LIFE));
        assertEquals(0.5f, ServerNoticeOverlay.opacity(LIFE - Tokens.Duration.BASE / 2, LIFE), 1e-6);
        assertEquals(0.0f, ServerNoticeOverlay.opacity(LIFE, LIFE));
    }

    @Test
    void aNoticeTooShortToHoldStillNeverReachesFullInk() {
        int shortLife = Tokens.Duration.BASE;

        float peak = 0.0f;
        for (int age = 0; age < shortLife; age++) {
            peak = Math.max(peak, ServerNoticeOverlay.opacity(age, shortLife));
        }

        assertTrue(peak < 1.0f, "a message the server gave one base duration is a flare, not a card");
        assertTrue(peak > 0.0f, "and it is still shown");
    }

    @Test
    void anAgeOutsideTheNoticesLifeDrawsNothing() {
        assertEquals(0.0f, ServerNoticeOverlay.opacity(-1, LIFE));
        assertEquals(0.0f, ServerNoticeOverlay.opacity(LIFE + 1, LIFE));
        assertEquals(0.0f, ServerNoticeOverlay.opacity(10, 0));
    }

    @Test
    void severityIsTheRuleDownTheCardsEdge() {
        assertEquals(Tokens.Color.ACCENT, ServerNoticeOverlay.severityColor(BridgeProtocol.Severity.INFO));
        assertEquals(Tokens.Color.STATUS_LIVE,
            ServerNoticeOverlay.severityColor(BridgeProtocol.Severity.SUCCESS));
        assertEquals(Tokens.Color.STATUS_WARN,
            ServerNoticeOverlay.severityColor(BridgeProtocol.Severity.WARNING));
        assertEquals(Tokens.Color.STATUS_DANGER,
            ServerNoticeOverlay.severityColor(BridgeProtocol.Severity.ERROR));
    }

    @Test
    void anEmptyCardDrawsNothingAndTouchesNoGraphics() {
        assertDoesNotThrow(() -> ServerNoticeOverlay.draw(new Painter(null), 0L),
            "with no live notice the card must return before it reads the painter");
        assertDoesNotThrow(() -> ServerNoticeOverlay.draw(new Painter(null), 0L, Optional.empty()));
    }
}
