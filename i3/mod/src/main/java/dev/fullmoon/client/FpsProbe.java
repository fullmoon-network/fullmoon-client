package dev.fullmoon.client;

import java.util.Locale;

import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.minecraft.client.Minecraft;

import org.slf4j.Logger;
import org.slf4j.LoggerFactory;

/**
 * Opt-in acceptance probe for real capture-impact measurements. A game started
 * with {@code -Dfullmoon.perfProbe=true} logs one machine-readable FPS sample
 * per second while a world is loaded; a normal launch is untouched.
 */
public final class FpsProbe {
    private static final Logger LOG = LoggerFactory.getLogger("Fullmoon/Perf");
    private static final boolean ENABLED = Boolean.getBoolean("fullmoon.perfProbe");
    private static long lastSampleNs;

    private FpsProbe() {}

    public static void register() {
        if (!ENABLED) return;
        ClientTickEvents.END_CLIENT_TICK.register(FpsProbe::sample);
    }

    private static void sample(Minecraft client) {
        if (client.player == null) {
            lastSampleNs = 0;
            return;
        }
        long now = System.nanoTime();
        if (lastSampleNs == 0) {
            lastSampleNs = now;
            return;
        }
        long elapsed = now - lastSampleNs;
        if (elapsed < 1_000_000_000L) return;
        lastSampleNs = now;
        int fps = client.getFps();
        double frameMs = fps > 0 ? 1_000.0 / fps : 0.0;
        LOG.info("fps={} frame_ms={} elapsed_ms={} epoch_ms={} throttle={}",
            fps,
            String.format(Locale.ROOT, "%.3f", frameMs),
            elapsed / 1_000_000L,
            System.currentTimeMillis(),
            client.getFramerateLimitTracker().getThrottleReason());
    }
}
