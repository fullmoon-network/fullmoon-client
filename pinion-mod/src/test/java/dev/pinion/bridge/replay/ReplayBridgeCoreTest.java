package dev.pinion.bridge.replay;

import com.google.gson.JsonObject;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.io.TempDir;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;
import java.util.concurrent.atomic.AtomicLong;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

class ReplayBridgeCoreTest {
    @TempDir
    Path gameDir;

    private static ReplayBridgeProbe.ReplayModDetection present(String version) {
        return new ReplayBridgeProbe.ReplayModDetection(version, true);
    }

    private static ReplayBridgeCore core(Path gameDir, boolean loaded, ReplayBridgeProbe probe, AtomicLong clock) {
        return new ReplayBridgeCore(
                gameDir,
                () -> loaded,
                probe,
                ReplayBridgeCoreTest.class.getClassLoader(),
                "1.0.0",
                clock::get);
    }

    @Test
    void missingReplayModIsAZeroFootprintNoOp() {
        AtomicLong clock = new AtomicLong(1_000_000L);
        int[] probeCalls = {0};
        ReplayBridgeProbe exploding = (loader, fallback) -> {
            probeCalls[0]++;
            throw new AssertionError("probe must not run when ReplayMod is absent");
        };
        ReplayBridgeCore bridge = core(gameDir, false, exploding, clock);

        assertFalse(bridge.activate(null));
        assertEquals(0, probeCalls[0], "probe must not be called");
        assertFalse(bridge.active());
        assertFalse(Files.exists(bridge.directory()), "no directory may be created");

        // Every record call stays a single boolean check: no probe, no IO.
        long started = System.nanoTime();
        for (int i = 0; i < 200_000; i++) {
            assertFalse(bridge.recordHighlight("kill", "label"));
            assertFalse(bridge.requestPreset("orbit", 0L, 0L));
        }
        long elapsedMs = (System.nanoTime() - started) / 1_000_000L;
        assertTrue(elapsedMs < 2000L, "inactive bridge must stay effectively free, took " + elapsedMs + "ms");
        assertEquals(0, probeCalls[0]);
        assertFalse(Files.exists(bridge.directory()));
        assertFalse(Files.exists(bridge.eventsFile()));
        assertFalse(Files.exists(bridge.stateFile()));
    }

    @Test
    void probeFailureDegradesToInactiveWithoutThrowing() {
        AtomicLong clock = new AtomicLong(1_000_000L);

        ReplayBridgeProbe noClassDef = (loader, fallback) -> {
            throw new NoClassDefFoundError("com/replaymod/replay/ReplayModReplay");
        };
        ReplayBridgeCore first = core(gameDir, true, noClassDef, clock);
        assertFalse(first.activate(null));
        assertEquals(1, first.probeCalls());
        assertFalse(first.active());
        assertFalse(Files.exists(first.directory()));

        ReplayBridgeProbe runtime = (loader, fallback) -> {
            throw new IllegalStateException("simulated ClassNotFoundException wrapper");
        };
        ReplayBridgeCore second = core(gameDir, true, runtime, clock);
        assertFalse(second.activate(null));
        assertFalse(second.active());
        assertFalse(Files.exists(second.directory()));

        ReplayBridgeCore absent = core(gameDir, true, (loader, fallback) -> ReplayBridgeProbe.ABSENT, clock);
        assertFalse(absent.activate(null));
        assertFalse(absent.active());
        assertFalse(Files.exists(absent.directory()));

        ReplayBridgeCore blank = core(gameDir, true, (loader, fallback) -> present("  "), clock);
        assertFalse(blank.activate(null));
        assertFalse(blank.active());
        assertFalse(Files.exists(blank.directory()));
    }

    @Test
    void realReflectiveProbeReportsAbsentReplayModWithoutClassNotFound() {
        // This test classpath has no ReplayMod jar at all: the exact production
        // probe must resolve it as absent and never let ClassNotFoundException
        // or NoClassDefFoundError escape.
        ReplayBridgeProbe probe = ReplayBridgeProbe.reflective();
        ReplayBridgeProbe.ReplayModDetection detection =
                probe.detect(ReplayBridgeCoreTest.class.getClassLoader(), "0.0.0");
        assertNotNull(detection);
        assertFalse(detection.present());
        assertEquals(null, detection.version());
        assertFalse(detection.markerApi());

        ReplayBridgeCore bridge = core(gameDir, true, probe, new AtomicLong(1_000_000L));
        assertFalse(bridge.activate("0.0.0"));
        assertFalse(bridge.active());
        assertFalse(Files.exists(bridge.directory()));
        assertEquals(1, bridge.probeCalls());
    }

    @Test
    void activeBridgeWritesProtocolEventsAndState() throws IOException {
        AtomicLong clock = new AtomicLong(1_000_000L);
        ReplayBridgeCore bridge = core(gameDir, true, (loader, fallback) -> present("2.6.11"), clock);

        assertTrue(bridge.activate("2.6.11 fallback"));
        assertTrue(bridge.active());
        assertEquals("2.6.11", bridge.replaymodVersion());
        assertTrue(bridge.markerApi());
        assertTrue(Files.isDirectory(bridge.directory()));

        clock.set(1_002_500L);
        assertTrue(bridge.recordHighlight("Kill!", "보스 처치"));
        clock.set(1_003_000L);
        assertTrue(bridge.requestPreset("orbit", 0L, 0L));
        assertFalse(bridge.requestPreset("bogus", 0L, 0L), "unknown preset must be ignored");
        assertEquals(3, bridge.seq());

        List<String> lines = Files.readAllLines(bridge.eventsFile(), StandardCharsets.UTF_8);
        assertEquals(3, lines.size());
        JsonObject ready = ReplayBridgeProtocol.parseEventLine(lines.get(0));
        JsonObject highlight = ReplayBridgeProtocol.parseEventLine(lines.get(1));
        JsonObject preset = ReplayBridgeProtocol.parseEventLine(lines.get(2));
        assertNotNull(ready);
        assertNotNull(highlight);
        assertNotNull(preset);
        assertEquals("bridge_ready", ready.get("type").getAsString());
        assertEquals("2.6.11", ready.get("replaymodVersion").getAsString());
        assertEquals("highlight", highlight.get("type").getAsString());
        assertEquals(2, highlight.get("seq").getAsLong());
        assertEquals(1_002_500L, highlight.get("atMs").getAsLong());
        assertEquals(2_500L, highlight.get("offsetMs").getAsLong());
        assertEquals("kill", highlight.get("kind").getAsString());
        assertEquals("보스 처치", highlight.get("label").getAsString());
        assertEquals("preset_request", preset.get("type").getAsString());
        assertEquals("orbit", preset.get("preset").getAsString());
        assertEquals(0L, preset.get("startMs").getAsLong());
        assertEquals(0L, preset.get("endMs").getAsLong());

        String stateText = Files.readString(bridge.stateFile(), StandardCharsets.UTF_8);
        assertTrue(stateText.contains("\"protocol\":1"));
        assertTrue(stateText.contains("\"active\":true"));
        assertTrue(stateText.contains("\"lastSeq\":3"));
        assertTrue(stateText.contains("\"replaymodVersion\":\"2.6.11\""));
        assertTrue(stateText.contains("\"modVersion\":\"1.0.0\""));
        assertTrue(stateText.contains("\"markerApi\":true"));
        assertTrue(stateText.contains("\"updatedAtMs\":1003000"));

        try (var listing = Files.list(bridge.directory())) {
            assertFalse(listing.anyMatch(path -> path.getFileName().toString().contains(".tmp-")),
                    "state rewrite must not leave temporary files behind");
        }
    }

    @Test
    void seqResumesAcrossSessionsAndJoinsResetTheOffset() throws IOException {
        AtomicLong clock = new AtomicLong(5_000L);
        ReplayBridgeCore first = core(gameDir, true, (loader, fallback) -> present("2.6.11"), clock);
        assertTrue(first.activate(null));
        clock.set(6_000L);
        assertTrue(first.recordHighlight("manual", null));

        ReplayBridgeCore second = core(gameDir, true, (loader, fallback) -> present("2.6.11"), clock);
        clock.set(9_000L);
        assertTrue(second.activate(null));
        second.sessionStart();
        clock.set(9_400L);
        assertTrue(second.recordHighlight("manual", "after join"));

        List<String> lines = Files.readAllLines(second.eventsFile(), StandardCharsets.UTF_8);
        assertEquals(4, lines.size());
        assertEquals(1, ReplayBridgeProtocol.parseEventLine(lines.get(0)).get("seq").getAsLong());
        assertEquals(2, ReplayBridgeProtocol.parseEventLine(lines.get(1)).get("seq").getAsLong());
        assertEquals(3, ReplayBridgeProtocol.parseEventLine(lines.get(2)).get("seq").getAsLong());
        assertEquals(4, ReplayBridgeProtocol.parseEventLine(lines.get(3)).get("seq").getAsLong());
        assertEquals(400L, ReplayBridgeProtocol.parseEventLine(lines.get(3)).get("offsetMs").getAsLong());
    }

    @Test
    void damagedSpoolLinesAreSkippedInsteadOfFailingTheNextSession() throws IOException {
        Path directory = gameDir.resolve("pinion").resolve(ReplayBridgeProtocol.BRIDGE_DIR);
        Files.createDirectories(directory);
        Files.writeString(directory.resolve(ReplayBridgeProtocol.EVENTS_FILE),
                "garbage\n{\"protocol\":1,\"seq\":7,\"type\":\"highlight\",\"atMs\":1}\n{\"protocol\":9,\"seq\":99,"
                        + "\"type\":\"highlight\",\"atMs\":1}\n",
                StandardCharsets.UTF_8);
        AtomicLong clock = new AtomicLong(10_000L);
        ReplayBridgeCore bridge = core(gameDir, true, (loader, fallback) -> present("2.6.11"), clock);
        assertTrue(bridge.activate(null));
        assertEquals(8, bridge.seq(), "seq continues after the highest valid line, skipping garbage");
    }

    @Test
    void readonlyGameDirectoryDegradesToInactiveInsteadOfCrashing() throws IOException {
        Path locked = gameDir.resolve("locked");
        Files.createDirectories(locked);
        Files.writeString(locked.resolve("pinion"), "not a directory", StandardCharsets.UTF_8);
        AtomicLong clock = new AtomicLong(1_000L);
        ReplayBridgeCore bridge = new ReplayBridgeCore(
                locked,
                () -> true,
                (loader, fallback) -> present("2.6.11"),
                ReplayBridgeCoreTest.class.getClassLoader(),
                "1.0.0",
                clock::get);
        assertFalse(bridge.activate(null));
        assertFalse(bridge.active());
        assertFalse(bridge.recordHighlight("kill", "x"));
    }

    @Test
    void sanitizedKindAndLabelStayBoundedInTheSpool() throws IOException {
        AtomicLong clock = new AtomicLong(1_000L);
        ReplayBridgeCore bridge = core(gameDir, true, (loader, fallback) -> present("2.6.11"), clock);
        assertTrue(bridge.activate(null));
        assertTrue(bridge.recordHighlight("보스!! 처치", "가".repeat(500)));
        String line = Files.readAllLines(bridge.eventsFile(), StandardCharsets.UTF_8).get(1);
        JsonObject event = ReplayBridgeProtocol.parseEventLine(line);
        assertNotNull(event);
        assertEquals("highlight", event.get("kind").getAsString());
        assertEquals(ReplayBridgeProtocol.MAX_LABEL_CHARS, event.get("label").getAsString().length());
        assertTrue(line.getBytes(StandardCharsets.UTF_8).length <= ReplayBridgeProtocol.MAX_EVENT_LINE_BYTES);
    }
}
