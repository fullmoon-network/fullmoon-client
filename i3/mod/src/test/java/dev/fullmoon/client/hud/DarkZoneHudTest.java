package dev.fullmoon.client.hud;

import static org.junit.jupiter.api.Assertions.assertDoesNotThrow;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;
import dev.fullmoon.client.render.Painter;

import org.junit.jupiter.api.Test;

/**
 * The dark-zone strip where it can be held without a game: its empty state and the seat it takes.
 *
 * <p>The element is fed by one boolean from the server, so "nothing to draw" is the ordinary case
 * and has to cost nothing: a painter over no graphics and no client at all is the cheapest proof
 * that the strip returns before it measures a font or touches a surface. What the marked state
 * looks like is verified by reading {@link DarkZoneHud#draw} and, on a bench, by walking into a
 * mark; no unit test here can install a server session.
 */
final class DarkZoneHudTest {
    @Test
    void withNoMarkTheStripTakesNoRoomAndDrawsNothing() {
        DarkZoneHud strip = new DarkZoneHud();

        assertEquals(0, strip.measureWidth(null));
        assertEquals(0, strip.measureWidth(null, false));
        assertEquals(0, strip.measureHeight(null));
        assertEquals(DarkZoneHud.WIDTH, strip.measureWidth(null, true),
            "the HUD editor still has to show the player what they are placing");
        assertDoesNotThrow(() -> strip.draw(new Painter(null), Box.EMPTY, null, false));
    }

    @Test
    void theStripIsOnByDefaultSoAPlayerNeverLosesTheWarningByAccident() {
        DarkZoneHud strip = new DarkZoneHud();

        assertEquals(DarkZoneHud.ID, strip.id());
        assertTrue(strip.enabled(), "a warning that ships switched off is a warning nobody reads");
        assertEquals(Anchor.BOTTOM_CENTER, strip.anchor());
    }

    @Test
    void theStripSitsAboveTheHotbarAndAboveTheSettledBetCard() {
        assertEquals(Tokens.Size.HOTBAR + Tokens.Space.LOOSE + Tokens.Size.CARD_H + Tokens.Space.COZY,
            new DarkZoneHud().offsetY(),
            "the strip clears both the hotbar and the settled-bet card");
        assertTrue(DarkZoneHud.HEIGHT > Tokens.Type.ROW.leading() + Tokens.Type.BODY.leading(),
            "two lines of ink need room for both of them");
    }
}
