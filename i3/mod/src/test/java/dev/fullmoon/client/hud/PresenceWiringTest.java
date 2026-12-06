package dev.fullmoon.client.hud;

import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

import org.junit.jupiter.api.Test;

/**
 * The two exploration surfaces exist only if three files still connect them to the wire.
 *
 * <p>A decoder nobody calls, a state that drops the message and a card nobody draws are the same
 * failure seen from three sides, and none of them can be driven from a unit test: the channel needs
 * a running client. So each link is read here at the source, the way {@code MenuWiringTest} holds
 * the revision rule — the routing line in {@code BridgeProtocol}, the two branches in
 * {@code BridgeState}, the registration of the strip, and the two draw sites of the card. Drop any
 * one of them and this goes red while everything else stays green, which is exactly the defect the
 * chest review found last time.
 */
final class PresenceWiringTest {
    private static final Path PROTOCOL =
        Path.of("src/main/java/dev/fullmoon/client/network/BridgeProtocol.java");
    private static final Path STATE =
        Path.of("src/main/java/dev/fullmoon/client/network/BridgeState.java");
    private static final Path REGISTRY =
        Path.of("src/main/java/dev/fullmoon/client/hud/HudElementRegistry.java");
    private static final Path OVERLAY =
        Path.of("src/main/java/dev/fullmoon/client/hud/HudOverlay.java");
    private static final List<Path> LANG = List.of(
        Path.of("src/main/resources/assets/fullmoon/lang/ko_kr.json"),
        Path.of("src/main/resources/assets/fullmoon/lang/en_us.json"));
    private static final List<String> KEYS = List.of(
        "fullmoon.zone.title",
        "fullmoon.zone.rule",
        "fullmoon.discovery.label",
        "fullmoon.discovery.difficulty.normal",
        "fullmoon.discovery.difficulty.hard",
        "fullmoon.discovery.first",
        "fullmoon.discovery.capped",
        "fullmoon.discovery.title_granted");

    @Test
    void theDecoderRoutesBothMessages() throws IOException {
        String source = Files.readString(PROTOCOL);

        assertTrue(source.contains("case \"dark_zone\" -> decodeDarkZone("),
            "an unhandled dark_zone falls to the unknown branch: the strip can never appear");
        assertTrue(source.contains("case \"discovery\" -> decodeDiscovery("),
            "an unhandled discovery is dropped with a debug line and the player loses the card");
    }

    @Test
    void theSessionKeepsBoth() throws IOException {
        String source = Files.readString(STATE);

        assertTrue(source.contains("instanceof BridgeProtocol.DarkZone"),
            "BridgeState no longer applies the mark, so the strip has nothing to read");
        assertTrue(source.contains("instanceof BridgeProtocol.Discovery"),
            "BridgeState no longer stores the find, so the card has nothing to draw");
    }

    @Test
    void theSurfacesAreReached() throws IOException {
        assertTrue(Files.readString(REGISTRY).contains("register(new DarkZoneHud())"),
            "an unregistered HUD element is never drawn and never appears in the editor");

        String overlay = Files.readString(OVERLAY);
        assertTrue(callsTheCard(screenHook(overlay)),
            "the card is missing from the per-screen hook, so a find in a menu is never shown");
        assertTrue(callsTheCard(method(overlay, "private static void render(")),
            "the card no longer reaches the world at all");
    }

    @Test
    void bothSurfacesReadTheLiveSnapshot() throws IOException {
        assertTrue(Files.readString(Path.of("src/main/java/dev/fullmoon/client/hud/DarkZoneHud.java"))
                .contains("FullmoonChannel.darkZone("),
            "the strip stopped reading the channel and can only show a copy of itself");
        assertTrue(Files.readString(Path.of("src/main/java/dev/fullmoon/client/hud/DiscoveryCard.java"))
                .contains("FullmoonChannel.discovery("),
            "the card stopped reading the channel");
    }

    @Test
    void everyLineTheSurfacesAskForIsInBothLanguages() throws IOException {
        for (Path path : LANG) {
            String table = Files.readString(path);
            for (String key : KEYS) {
                assertTrue(table.contains("\"" + key + "\""),
                    path.getFileName() + " is missing " + key + ", which a surface resolves");
            }
        }
    }

    /**
     * A call, not a mention: the check below reads source text, so a line that was commented out
     * would otherwise satisfy it while the card stayed invisible.
     */
    private static boolean callsTheCard(String body) {
        return body.lines()
            .map(String::strip)
            .filter(line -> !line.startsWith("//"))
            .anyMatch(line -> line.startsWith("DiscoveryCard.draw("));
    }

    private static String screenHook(String source) {
        int hook = source.indexOf("ScreenEvents.AFTER_INIT.register");
        assertTrue(hook >= 0, "HudOverlay no longer installs a per-screen hook");
        int end = source.indexOf("public static boolean underGlass()", hook);
        assertTrue(end > hook, "could not find the end of the screen hook");
        return source.substring(hook, end);
    }

    private static String method(String source, String declaration) {
        int start = source.indexOf(declaration);
        assertTrue(start >= 0, "no method starting with " + declaration);
        int end = source.indexOf("\n    public static ", start + declaration.length());
        int next = source.indexOf("\n    private static ", start + declaration.length());
        int stop = end < 0 ? next : next < 0 ? end : Math.min(end, next);
        return source.substring(start, stop > start ? stop : source.length());
    }
}
