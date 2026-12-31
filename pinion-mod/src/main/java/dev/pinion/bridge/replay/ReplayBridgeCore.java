package dev.pinion.bridge.replay;

import com.google.gson.JsonObject;

import java.io.IOException;
import java.io.RandomAccessFile;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.nio.file.StandardOpenOption;
import java.util.UUID;
import java.util.function.BooleanSupplier;
import java.util.function.LongSupplier;

/**
 * Local event spool for the optional in-game ReplayMod bridge.
 *
 * <p>Contract (protocol 1, see {@link ReplayBridgeProtocol}):
 * <ul>
 *   <li>{@code <gamedir>/pinion/replaymod-bridge/state.json} — bridge snapshot;</li>
 *   <li>{@code <gamedir>/pinion/replaymod-bridge/events.jsonl} — append-only NDJSON
 *       of {@code bridge_ready}, {@code highlight} and {@code preset_request}.</li>
 * </ul>
 *
 * <p><b>Zero-footprint rule.</b> When ReplayMod is not installed, {@link #activate}
 * returns {@code false} before the probe, before any directory is created and
 * before any file is touched; every {@code record*} call is then a single
 * boolean check. The bridge owns no threads, no timers and no open handles.
 */
public final class ReplayBridgeCore {
    /** How much of an existing spool is scanned to resume {@code seq} after a restart. */
    static final int MAX_RESUME_BYTES = 512 * 1024;

    private final Path directory;
    private final BooleanSupplier replayModLoaded;
    private final ReplayBridgeProbe probe;
    private final ClassLoader loader;
    private final String modVersion;
    private final LongSupplier clock;

    private volatile boolean active;
    private long sessionStartMs;
    private long seq;
    private String replaymodVersion;
    private boolean markerApi;
    private int probeCalls;

    public ReplayBridgeCore(
            Path gameDir,
            BooleanSupplier replayModLoaded,
            ReplayBridgeProbe probe,
            ClassLoader loader,
            String modVersion,
            LongSupplier clock) {
        this.directory = gameDir.resolve("pinion").resolve(ReplayBridgeProtocol.BRIDGE_DIR);
        this.replayModLoaded = replayModLoaded;
        this.probe = probe;
        this.loader = loader;
        this.modVersion = modVersion == null ? "" : modVersion;
        this.clock = clock;
    }

    /**
     * Activates the bridge only when ReplayMod is actually installed. A missing
     * mod is a plain {@code false}: no probe call, no directory, no file, no
     * class loading. A probe that throws (ClassNotFound / NoClassDefFoundError /
     * anything else) is treated as "absent" and never propagates.
     */
    public synchronized boolean activate(String fallbackVersion) {
        if (active) {
            return true;
        }
        if (!replayModLoaded.getAsBoolean()) {
            return false;
        }
        ReplayBridgeProbe.ReplayModDetection detection;
        try {
            probeCalls++;
            detection = probe.detect(loader, fallbackVersion);
        } catch (LinkageError | RuntimeException unavailable) {
            return false;
        }
        if (detection == null || !detection.present()) {
            return false;
        }
        try {
            Files.createDirectories(directory);
            seq = readLastSeq();
            replaymodVersion = detection.version();
            markerApi = detection.markerApi();
            long now = clock.getAsLong();
            sessionStartMs = now;
            if (!appendLine(ReplayBridgeProtocol.bridgeReadyEvent(seq + 1, now, replaymodVersion))) {
                return false;
            }
            seq++;
            active = true;
            if (!writeState(now)) {
                active = false;
                return false;
            }
        } catch (IOException | RuntimeException failed) {
            active = false;
            return false;
        }
        return true;
    }

    /** Records a highlight marker event at the current session offset. */
    public boolean recordHighlight(String kind, String label) {
        if (!active) {
            return false;
        }
        synchronized (this) {
            if (!active) {
                return false;
            }
            long now = clock.getAsLong();
            long offset = Math.max(0L, now - sessionStartMs);
            if (!appendLine(ReplayBridgeProtocol.highlightEvent(seq + 1, now, offset, kind, label))) {
                return false;
            }
            seq++;
            writeState(now);
            return true;
        }
    }

    /** Records a camera preset request. Unknown presets are ignored. */
    public boolean requestPreset(String preset, long startMs, long endMs) {
        if (!active || !ReplayBridgeProtocol.isPreset(preset)) {
            return false;
        }
        synchronized (this) {
            if (!active) {
                return false;
            }
            long now = clock.getAsLong();
            long offset = Math.max(0L, now - sessionStartMs);
            long start = Math.max(0L, startMs);
            long end = endMs > start ? endMs : 0L;
            if (!appendLine(ReplayBridgeProtocol.presetRequestEvent(seq + 1, now, offset, preset, start, end))) {
                return false;
            }
            seq++;
            writeState(now);
            return true;
        }
    }

    /** Called when the player joins a world so {@code offsetMs} starts at 0. */
    public synchronized void sessionStart() {
        sessionStartMs = clock.getAsLong();
    }

    private boolean appendLine(JsonObject event) {
        String line = event.toString();
        if (line.getBytes(StandardCharsets.UTF_8).length > ReplayBridgeProtocol.MAX_EVENT_LINE_BYTES) {
            return false;
        }
        try {
            Files.createDirectories(directory);
            Files.writeString(
                    directory.resolve(ReplayBridgeProtocol.EVENTS_FILE),
                    line + "\n",
                    StandardCharsets.UTF_8,
                    StandardOpenOption.CREATE,
                    StandardOpenOption.APPEND,
                    StandardOpenOption.WRITE);
            return true;
        } catch (IOException | RuntimeException failed) {
            return false;
        }
    }

    private boolean writeState(long now) {
        Path target = directory.resolve(ReplayBridgeProtocol.STATE_FILE);
        Path temp = directory.resolve(ReplayBridgeProtocol.STATE_FILE + ".tmp-" + UUID.randomUUID());
        try {
            Files.createDirectories(directory);
            Files.writeString(
                    temp,
                    ReplayBridgeProtocol.state(active, replaymodVersion, modVersion, markerApi, now, seq).toString(),
                    StandardCharsets.UTF_8,
                    StandardOpenOption.CREATE_NEW,
                    StandardOpenOption.WRITE);
            try {
                Files.move(temp, target, StandardCopyOption.REPLACE_EXISTING, StandardCopyOption.ATOMIC_MOVE);
            } catch (IOException atomicUnsupported) {
                Files.move(temp, target, StandardCopyOption.REPLACE_EXISTING);
            }
            return true;
        } catch (IOException | RuntimeException failed) {
            try {
                Files.deleteIfExists(temp);
            } catch (IOException ignored) {
                // best effort cleanup only
            }
            return false;
        }
    }

    /** Last sequence number in the existing spool, or 0 for a fresh bridge.
     *  Reads at most {@link #MAX_RESUME_BYTES} from the tail; a damaged line is
     *  skipped instead of breaking the next session. */
    private long readLastSeq() {
        Path file = directory.resolve(ReplayBridgeProtocol.EVENTS_FILE);
        if (!Files.isRegularFile(file)) {
            return 0;
        }
        long maxSeq = 0;
        try (RandomAccessFile access = new RandomAccessFile(file.toFile(), "r")) {
            long size = access.length();
            long start = Math.max(0L, size - MAX_RESUME_BYTES);
            access.seek(start);
            byte[] bytes = new byte[(int) Math.min(MAX_RESUME_BYTES, size)];
            int read = access.read(bytes);
            if (read <= 0) {
                return 0;
            }
            String text = new String(bytes, 0, read, StandardCharsets.UTF_8);
            String[] lines = text.split("\r?\n");
            int first = start > 0 ? 1 : 0;
            for (int i = first; i < lines.length; i++) {
                JsonObject event = ReplayBridgeProtocol.parseEventLine(lines[i]);
                if (event != null) {
                    maxSeq = Math.max(maxSeq, event.get("seq").getAsLong());
                }
            }
        } catch (IOException | RuntimeException ignored) {
            // a damaged spool must not block a fresh session
        }
        return maxSeq;
    }

    public boolean active() {
        return active;
    }

    public Path directory() {
        return directory;
    }

    public Path eventsFile() {
        return directory.resolve(ReplayBridgeProtocol.EVENTS_FILE);
    }

    public Path stateFile() {
        return directory.resolve(ReplayBridgeProtocol.STATE_FILE);
    }

    public long seq() {
        return seq;
    }

    public String replaymodVersion() {
        return replaymodVersion;
    }

    public boolean markerApi() {
        return markerApi;
    }

    public int probeCalls() {
        return probeCalls;
    }
}
