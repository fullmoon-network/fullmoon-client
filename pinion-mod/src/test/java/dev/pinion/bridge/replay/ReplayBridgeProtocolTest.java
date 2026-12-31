package dev.pinion.bridge.replay;

import com.google.gson.JsonObject;
import org.junit.jupiter.api.Test;

import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;
import static org.junit.jupiter.api.Assumptions.assumeTrue;

class ReplayBridgeProtocolTest {
    @Test
    void eventsAndStateUseTheDocumentedProtocolOneShape() {
        assertEquals(1, ReplayBridgeProtocol.PROTOCOL);
        assertEquals("replaymod-bridge", ReplayBridgeProtocol.BRIDGE_DIR);
        assertEquals("state.json", ReplayBridgeProtocol.STATE_FILE);
        assertEquals("events.jsonl", ReplayBridgeProtocol.EVENTS_FILE);

        assertEquals(
                "{\"protocol\":1,\"seq\":1,\"type\":\"bridge_ready\",\"atMs\":1798598400000,\"replaymodVersion\":\"2.6.11\"}",
                ReplayBridgeProtocol.bridgeReadyEvent(1, 1798598400000L, "2.6.11").toString());
        assertEquals(
                "{\"protocol\":1,\"seq\":2,\"type\":\"highlight\",\"atMs\":1798598404000,\"offsetMs\":4000,"
                        + "\"kind\":\"kill\",\"label\":\"보스 처치\"}",
                ReplayBridgeProtocol.highlightEvent(2, 1798598404000L, 4000L, "kill", "보스 처치").toString());
        assertEquals(
                "{\"protocol\":1,\"seq\":3,\"type\":\"preset_request\",\"atMs\":1798598405000,\"offsetMs\":5000,"
                        + "\"preset\":\"follow\",\"startMs\":1000,\"endMs\":11000}",
                ReplayBridgeProtocol.presetRequestEvent(3, 1798598405000L, 5000L, "follow", 1000L, 11000L)
                        .toString());
        assertEquals(
                "{\"protocol\":1,\"active\":true,\"replaymodVersion\":\"2.6.11\",\"modVersion\":\"1.0.0\","
                        + "\"markerApi\":true,\"updatedAtMs\":1798598409000,\"lastSeq\":4}",
                ReplayBridgeProtocol.state(true, "2.6.11", "1.0.0", true, 1798598409000L, 4L).toString());
    }

    @Test
    void parseEventLineSkipsBlankMalformedAndForeignProtocols() {
        JsonObject valid = ReplayBridgeProtocol.parseEventLine(
                "{\"protocol\":1,\"seq\":2,\"type\":\"highlight\",\"atMs\":1}");
        assertNotNull(valid);
        assertEquals("highlight", valid.get("type").getAsString());

        assertNull(ReplayBridgeProtocol.parseEventLine(null));
        assertNull(ReplayBridgeProtocol.parseEventLine(""));
        assertNull(ReplayBridgeProtocol.parseEventLine("   "));
        assertNull(ReplayBridgeProtocol.parseEventLine("not json"));
        assertNull(ReplayBridgeProtocol.parseEventLine("[]"));
        assertNull(ReplayBridgeProtocol.parseEventLine("{\"seq\":1,\"type\":\"highlight\",\"atMs\":1}"));
        // A newer bridge protocol is ignored, never mis-read.
        assertNull(ReplayBridgeProtocol.parseEventLine(
                "{\"protocol\":2,\"seq\":1,\"type\":\"highlight\",\"atMs\":1}"));
        assertNull(ReplayBridgeProtocol.parseEventLine(
                "{\"protocol\":1,\"seq\":0,\"type\":\"highlight\",\"atMs\":1}"));
        assertNull(ReplayBridgeProtocol.parseEventLine(
                "{\"protocol\":1,\"seq\":1,\"type\":7,\"atMs\":1}"));
        assertNull(ReplayBridgeProtocol.parseEventLine(
                "{\"protocol\":1,\"seq\":1,\"type\":\"highlight\"}"));
        assertNull(ReplayBridgeProtocol.parseEventLine("{\"protocol\":1,\"seq\":1,\"type\":\"x\",\"atMs\":\"y\"}"));
        assertNull(ReplayBridgeProtocol.parseEventLine("{\"protocol\":1,\"seq\":1,\"type\":\"x\",\"atMs\":1,"
                + "\"label\":\"" + "a".repeat(ReplayBridgeProtocol.MAX_EVENT_LINE_BYTES) + "\"}"));
    }

    @Test
    void kindAndLabelFollowTheLauncherSanitizers() {
        assertEquals("kill", ReplayBridgeProtocol.sanitizeKind(" Kill! "));
        assertEquals("boss_kill-2", ReplayBridgeProtocol.sanitizeKind("Boss_Kill-2"));
        assertEquals("highlight", ReplayBridgeProtocol.sanitizeKind(""));
        assertEquals("highlight", ReplayBridgeProtocol.sanitizeKind("보스 처치"));
        assertEquals(ReplayBridgeProtocol.MAX_KIND_CHARS, ReplayBridgeProtocol.sanitizeKind("a".repeat(100)).length());

        assertEquals("보스 처치", ReplayBridgeProtocol.sanitizeLabel("  보스 처치  "));
        assertEquals("ab", ReplayBridgeProtocol.sanitizeLabel("a\u0000\u0007b"));
        assertEquals("", ReplayBridgeProtocol.sanitizeLabel(null));
        assertEquals(ReplayBridgeProtocol.MAX_LABEL_CHARS, ReplayBridgeProtocol.sanitizeLabel("가".repeat(500)).length());
    }

    @Test
    void presetListMatchesTheLauncher() {
        assertEquals(java.util.List.of("orbit", "follow", "cinematic-pan", "dramatic-zoom"),
                ReplayBridgeProtocol.PRESETS);
        assertTrue(ReplayBridgeProtocol.isPreset("orbit"));
        assertTrue(ReplayBridgeProtocol.isPreset("dramatic-zoom"));
        assertFalse(ReplayBridgeProtocol.isPreset("zoom"));
        assertFalse(ReplayBridgeProtocol.isPreset(null));
    }

    @Test
    void launcherSourcesNameTheSameProtocolConstants() throws Exception {
        Path rust = Path.of("../launcher/src-tauri/src/replaymod.rs");
        Path ts = Path.of("../launcher/src/core/bindings.ts");
        assumeTrue(Files.isReadable(rust) && Files.isReadable(ts), "launcher sources are not in this checkout");
        String rustText = Files.readString(rust, StandardCharsets.UTF_8);
        String tsText = Files.readString(ts, StandardCharsets.UTF_8);
        assertTrue(rustText.contains("const BRIDGE_PROTOCOL: u32 = 1;"));
        assertTrue(rustText.contains("pinion/replaymod-bridge"));
        assertTrue(rustText.contains("\"state.json\""));
        assertTrue(rustText.contains("\"events.jsonl\""));
        assertTrue(rustText.contains("\"bridge_ready\""));
        assertTrue(rustText.contains("\"highlight\""));
        assertTrue(rustText.contains("\"preset_request\""));
        assertTrue(tsText.contains("export interface ReplayBridgeSnapshot"));
        assertTrue(tsText.contains("export interface ReplayBridgeEvent"));
        assertTrue(tsText.contains("export interface ReplayBridgeApplyResult"));
        assertTrue(tsText.contains("\"bridge_ready\""));
    }
}
