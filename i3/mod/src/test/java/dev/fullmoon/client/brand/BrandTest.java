package dev.fullmoon.client.brand;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;

import org.junit.jupiter.api.Test;

/**
 * What the brand fetch is allowed to believe.
 *
 * <p>The failure this guards is not "the name did not update" — that is visible and annoying —
 * it is the opposite: a 404 page, a proxy's HTML error or a half-written body being read as a
 * name and printed on the title screen. Only a body that carries a non-blank {@code serverName}
 * answers; everything else leaves the shipped name in place.
 */
final class BrandTest {

    @Test
    void readsTheDisplayNameFromTheSitesAnswer() {
        String body = "{\"serverName\":\"달빛서버\",\"serverNameEn\":\"Moonlight\","
            + "\"guildTag\":\"달빛냥이\",\"guildInvite\":\"\","
            + "\"iconUrl\":\"https://cdn.discordapp.com/icons/1/a.png\","
            + "\"bannerUrl\":\"https://cdn.discordapp.com/banners/1/a.png\","
            + "\"source\":\"discord\"}";

        assertEquals("달빛서버", Brand.nameFrom(body));
    }

    @Test
    void aBlankNameIsNoName() {
        assertNull(Brand.nameFrom("{\"serverName\":\"   \"}"));
    }

    @Test
    void anAnswerWithoutTheKeyIsNoName() {
        assertNull(Brand.nameFrom("{\"serverNameEn\":\"Moonlight\",\"source\":\"file\"}"));
    }

    @Test
    void theErrorPageIsNotAName() {
        assertNull(Brand.nameFrom("<html><body>502 Bad Gateway</body></html>"));
        assertNull(Brand.nameFrom("{}"));
        assertNull(Brand.nameFrom(""));
    }
}
