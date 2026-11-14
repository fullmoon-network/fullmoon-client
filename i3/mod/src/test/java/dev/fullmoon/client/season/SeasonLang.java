package dev.fullmoon.client.season;

import java.io.IOException;
import java.io.InputStream;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;

import com.google.gson.JsonElement;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

/** A lang resource as a {@link SeasonCopy.Words} table, so the copy is checked against the real files. */
final class SeasonLang {
    private SeasonLang() {}

    static Map<String, String> map(String resource) {
        Map<String, String> map = new LinkedHashMap<>();
        try (InputStream in = SeasonLang.class.getResourceAsStream(resource)) {
            JsonObject json;
            try (InputStreamReader reader = new InputStreamReader(in, StandardCharsets.UTF_8)) {
                json = JsonParser.parseReader(reader).getAsJsonObject();
            }
            for (Map.Entry<String, JsonElement> entry : json.entrySet()) {
                map.put(entry.getKey(), entry.getValue().getAsString());
            }
        } catch (IOException error) {
            throw new IllegalStateException("lang table " + resource, error);
        }
        return map;
    }

    static SeasonCopy.Words table(String resource) {
        Map<String, String> map = map(resource);
        return (key, args) -> {
            String value = map.get(key);
            return value == null ? key : String.format(Locale.ROOT, value, args);
        };
    }
}
