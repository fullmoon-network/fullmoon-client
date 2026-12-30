package dev.pinion.bridge.replay;

import com.mojang.blaze3d.platform.InputConstants;
import dev.pinion.hud.PinionClient;
import dev.pinion.hud.PinionKeys;
import net.fabricmc.api.EnvType;
import net.fabricmc.api.Environment;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.keymapping.v1.KeyMappingHelper;
import net.fabricmc.fabric.api.client.networking.v1.ClientPlayConnectionEvents;
import net.fabricmc.loader.api.FabricLoader;
import net.minecraft.client.KeyMapping;
import net.minecraft.client.Minecraft;
import org.lwjgl.glfw.GLFW;

import java.nio.file.Path;

/**
 * Fabric glue for the optional ReplayMod bridge.
 *
 * <p>Gate order matters. {@link FabricLoader#isModLoaded(String)} is a metadata
 * map lookup and comes first; no ReplayMod class is touched here. Only when
 * ReplayMod is installed does the bridge probe its classes (string-only
 * reflection), create its spool directory and register a key binding plus tick
 * listener. Without ReplayMod this method registers nothing, opens nothing and
 * allocates nothing: the mod behaves exactly as it did before this existed.
 */
@Environment(EnvType.CLIENT)
public final class ReplayBridgeBootstrap {
    public static final String REPLAYMOD_ID = "replaymod";
    private static final String[] PRESET_CYCLE = {
            "orbit", "follow", "cinematic-pan", "dramatic-zoom"
    };

    private static ReplayBridgeCore bridge;
    private static KeyMapping markKey;
    private static KeyMapping presetKey;
    private static int presetIndex;
    private static boolean attempted;

    private ReplayBridgeBootstrap() {
    }

    public static void register() {
        if (attempted) {
            return;
        }
        attempted = true;
        /* Gate #1: Fabric metadata lookup. Without ReplayMod we return before
           constructing anything — no key binds, no tick hook, no directory. */
        if (!FabricLoader.getInstance().isModLoaded(REPLAYMOD_ID)) {
            PinionClient.LOG.info("replaymod bridge idle (replaymod is not installed)");
            return;
        }
        try {
            FabricLoader loader = FabricLoader.getInstance();
            String fabricVersion = loader.getModContainer(REPLAYMOD_ID)
                    .map(container -> container.getMetadata().getVersion().getFriendlyString())
                    .orElse(null);
            String modVersion = loader.getModContainer(PinionClient.MOD_ID)
                    .map(container -> container.getMetadata().getVersion().getFriendlyString())
                    .orElse("");
            Path gameDir = loader.getGameDir();
            ReplayBridgeCore next = new ReplayBridgeCore(
                    gameDir,
                    () -> loader.isModLoaded(REPLAYMOD_ID),
                    ReplayBridgeProbe.reflective(),
                    ReplayBridgeBootstrap.class.getClassLoader(),
                    modVersion,
                    System::currentTimeMillis);
            if (!next.activate(fabricVersion)) {
                PinionClient.LOG.info("replaymod bridge idle (replaymod classes are not visible)");
                return;
            }
            markKey = KeyMappingHelper.registerKeyMapping(new KeyMapping(
                    "key.pinion.replaymark",
                    InputConstants.Type.KEYSYM,
                    GLFW.GLFW_KEY_F9,
                    PinionKeys.category()));
            presetKey = KeyMappingHelper.registerKeyMapping(new KeyMapping(
                    "key.pinion.replaypreset",
                    InputConstants.Type.KEYSYM,
                    GLFW.GLFW_KEY_F10,
                    PinionKeys.category()));
            ClientPlayConnectionEvents.JOIN.register((handler, sender, client) -> next.sessionStart());
            ClientTickEvents.END_CLIENT_TICK.register(ReplayBridgeBootstrap::tick);
            bridge = next;
            PinionClient.LOG.info("replaymod bridge active (replaymod {})", next.replaymodVersion());
        } catch (Throwable disabled) {
            /* The optional integration must never take the client down. */
            bridge = null;
            PinionClient.LOG.warn("replaymod bridge disabled: {}", disabled.toString());
        }
    }

    private static void tick(Minecraft client) {
        ReplayBridgeCore active = bridge;
        if (active == null || client.player == null) {
            return;
        }
        while (markKey.consumeClick()) {
            active.recordHighlight("manual", null);
        }
        while (presetKey.consumeClick()) {
            String preset = PRESET_CYCLE[presetIndex % PRESET_CYCLE.length];
            presetIndex++;
            active.requestPreset(preset, 0L, 0L);
        }
    }

    /** Programmatic entry point for other Pinion modules (for example a future
     *  kill/clutch detector). A no-op unless ReplayMod is installed. */
    public static boolean recordHighlight(String kind, String label) {
        ReplayBridgeCore active = bridge;
        return active != null && active.recordHighlight(kind, label);
    }

    /** Records a camera preset request for the launcher to apply later. */
    public static boolean requestPreset(String preset, long startMs, long endMs) {
        ReplayBridgeCore active = bridge;
        return active != null && active.requestPreset(preset, startMs, endMs);
    }

    public static boolean active() {
        return bridge != null;
    }
}
