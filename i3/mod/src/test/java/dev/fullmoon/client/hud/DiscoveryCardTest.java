package dev.fullmoon.client.hud;

import static org.junit.jupiter.api.Assertions.assertDoesNotThrow;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.Optional;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.network.BridgeState;
import dev.fullmoon.client.render.Painter;

import org.junit.jupiter.api.Test;

/**
 * The discovery card's behaviour that a test can hold: the stack it joins, its life, and the words
 * it refuses to invent.
 *
 * <p>The card is money: the server has already paid the find when the payload leaves, and for a
 * handshaken client it replaces the title the vanilla player would have seen. Its two honest limits
 * are here as assertions — an unknown tier draws no chip instead of an English key, and the card
 * never shows an amount, because {@code reward} arrives in ledger units with no scale or unit name
 * beside it.
 */
final class DiscoveryCardTest {
    @Test
    void theCardStacksUnderWhateverTheServerIsAlreadyShowing() {
        int base = Tokens.Space.LOOSE;

        assertEquals(base, DiscoveryCard.top(false, false));
        assertEquals(base + ServerNoticeOverlay.HEIGHT + Tokens.Space.COZY,
            DiscoveryCard.top(true, false));
        assertEquals(base + Tokens.Size.CARD_H + Tokens.Space.COZY,
            DiscoveryCard.top(false, true));
        assertEquals(base + ServerNoticeOverlay.HEIGHT + Tokens.Space.COZY
                + Tokens.Size.CARD_H + Tokens.Space.COZY,
            DiscoveryCard.top(true, true),
            "a notice, a refused warp and a discovery can all land inside one second");
    }

    @Test
    void theCardFadesInHoldsAndLeavesWithinItsLife() {
        long life = BridgeState.DISCOVERY_CARD_MILLIS;

        assertEquals(0.0f, DiscoveryCard.opacity(0));
        assertEquals(1.0f, DiscoveryCard.opacity(Tokens.Duration.BASE));
        assertEquals(1.0f, DiscoveryCard.opacity(life - Tokens.Duration.BASE));
        assertEquals(0.0f, DiscoveryCard.opacity(life));
        assertEquals(0.0f, DiscoveryCard.opacity(life + 1));
        assertEquals(0.0f, DiscoveryCard.opacity(-1));
    }

    @Test
    void aTierTheClientHasNoWordsForDrawsNoChip() {
        assertEquals("fullmoon.discovery.difficulty.normal", DiscoveryCard.difficultyKey("normal"));
        assertEquals("fullmoon.discovery.difficulty.hard", DiscoveryCard.difficultyKey("hard"));
        assertEquals("", DiscoveryCard.difficultyKey("nightmare"),
            "an unknown tier is not an English word in a Korean card");
    }

    @Test
    void theCardIsTallEnoughForItsOwnLines() {
        assertTrue(DiscoveryCard.HEIGHT >= Tokens.Type.TITLE.leading()
                + Tokens.Type.BODY.leading() * 3 + Tokens.Space.COZY * 2,
            "heading, two body lines and the meta line, with the padding above and below");
    }

    @Test
    void anEmptyCardDrawsNothingAndTouchesNoGraphics() {
        assertDoesNotThrow(() -> DiscoveryCard.draw(new Painter(null), 0L, Optional.empty()));
    }
}
