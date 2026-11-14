package dev.fullmoon.client.season;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.io.IOException;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import java.util.Set;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

import dev.fullmoon.client.network.SeasonProtocol;

import org.junit.jupiter.api.Test;

/**
 * The season renderer's words live in the lang files, not in the code: every string the renderer
 * puts on the glass is a {@code fullmoon.*} key both languages hold, and nothing user-visible is
 * spelled in English inside the sources. English remains the fallback a missing key resolves to.
 */
final class SeasonWordsTest {
    private static final String DIR = "src/main/java/dev/fullmoon/client/season/";
    private static final List<String> SOURCES = List.of(
        "SeasonScreen.java", "SeasonCopy.java", "MissionBoard.java", "TrackBoard.java", "SeasonPending.java");
    /** Literals that carry no words: widget ids, keycaps and key names. */
    private static final Set<String> WORDLESS = Set.of("track", "missions", "season", "Esc", "Enter", "Ctrl+Tab");

    @Test
    void theTwoLanguagesHoldTheSameKeys() throws IOException {
        assertEquals(table("/assets/fullmoon/lang/en_us.json").keySet(),
            table("/assets/fullmoon/lang/ko_kr.json").keySet(), "the two languages must hold the same keys");
    }

    @Test
    void theSeasonWordsAreKoreanInKorean() throws IOException {
        for (Map.Entry<String, String> entry : table("/assets/fullmoon/lang/ko_kr.json").entrySet()) {
            if (!entry.getKey().startsWith("fullmoon.season.")) {
                continue;
            }
            assertFalse(entry.getValue().isEmpty(), entry.getKey());
            assertTrue(entry.getValue().codePoints().anyMatch(c -> c >= 0xAC00 && c <= 0xD7A3),
                entry.getKey() + " must resolve to Korean, not pass English through");
        }
    }

    @Test
    void aMissingKeyFallsBackToEnglishAndAnUnknownKeyToItself() throws IOException {
        Map<String, String> en = table("/assets/fullmoon/lang/en_us.json");
        SeasonCopy.Words ko = (key, args) -> {
            String value = en.get(key);
            return value == null ? key : String.format(Locale.ROOT, value, args);
        };
        // A key the Korean table does not hold shows the English table's phrase, as the game's
        // language merge does; a key neither table holds is shown as itself.
        assertEquals("Ready to claim", SeasonCopy.status(ko, reward(SeasonProtocol.Status.CLAIMABLE), 3, 0, "XP",
            SeasonProtocol.Phase.LIVE));
        assertEquals("Rewards", SeasonCopy.tab(ko, SeasonProtocol.Tab.TRACK));
        assertEquals("fullmoon.season.missing", ko.get("fullmoon.season.missing"));
    }

    @Test
    void theRendererSaysOnlyKeysAndKeycaps() throws IOException {
        Map<String, String> en = table("/assets/fullmoon/lang/en_us.json");
        Map<String, String> ko = table("/assets/fullmoon/lang/ko_kr.json");
        for (String name : SOURCES) {
            for (String literal : literals(source(name))) {
                if (literal.startsWith("fullmoon.")) {
                    assertTrue(en.containsKey(literal),
                        name + " uses a key the English table does not hold: " + literal);
                    assertTrue(ko.containsKey(literal),
                        name + " uses a key the Korean table does not hold: " + literal);
                } else if (literal.matches(".*[A-Za-z]{2}.*")) {
                    assertTrue(WORDLESS.contains(literal),
                        name + " spells words in code instead of the lang files: \"" + literal + "\"");
                }
            }
        }
    }

    private static String source(String name) throws IOException {
        return Files.readString(Path.of(DIR + name));
    }

    /** The double-quoted literals outside comments, unescaped the way the sources escape them. */
    private static List<String> literals(String source) {
        String bare = source.replaceAll("(?s)/\\*.*?\\*/", " ").replaceAll("//[^\n]*", " ");
        Matcher matcher = Pattern.compile("\"((?:\\\\.|[^\"\\\\])*)\"").matcher(bare);
        List<String> found = new ArrayList<>();
        while (matcher.find()) {
            found.add(matcher.group(1).replace("\\\"", "\"").replace("\\\\", "\\"));
        }
        return found;
    }

    private static Map<String, String> table(String resource) {
        return SeasonLang.map(resource);
    }

    private static SeasonProtocol.Reward reward(SeasonProtocol.Status status) {
        return new SeasonProtocol.Reward(SeasonProtocol.Kind.WON, "5,000 units", "minecraft:gold_nugget",
            status, "", "", "");
    }
}
