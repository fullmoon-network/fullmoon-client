package dev.fullmoon.client.hud;

import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

import org.junit.jupiter.api.Test;

/**
 * The two server cards are only worth their tests if something draws them, and where they are
 * drawn is the whole fix.
 *
 * <p>{@code HudOverlay} has two layers: the HUD layer, which the game skips whenever a screen is
 * open, and the per-screen hook beside the casino card. A notice or a refused warp lives for a few
 * seconds and the client never queues it, so a card wired into the world layer alone is a message a
 * player standing in a menu never receives — the defect the casino card had already fixed for its
 * own feed. Both draws are read here at both sites, and the card's own "the route book and the map
 * already say this" check is read too, because a card that duplicated those two screens would be
 * the same sentence twice.
 *
 * <p>This is a source-reading test on purpose: installing a screen needs a live {@code Minecraft},
 * and the file it lives in is only reachable through a running client. {@code MenuWiringTest} holds
 * the revision rule the same way, and the assertion is about shape — the call site exists on this
 * layer — rather than about formatting.
 */
final class FeedCardsWiringTest {
    private static final Path OVERLAY = Path.of("src/main/java/dev/fullmoon/client/hud/HudOverlay.java");
    private static final Path CARD = Path.of("src/main/java/dev/fullmoon/client/hud/WarpOutcomeCard.java");
    private static final List<Path> LANG = List.of(
        Path.of("src/main/resources/assets/fullmoon/lang/ko_kr.json"),
        Path.of("src/main/resources/assets/fullmoon/lang/en_us.json"));

    @Test
    void theNoticeIsDrawnOverScreensAndNotOnlyOverTheWorld() throws IOException {
        String source = Files.readString(OVERLAY);

        assertTrue(screenHook(source).contains("ServerNoticeOverlay.draw("),
            "the notice is back on the world layer only: a player in any screen loses the message");
        assertTrue(method(source, "private static void render(").contains("ServerNoticeOverlay.draw("),
            "the notice no longer reaches the world at all");
    }

    @Test
    void aRefusedWarpIsDrawnOverScreensAndNotOnlyOverTheWorld() throws IOException {
        String source = Files.readString(OVERLAY);

        assertTrue(screenHook(source).contains("WarpOutcomeCard.draw("),
            "a refusal that lands while a screen is open is never shown again");
        assertTrue(method(source, "private static void render(").contains("WarpOutcomeCard.draw("),
            "the receipt no longer reaches the world, which is the surface it was built for");
    }

    @Test
    void theReceiptStandsDownWhereTheRouteBookOrTheMapAlreadySaysIt() throws IOException {
        String source = Files.readString(CARD);

        assertTrue(source.contains("instanceof WarpScreen"),
            "the route book draws the outcome in its own status line");
        assertTrue(source.contains("instanceof MapScreen"),
            "the map draws the outcome too, and the card would be the same sentence twice");
    }

    @Test
    void theNewPaneIsUnderTheGlassLikeEveryOtherPane() throws IOException {
        String source = Files.readString(OVERLAY);

        assertTrue(method(source, "public static boolean underGlass()").contains("ServerStatusScreen"),
            "the HUD chips draw through the server pane, which is the bug underGlass exists for");
    }

    @Test
    void everyLineTheReceiptAsksForIsInBothLanguages() throws IOException {
        // A key the tables do not hold renders as the key itself, which is how a card ships with
        // "fullmoon.warp.receipt.denied" where "이동하지 못했어요" belongs.
        List<String> keys = new java.util.ArrayList<>(List.of(
            "fullmoon.warp.receipt.denied", "fullmoon.warp.receipt.detail"));
        for (String reason : List.of("cooldown", "permission", "world", "unknown", "unloaded",
                "timeout", "client_send", "server")) {
            keys.add("fullmoon.warp.reason." + reason);
        }

        for (Path path : LANG) {
            String table = Files.readString(path);
            for (String key : keys) {
                assertTrue(table.contains("\"" + key + "\""),
                    path.getFileName() + " is missing " + key + ", which the receipt resolves");
            }
        }
    }

    /** What the casino card's screen hook receives, so both cards are held to the same layer. */
    private static String screenHook(String source) {
        int hook = source.indexOf("ScreenEvents.AFTER_INIT.register");
        assertTrue(hook >= 0, "HudOverlay no longer installs a per-screen hook");
        int end = source.indexOf("public static boolean underGlass()", hook);
        assertTrue(end > hook, "could not find the end of the screen hook");
        return source.substring(hook, end);
    }

    /** The text of one method, from its declaration to the next one at the same indentation. */
    private static String method(String source, String declaration) {
        int start = source.indexOf(declaration);
        assertTrue(start >= 0, "no method starting with " + declaration);
        int end = source.indexOf("\n    public static ", start + declaration.length());
        int next = source.indexOf("\n    private static ", start + declaration.length());
        int stop = end < 0 ? next : next < 0 ? end : Math.min(end, next);
        return source.substring(start, stop > start ? stop : source.length());
    }
}
