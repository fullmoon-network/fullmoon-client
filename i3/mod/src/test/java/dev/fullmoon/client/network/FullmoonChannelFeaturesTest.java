package dev.fullmoon.client.network;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;
import java.util.regex.Pattern;

import com.google.gson.JsonArray;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import org.junit.jupiter.api.Test;

/**
 * The handshake's {@code features} array, read the way the server reads it.
 *
 * <p>This is not decoration: the server opens no chest for a player it pushes a native menu to, so
 * a client that stops announcing {@code menu_open} silently loses every native menu and is left
 * with the fallback surfaces only.
 */
final class FullmoonChannelFeaturesTest {
    /** coin-bridge's grammar for a feature name. */
    private static final Pattern FEATURE = Pattern.compile("[a-z][a-z0-9_]{0,31}");

    @Test
    void theHelloAnnouncesTheNativeMenu() {
        byte[] hello = BridgeProtocol.hello("3.3.0", FullmoonChannel.features(), List.of());
        JsonObject json = JsonParser.parseString(new String(hello, StandardCharsets.UTF_8)).getAsJsonObject();
        assertTrue(json.has("features"), "the hello carries a features array");

        List<String> announced = new ArrayList<>();
        JsonArray features = json.getAsJsonArray("features");
        features.forEach(name -> announced.add(name.getAsString()));

        assertTrue(announced.contains("menu_open"), announced::toString);
        assertEquals(List.of("season_v1", "season_hud", "menu_open"), announced,
            "the surfaces this client draws, and nothing it does not");
    }

    @Test
    void everyAnnouncedFeatureFitsTheServersGrammar() {
        List<String> announced = FullmoonChannel.features();
        assertEquals(announced.size(), announced.stream().distinct().count(), "no duplicates");
        for (String name : announced) {
            assertTrue(FEATURE.matcher(name).matches(), name);
        }
    }
}
