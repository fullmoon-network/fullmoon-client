package dev.fullmoon.client.network;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.charset.StandardCharsets;
import java.util.Optional;

import org.junit.jupiter.api.Test;

/**
 * {@code dark_zone} and {@code discovery} as coin-bridge writes them
 * (`zone/DarkZone.kt:62-66`, `exploration/ClientPayloads.kt:23-34` at `ae0221d7`).
 *
 * <p>Two things about these two messages the decoder must not get from the shape alone. Neither
 * carries a {@code proto} in the emitter — {@code pushEvent} sends the object as built — so the
 * operational default has to be what an absent field means, exactly as it is for {@code notice}.
 * And {@code discovery.difficulty} is the server's own tier key, which may name a tier this client
 * has never heard of: a decoder that refused it would throw away a paid discovery over a word.
 */
final class ExplorationProtocolTest {
    private static final String MARK = """
        {"type":"dark_zone","proto":1,"active":true}""";
    private static final String DISCOVERY = """
        {"type":"discovery","zone":"first-bench","title":"첫 번째 풍경",
         "line":"누군가 매일 이 자리에서 바다를 봤나 봐요. 의자가 아직 따뜻해요.",
         "difficulty":"normal","first":true,"first_discoverer":"Alpha","reward":300,
         "capped":false,"title_granted":"titles:first_bench"}""";

    @Test
    void theMarkIsOneBooleanAndNothingElse() {
        BridgeProtocol.DarkZone entered = assertInstanceOf(
            BridgeProtocol.DarkZone.class, decode(MARK));
        assertTrue(entered.active());
        assertEquals(1, entered.proto(), "the emitter writes proto 1 on this message");

        BridgeProtocol.DarkZone left = assertInstanceOf(BridgeProtocol.DarkZone.class,
            decode("{\"type\":\"dark_zone\",\"active\":false}"));
        assertFalse(left.active());
        assertEquals(BridgeProtocol.VERSION, left.proto(),
            "dark_zone carries no proto when the server omits it, and the operational default is 1");
    }

    @Test
    void aMarkWithoutABooleanIsRefusedRatherThanGuessed() {
        assertEquals("dark_zone active must be a boolean", error("{\"type\":\"dark_zone\"}"));
        assertEquals("dark_zone active must be a boolean",
            error("{\"type\":\"dark_zone\",\"active\":\"true\"}"));
    }

    @Test
    void aDiscoveryCarriesEveryFieldTheEmitterWrites() {
        BridgeProtocol.Discovery found = assertInstanceOf(
            BridgeProtocol.Discovery.class, decode(DISCOVERY));

        assertEquals("first-bench", found.zone());
        assertEquals("첫 번째 풍경", found.title());
        assertTrue(found.line().startsWith("누군가 매일"));
        assertEquals("normal", found.difficulty());
        assertTrue(found.first());
        assertEquals(Optional.of("Alpha"), found.firstDiscoverer());
        assertEquals(300, found.reward(), "reward is ledger units, exactly as paid");
        assertFalse(found.capped());
        assertEquals(Optional.of("titles:first_bench"), found.titleGranted());
        assertEquals(BridgeProtocol.VERSION, found.proto(),
            "the emitter writes no proto on discovery either");
    }

    @Test
    void theOptionalLinesAreOptionalAndAnAbsentTierIsTheServersNormal() {
        BridgeProtocol.Discovery found = assertInstanceOf(BridgeProtocol.Discovery.class,
            decode("{\"type\":\"discovery\",\"zone\":\"ruin_path\",\"title\":\"바람 언덕\","
                + "\"first\":false,\"reward\":0,\"capped\":true}"));

        assertEquals(Optional.empty(), found.firstDiscoverer());
        assertEquals(Optional.empty(), found.titleGranted());
        assertEquals("", found.line(), "a zone with no line still has a card");
        assertEquals("normal", found.difficulty());
        assertTrue(found.capped());
    }

    @Test
    void aTierThisClientDoesNotKnowIsNotARefusal() {
        BridgeProtocol.Discovery found = assertInstanceOf(BridgeProtocol.Discovery.class,
            decode("{\"type\":\"discovery\",\"zone\":\"deep\",\"title\":\"깊은 곳\","
                + "\"difficulty\":\"nightmare\",\"first\":false,\"reward\":10,\"capped\":false}"));

        assertEquals("nightmare", found.difficulty(),
            "the card draws no chip for it, but the message is still a discovery");
    }

    @Test
    void theBoundsAreTheOnesTheClientMustAnswerFor() {
        assertEquals("discovery zone is required", error(
            "{\"type\":\"discovery\",\"title\":\"t\",\"first\":true,\"reward\":1,\"capped\":false}"));
        assertEquals("discovery zone is invalid", error(
            "{\"type\":\"discovery\",\"zone\":\"Bad Id\",\"title\":\"t\",\"first\":true,"
                + "\"reward\":1,\"capped\":false}"));
        assertEquals("discovery title is too long", error(discovery("\"title\":\"" + "가".repeat(65) + "\"")));
        assertEquals("discovery line is too long", error(discovery("\"line\":\"" + "가".repeat(201) + "\"")));
        assertEquals("discovery difficulty is too long", error(discovery("\"difficulty\":\"" + "x".repeat(33) + "\"")));
        assertEquals("discovery reward must be between 0 and 1000000000", error(discovery("\"reward\":-1")));
        assertEquals("discovery reward must be between 0 and 1000000000",
            error(discovery("\"reward\":1000000001")));
        assertEquals("discovery first must be a boolean", error(discovery("\"first\":\"yes\"")));
        assertEquals("discovery capped must be a boolean", error(discovery("\"capped\":1")));
        assertEquals("discovery first_discoverer is too long",
            error(discovery("\"first_discoverer\":\"" + "n".repeat(33) + "\"")));
        assertEquals("discovery title_granted is too long",
            error(discovery("\"title_granted\":\"" + "t".repeat(65) + "\"")));
    }

    /** A discovery with every required field, plus the one {@code override} under test. */
    private static String discovery(String override) {
        return "{\"type\":\"discovery\",\"zone\":\"bench\",\"title\":\"t\",\"first\":true,"
            + "\"reward\":1,\"capped\":false," + override + "}";
    }

    private static BridgeProtocol.Message decode(String text) {
        return BridgeProtocol.decode(text.getBytes(StandardCharsets.UTF_8))
            .message()
            .orElseThrow(() -> new AssertionError("the decoder refused a payload the server sends: " + text));
    }

    private static String error(String text) {
        return BridgeProtocol.decode(text.getBytes(StandardCharsets.UTF_8)).error().orElse("");
    }
}
