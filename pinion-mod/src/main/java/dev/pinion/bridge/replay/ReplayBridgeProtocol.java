package dev.pinion.bridge.replay;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import java.util.List;
import java.util.Locale;

/**
 * Wire and file contract of the optional in-game ReplayMod bridge (protocol 1).
 *
 * <p>The launcher mirrors this exact shape in
 * {@code launcher/src-tauri/src/replaymod.rs} and
 * {@code launcher/src/core/bindings.ts}. The shared fixture
 * {@code launcher/src-tauri/tests/fixtures/replaymod-bridge-events.jsonl} is
 * parsed by both sides' tests.
 *
 * <p>Pure JDK + Gson on purpose: nothing in this package may import a ReplayMod
 * class. ReplayMod is optional and must remain unloadable.
 */
public final class ReplayBridgeProtocol {
    public static final int PROTOCOL = 1;

    public static final String BRIDGE_DIR = "replaymod-bridge";
    public static final String STATE_FILE = "state.json";
    public static final String EVENTS_FILE = "events.jsonl";

    public static final String TYPE_BRIDGE_READY = "bridge_ready";
    public static final String TYPE_HIGHLIGHT = "highlight";
    public static final String TYPE_PRESET_REQUEST = "preset_request";

    public static final List<String> PRESETS =
            List.of("orbit", "follow", "cinematic-pan", "dramatic-zoom");

    public static final int MAX_KIND_CHARS = 40;
    public static final int MAX_LABEL_CHARS = 80;
    public static final int MAX_EVENT_LINE_BYTES = 4096;
    public static final int MAX_EVENTS = 2000;

    private ReplayBridgeProtocol() {
    }

    /** First line of every session, so the launcher can tell a live bridge
     *  from an old spool even before any player input. */
    public static JsonObject bridgeReadyEvent(long seq, long atMs, String replaymodVersion) {
        JsonObject event = envelope(TYPE_BRIDGE_READY, seq, atMs);
        event.addProperty("replaymodVersion", cap(replaymodVersion, 64));
        return event;
    }

    public static JsonObject highlightEvent(long seq, long atMs, long offsetMs, String kind, String label) {
        JsonObject event = envelope(TYPE_HIGHLIGHT, seq, atMs);
        event.addProperty("offsetMs", Math.max(0L, offsetMs));
        event.addProperty("kind", sanitizeKind(kind));
        event.addProperty("label", sanitizeLabel(label));
        return event;
    }

    public static JsonObject presetRequestEvent(
            long seq, long atMs, long offsetMs, String preset, long startMs, long endMs) {
        JsonObject event = envelope(TYPE_PRESET_REQUEST, seq, atMs);
        event.addProperty("offsetMs", Math.max(0L, offsetMs));
        event.addProperty("preset", preset);
        event.addProperty("startMs", Math.max(0L, startMs));
        event.addProperty("endMs", Math.max(0L, endMs));
        return event;
    }

    public static JsonObject state(
            boolean active,
            String replaymodVersion,
            String modVersion,
            boolean markerApi,
            long updatedAtMs,
            long lastSeq) {
        JsonObject state = new JsonObject();
        state.addProperty("protocol", PROTOCOL);
        state.addProperty("active", active);
        state.addProperty("replaymodVersion", cap(replaymodVersion, 64));
        state.addProperty("modVersion", cap(modVersion, 32));
        state.addProperty("markerApi", markerApi);
        state.addProperty("updatedAtMs", updatedAtMs);
        state.addProperty("lastSeq", lastSeq);
        return state;
    }

    private static JsonObject envelope(String type, long seq, long atMs) {
        JsonObject event = new JsonObject();
        event.addProperty("protocol", PROTOCOL);
        event.addProperty("seq", seq);
        event.addProperty("type", type);
        event.addProperty("atMs", atMs);
        return event;
    }

    /** Mirrors the launcher's {@code sanitize_kind}: ASCII lower-case,
     *  {@code a-z0-9_-}, at most 40 characters, safe default when empty. */
    public static String sanitizeKind(String kind) {
        String value = kind == null ? "" : kind.trim().toLowerCase(Locale.ROOT);
        StringBuilder filtered = new StringBuilder(value.length());
        for (int i = 0; i < value.length() && filtered.length() < MAX_KIND_CHARS; i++) {
            char ch = value.charAt(i);
            boolean allowed = (ch >= 'a' && ch <= 'z') || (ch >= '0' && ch <= '9') || ch == '_' || ch == '-';
            if (allowed) {
                filtered.append(ch);
            }
        }
        return filtered.length() == 0 ? "highlight" : filtered.toString();
    }

    /** Mirrors the launcher's marker label rule: control characters removed,
     *  trimmed, at most 80 characters. An empty label stays empty so the
     *  launcher can fall back to its own "Fullmoon · kind" wording. */
    public static String sanitizeLabel(String label) {
        if (label == null) {
            return "";
        }
        StringBuilder filtered = new StringBuilder(label.length());
        for (int i = 0; i < label.length(); i++) {
            char ch = label.charAt(i);
            if (!Character.isISOControl(ch)) {
                filtered.append(ch);
            }
        }
        return cap(filtered.toString(), MAX_LABEL_CHARS);
    }

    public static boolean isPreset(String preset) {
        return preset != null && PRESETS.contains(preset);
    }

    /** Parses one {@code events.jsonl} line. Returns {@code null} for blank,
     *  malformed or foreign-protocol lines so a reader can skip them without
     *  failing the rest of the spool. */
    public static JsonObject parseEventLine(String line) {
        if (line == null) {
            return null;
        }
        String trimmed = line.trim();
        if (trimmed.isEmpty() || trimmed.length() > MAX_EVENT_LINE_BYTES) {
            return null;
        }
        try {
            JsonElement parsed = JsonParser.parseString(trimmed);
            if (!parsed.isJsonObject()) {
                return null;
            }
            JsonObject event = parsed.getAsJsonObject();
            if (!isNumber(event, "protocol") || event.get("protocol").getAsLong() != PROTOCOL) {
                return null;
            }
            if (!isNumber(event, "seq") || event.get("seq").getAsLong() < 1) {
                return null;
            }
            if (!event.has("type") || !event.get("type").isJsonPrimitive()
                    || !event.get("type").getAsJsonPrimitive().isString()) {
                return null;
            }
            if (!isNumber(event, "atMs")) {
                return null;
            }
            return event;
        } catch (RuntimeException malformed) {
            return null;
        }
    }

    private static boolean isNumber(JsonObject object, String key) {
        return object.has(key)
                && object.get(key).isJsonPrimitive()
                && object.get(key).getAsJsonPrimitive().isNumber();
    }

    static String cap(String value, int max) {
        if (value == null) {
            return "";
        }
        String trimmed = value.trim();
        if (trimmed.length() <= max) {
            return trimmed;
        }
        int end = max;
        if (end > 0 && Character.isHighSurrogate(trimmed.charAt(end - 1))) {
            end--;
        }
        return trimmed.substring(0, end);
    }
}
