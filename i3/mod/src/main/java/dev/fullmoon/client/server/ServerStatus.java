package dev.fullmoon.client.server;

import java.util.Locale;
import java.util.Objects;
import java.util.Optional;

import dev.fullmoon.client.network.BridgeState;

/**
 * What the 서버 pane says, as facts rather than as pixels.
 *
 * <p>Two feeds meet here and neither had a surface of its own before: {@code welcome}, which is the
 * handshake's own result, and {@code hud_sync}, whose figures rode on a one-line chip. So this
 * record answers the three questions a player actually asks when the client's native screens stop
 * appearing — is the bridge up, how many routes did it send, and is the server healthy right now —
 * from the snapshot the channel holds and from nothing else.
 *
 * <p>No language, no geometry and no game state: the screen resolves the {@code stateKey()} into
 * Korean or English, and a test can hold the answers without a running client. The staleness rule
 * is {@link BridgeState#liveMetrics}'s, deliberately: a figure the pane invented a second life for
 * would be a figure the HUD chip has already dropped.
 */
public record ServerStatus(
        BridgeState.Mode mode,
        int protocol,
        int waypoints,
        Optional<Figures> figures) {

    /** The server's last health figures, rounded the way both HUD chips round them. */
    public record Figures(long tps, long millis, long ageMillis) {}

    public ServerStatus {
        Objects.requireNonNull(mode, "mode");
        Objects.requireNonNull(figures, "figures");
    }

    public static ServerStatus of(BridgeState state, long now) {
        Objects.requireNonNull(state, "state");
        Optional<BridgeState.Metrics> live = BridgeState.liveMetrics(state, now);
        return new ServerStatus(
            state.mode(),
            state.serverProtocol(),
            state.waypoints().size(),
            live.map(metrics -> new Figures(
                Math.round(metrics.ticksPerSecond()),
                Math.round(metrics.tickMilliseconds()),
                Math.max(0, now - metrics.receivedAt()))));
    }

    /** Whether the server answers with native surfaces at all; the question the pane exists for. */
    public boolean bridges() {
        return mode == BridgeState.Mode.ACTIVE;
    }

    /**
     * The mode's own line, as a language key. One key per mode rather than a sentence assembled in
     * code: a fallback and an incompatible protocol are the two states where a player needs to be
     * told what to do, and both read differently from "still waiting".
     */
    public String stateKey() {
        return "fullmoon.server.link." + mode.name().toLowerCase(Locale.ROOT);
    }
}
