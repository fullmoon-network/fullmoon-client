package dev.fullmoon.client.menu;

import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;

import org.junit.jupiter.api.Test;

/**
 * The one thing {@link ServerMenuRevisionTest} cannot hold: that the channel asks.
 *
 * <p>{@code ServerMenuRevision.decide} is pure and fully tested, and the review of the chest slice
 * was right that this proved nothing about the wiring — deleting the {@code STALE} branch, or the
 * whole {@code decide} call, from {@code FullmoonChannel.openMenu} left every test green while a
 * replayed snapshot started replacing a screen the player was clicking on.
 *
 * <p>The wiring cannot be driven directly: installing a screen needs a live {@code Minecraft}, and
 * the class it lives in is the network layer. So it is read here, at the two places the rule has to
 * appear, the same way {@code KoreanToneTest} reads the source for a language rule no runtime
 * assertion can reach. The assertions are deliberately about shape, not formatting: the decision is
 * asked for, the stale answer is compared, and no screen is installed before that comparison
 * returns.
 */
final class MenuWiringTest {
    private static final Path CHANNEL =
        Path.of("src/main/java/dev/fullmoon/client/network/FullmoonChannel.java");

    @Test
    void theChannelAsksTheRevisionRuleBeforeItDrawsASnapshot() throws IOException {
        String openMenu = method(read(), "private static void openMenu(");

        int decideAt = openMenu.indexOf("ServerMenuRevision.decide(");
        assertTrue(decideAt >= 0,
            "openMenu no longer asks ServerMenuRevision, so a replayed snapshot can replace a live screen");

        int staleAt = openMenu.indexOf("ServerMenuRevision.Decision.STALE", decideAt);
        assertTrue(staleAt > decideAt,
            "openMenu no longer compares the decision against STALE, which is the branch that protects the screen");

        int dropAt = openMenu.indexOf("return;", staleAt);
        int screenAt = openMenu.indexOf("client.setScreen(", decideAt);
        assertTrue(dropAt > staleAt,
            "the stale branch does not return, so the dropped snapshot still reaches the screen");
        assertTrue(screenAt > dropAt,
            "a screen is installed before the stale branch returns: the drop is dead code");
    }

    @Test
    void theDroppedSnapshotIsStillDiagnosable() throws IOException {
        String openMenu = method(read(), "private static void openMenu(");
        int staleAt = openMenu.indexOf("ServerMenuRevision.Decision.STALE");
        int dropAt = openMenu.indexOf("return;", staleAt);

        // A snapshot that vanishes without a line is a support ticket nobody can answer. The
        // revision pair belongs in the log; the payload does not.
        assertTrue(openMenu.substring(staleAt, dropAt).contains("LOG.debug"),
            "a dropped snapshot must leave a debug line naming both revisions");
        assertFalse(openMenu.substring(staleAt, dropAt).contains("LOG.info"),
            "an animated menu sends a stale snapshot per tick; an info line per tick writes the player's disk");
    }

    private static String read() throws IOException {
        return Files.readString(CHANNEL);
    }

    /** The text of one method, from its declaration to the next one at the same indentation. */
    private static String method(String source, String declaration) {
        int start = source.indexOf(declaration);
        assertTrue(start >= 0, "no method starting with " + declaration + " — this test reads the file, so a rename must update it");
        int end = source.indexOf("\n    private static ", start + declaration.length());
        assertTrue(end > start, "could not find the end of " + declaration);
        return source.substring(start, end);
    }
}
