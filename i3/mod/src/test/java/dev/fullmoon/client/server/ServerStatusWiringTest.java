package dev.fullmoon.client.server;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

import org.junit.jupiter.api.Test;

/**
 * The one thing {@link ServerStatusTest} and {@link ServerStatusLayoutTest} cannot hold: that the
 * pane is reachable, that it reads the handshake, and that its way out leads back to the game.
 *
 * <p>A surface nothing opens is a class with a test suite and no player. The row lives in
 * {@code PauseMenuScreen}, the facts come from {@code FullmoonChannel.state()}, and leaving goes
 * through {@code setScreen(parent)} — all three are read here at the source, the way
 * {@code MenuWiringTest} holds the revision rule, because installing a screen needs a live
 * {@code Minecraft} and the network layer must not be started to prove a menu row exists. Delete
 * the row, stop reading the channel, or drop the parent from {@code onClose}, and this goes red.
 *
 * <p>The copy is held too. A key the language tables do not hold renders as the key itself, which
 * is how a pane ships with "fullmoon.server.row.tick" where "서버 틱" belongs.
 */
final class ServerStatusWiringTest {
    private static final Path PAUSE = Path.of("src/main/java/dev/fullmoon/client/pause/PauseMenuScreen.java");
    private static final Path SCREEN = Path.of("src/main/java/dev/fullmoon/client/server/ServerStatusScreen.java");
    private static final Path MODEL = Path.of("src/main/java/dev/fullmoon/client/server/ServerStatus.java");
    private static final List<Path> LANG = List.of(
        Path.of("src/main/resources/assets/fullmoon/lang/ko_kr.json"),
        Path.of("src/main/resources/assets/fullmoon/lang/en_us.json"));

    /** Every key the pane resolves, including the five mode lines and the four foot notes. */
    private static final List<String> KEYS = List.of(
        "fullmoon.pause.server",
        "fullmoon.server.title",
        "fullmoon.server.subtitle",
        "fullmoon.server.row.link",
        "fullmoon.server.row.protocol",
        "fullmoon.server.row.routes",
        "fullmoon.server.row.tick",
        "fullmoon.server.link.disconnected",
        "fullmoon.server.link.waiting",
        "fullmoon.server.link.active",
        "fullmoon.server.link.fallback",
        "fullmoon.server.link.incompatible",
        "fullmoon.server.protocol.waiting",
        "fullmoon.server.protocol.value",
        "fullmoon.server.routes.value",
        "fullmoon.server.tick.value",
        "fullmoon.server.tick.none",
        "fullmoon.server.tick.unknown",
        "fullmoon.server.age.now",
        "fullmoon.server.age.seconds",
        "fullmoon.server.foot.active",
        "fullmoon.server.foot.waiting",
        "fullmoon.server.foot.fallback",
        "fullmoon.server.foot.incompatible",
        "fullmoon.server.hint.close");

    @Test
    void theInGameMenuOffersThePane() throws IOException {
        String pause = Files.readString(PAUSE);

        int row = pause.indexOf("I18n.get(\"fullmoon.pause.server\")");
        assertTrue(row >= 0, "the in-game menu no longer has a row for the server pane");
        int open = pause.indexOf("new ServerStatusScreen(this)", row);
        assertTrue(open > row, "the row is there but no longer opens the pane");
        int add = pause.lastIndexOf("add(", row);
        assertTrue(add >= 0 && add < row, "the row is not added to the menu's list");
    }

    @Test
    void thePaneReadsTheSnapshotAndNotACopyOfIt() throws IOException {
        String screen = Files.readString(SCREEN);
        assertTrue(screen.contains("FullmoonChannel.state()"),
            "the pane stopped reading the channel, so it can only show a snapshot it invented");
        assertTrue(screen.contains("ServerStatus.of("),
            "the pane no longer builds its facts through the tested model");
        assertTrue(Files.readString(MODEL).contains("BridgeState.liveMetrics("),
            "the pane must borrow the bridge's staleness window instead of choosing its own");
    }

    @Test
    void theModeLineIsAWholeKeyAndNotPrefixTwice() throws IOException {
        String screen = Files.readString(SCREEN);

        // ServerStatus.stateKey() returns "fullmoon.server.link.<mode>"; tr() adds the
        // "fullmoon.server." prefix itself. Feeding one to the other asks the language tables for
        // "fullmoon.server.fullmoon.server.link.active", which renders as that string on screen —
        // and no assertion about the tables would notice, because the key it looks up is different.
        assertTrue(screen.contains("I18n.get(status.stateKey())"),
            "the mode line must resolve the key the model returns, as it is");
        assertFalse(screen.contains("tr(status.stateKey())"),
            "tr() prefixes the key again: the link line would render as a raw lang key");
    }

    @Test
    void escAndTheCrossLeadBackToTheGame() throws IOException {
        String screen = Files.readString(SCREEN);
        int close = screen.indexOf("public void onClose()");
        assertTrue(close >= 0, "the pane has no onClose, so there is no way out of it");
        int end = screen.indexOf("\n    @Override", close);
        String body = screen.substring(close, end > close ? end : screen.length());
        assertTrue(body.contains("setScreen(parent)"),
            "onClose does not return to the screen the pane was opened from");
        assertTrue(screen.contains("IconButton.Glyph.CLOSE"),
            "the header's way out is gone; Esc alone is not a way out a player can find");
    }

    @Test
    void everyLineThePaneAsksForIsInBothLanguages() throws IOException {
        for (Path path : LANG) {
            String table = Files.readString(path);
            for (String key : KEYS) {
                assertTrue(table.contains("\"" + key + "\""),
                    path.getFileName() + " is missing " + key + ", which the pane resolves");
            }
        }
    }
}
