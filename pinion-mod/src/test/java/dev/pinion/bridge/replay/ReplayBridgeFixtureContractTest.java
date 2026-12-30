package dev.pinion.bridge.replay;

import com.google.gson.JsonObject;
import org.junit.jupiter.api.Test;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.ArrayList;
import java.util.List;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.junit.jupiter.api.Assumptions.assumeTrue;

/** Cross-language contract: the same fixture is parsed by the launcher's
 *  {@code replaymod.rs} tests and validated here against what this mod emits. */
class ReplayBridgeFixtureContractTest {
    private static final Path FIXTURES = Path.of("../launcher/src-tauri/tests/fixtures");

    @Test
    void sharedEventFixtureParsesWithTheModProtocol() throws Exception {
        Path events = FIXTURES.resolve("replaymod-bridge-events.jsonl");
        Path state = FIXTURES.resolve("replaymod-bridge-state.json");
        assumeTrue(Files.isReadable(events) && Files.isReadable(state),
                "launcher fixtures are not in this checkout");

        List<String> lines = Files.readAllLines(events, StandardCharsets.UTF_8);
        List<JsonObject> parsed = new ArrayList<>();
        for (String line : lines) {
            if (line.isBlank()) {
                continue;
            }
            JsonObject event = ReplayBridgeProtocol.parseEventLine(line);
            assertNotNull(event, "fixture line rejected: " + line);
            parsed.add(event);
        }
        assertEquals(4, parsed.size());
        long expectedSeq = 1;
        for (JsonObject event : parsed) {
            assertEquals(expectedSeq++, event.get("seq").getAsLong());
        }
        assertEquals(ReplayBridgeProtocol.TYPE_BRIDGE_READY, parsed.get(0).get("type").getAsString());
        assertEquals(ReplayBridgeProtocol.TYPE_HIGHLIGHT, parsed.get(1).get("type").getAsString());
        assertEquals(ReplayBridgeProtocol.TYPE_PRESET_REQUEST, parsed.get(2).get("type").getAsString());
        assertTrue(ReplayBridgeProtocol.isPreset(parsed.get(2).get("preset").getAsString()));

        // Rebuilding the event from its own fields must reproduce the fixture
        // byte-for-byte, so the mod and launcher cannot drift on field order.
        JsonObject rebuiltPreset = ReplayBridgeProtocol.presetRequestEvent(
                parsed.get(2).get("seq").getAsLong(),
                parsed.get(2).get("atMs").getAsLong(),
                parsed.get(2).get("offsetMs").getAsLong(),
                parsed.get(2).get("preset").getAsString(),
                parsed.get(2).get("startMs").getAsLong(),
                parsed.get(2).get("endMs").getAsLong());
        assertEquals(lines.get(2).trim(), rebuiltPreset.toString());

        JsonObject rebuiltHighlight = ReplayBridgeProtocol.highlightEvent(
                parsed.get(1).get("seq").getAsLong(),
                parsed.get(1).get("atMs").getAsLong(),
                parsed.get(1).get("offsetMs").getAsLong(),
                parsed.get(1).get("kind").getAsString(),
                parsed.get(1).get("label").getAsString());
        assertEquals(lines.get(1).trim(), rebuiltHighlight.toString());

        JsonObject stateJson = com.google.gson.JsonParser.parseString(
                Files.readString(state, StandardCharsets.UTF_8)).getAsJsonObject();
        assertEquals(ReplayBridgeProtocol.PROTOCOL, stateJson.get("protocol").getAsInt());
        assertTrue(stateJson.get("active").getAsBoolean());
        assertEquals(4L, stateJson.get("lastSeq").getAsLong());
        assertEquals("2.6.11", stateJson.get("replaymodVersion").getAsString());
        assertEquals("1.0.0", stateJson.get("modVersion").getAsString());
        assertTrue(stateJson.get("markerApi").getAsBoolean());
        assertEquals(1798598409000L, stateJson.get("updatedAtMs").getAsLong());
    }

    @Test
    void noSourceFileImportsReplayModAndOnlyTheProbeNamesItsClasses() throws Exception {
        Path main = Path.of("src/main/java");
        assumeTrue(Files.isDirectory(main), "running outside the mod sources");
        try (var walk = Files.walk(main)) {
            for (Path file : walk.filter(path -> path.toString().endsWith(".java")).toList()) {
                String text = Files.readString(file, StandardCharsets.UTF_8);
                assertTrue(!text.contains("import com.replaymod"),
                        file + " must not compile against ReplayMod");
                if (!file.getFileName().toString().equals("ReplayBridgeProbe.java")) {
                    assertTrue(!text.contains("com.replaymod."),
                            file + " must not name ReplayMod classes outside the probe");
                }
            }
        }
    }

    @Test
    void fabricMetadataKeepsReplayModOptional() throws Exception {
        Path modJson = Path.of("src/main/resources/fabric.mod.json");
        assumeTrue(Files.isReadable(modJson), "fabric.mod.json missing");
        JsonObject metadata = com.google.gson.JsonParser.parseString(
                Files.readString(modJson, StandardCharsets.UTF_8)).getAsJsonObject();
        JsonObject depends = metadata.getAsJsonObject("depends");
        assertTrue(!depends.has("replaymod"), "replaymod must never be a hard dependency");
        assertTrue(metadata.getAsJsonObject("suggests").has("replaymod"));
    }
}
