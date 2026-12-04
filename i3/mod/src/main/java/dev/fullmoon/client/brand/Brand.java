package dev.fullmoon.client.brand;

import java.io.InputStream;
import java.io.Reader;
import java.io.Writer;
import java.net.HttpURLConnection;
import java.net.URI;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;

import com.google.gson.Gson;
import com.google.gson.GsonBuilder;
import com.google.gson.JsonObject;
import com.google.gson.JsonParser;

import net.fabricmc.loader.api.FabricLoader;

import net.minecraft.client.resources.language.I18n;

/**
 * The server's name as the operator last set it in Discord, not the name this jar was
 * built with.
 *
 * The site already answers this on {@code /api/brand}: {@code serverName} is the guild's
 * display name, straight from the bot's snapshot, with {@code serverNameEn} beside it. The
 * client is the one surface that never asked — the title screen printed a literal, so a
 * rename reached the website, the bot and every in-game message while the client kept the
 * old name until someone rebuilt it.
 *
 * The rules are the server's own, copied rather than invented:
 *
 *   * the cache is read at startup so the first frame is right, then refreshed in the
 *     background — a fetch that is slow or fails never delays the game;
 *   * a missing, broken or old answer is not an error: the resource bundle's fallback
 *     name answers instead, so an offline client still says the name it shipped with;
 *   * the answer is cached on disk, so a restart with no network still shows the last
 *     name the operator chose.
 *
 * The URL and the cache path are system properties ({@code fullmoon.brand.url},
 * {@code fullmoon.brand.cache}) the same way {@code fullmoon.lobby} is, because the bench
 * has to be able to point this at a stub without a DNS entry.
 */
public final class Brand {
    /** Where the site answers. Overridable so a test can serve its own payload. */
    private static final String URL = System.getProperty("fullmoon.brand.url", "https://fullmoon.ink/api/brand");

    /** The fallback name, and the template the client's own wording is built from. */
    private static final String FALLBACK_KEY = "fullmoon.brand.name";

    /** How long a cached answer stays worth reading before the fetch is the only source. */
    static final long CACHE_TTL_MS = 7L * 24 * 60 * 60 * 1000;

    private static final Gson GSON = new GsonBuilder().setPrettyPrinting().create();

    /** What the cache file holds. Public fields, because Gson fills it. */
    public static final class Saved {
        public String serverName = "";
        public String serverNameEn = "";
        public String source = "";
        public long updatedAt;
    }

    private static volatile Saved live = new Saved();
    private static Path path;

    private Brand() {}

    /** Reads the cached answer, then asks the site in the background for a fresh one. */
    public static void load() {
        path = cachePath();
        Saved read = readCache(path);
        if (read != null) {
            live = read;
        }
        refreshAsync();
    }

    /** The display name: the operator's, or the one this jar shipped with. */
    public static String name() {
        Saved answer = live;
        if (!answer.serverName.isEmpty()) {
            return answer.serverName;
        }
        return I18n.get(FALLBACK_KEY);
    }

    /**
     * A resource-bundle line with {@code {brand}} replaced by {@link #name()}.
     *
     * Every string that names the server goes through here instead of through a literal, so
     * a rename is one edit in Discord and no client release at all.
     */
    public static String text(String key) {
        return I18n.get(key).replace("{brand}", name());
    }

    /** The name a fetch answer carries, or {@code null} when it carries none. */
    static String nameFrom(String body) {
        try {
            JsonObject json = JsonParser.parseString(body).getAsJsonObject();
            if (!json.has("serverName")) {
                return null;
            }
            String name = json.get("serverName").getAsString();
            return name.isBlank() ? null : name;
        } catch (Exception broken) {
            return null;
        }
    }

    private static void refreshAsync() {
        Thread worker = new Thread(Brand::refresh, "fullmoon-brand");
        worker.setDaemon(true);
        worker.start();
    }

    /**
     * One fetch, on its own thread: 2s to connect, 3s to answer, then the cache is rewritten
     * so the next start has the name before the network does anything.
     */
    private static void refresh() {
        try {
            HttpURLConnection connection = (HttpURLConnection) URI.create(URL).toURL().openConnection();
            connection.setConnectTimeout(2000);
            connection.setReadTimeout(3000);
            connection.setRequestProperty("Accept", "application/json");
            connection.setRequestProperty("User-Agent", "fullmoon-client");
            try (InputStream stream = connection.getInputStream()) {
                String body = new String(stream.readAllBytes(), StandardCharsets.UTF_8);
                String name = nameFrom(body);
                if (name == null) {
                    return;
                }
                Saved answer = new Saved();
                answer.serverName = name;
                answer.serverNameEn = englishFrom(body);
                answer.source = sourceFrom(body);
                answer.updatedAt = System.currentTimeMillis();
                live = answer;
                writeCache(path, answer);
            } finally {
                connection.disconnect();
            }
        } catch (Exception ignored) {
            // A rename is not worth a stack trace on every launch: the cached or shipped
            // name is already on screen, and the next start tries again.
        }
    }

    private static String englishFrom(String body) {
        try {
            JsonObject json = JsonParser.parseString(body).getAsJsonObject();
            return json.has("serverNameEn") ? json.get("serverNameEn").getAsString() : "";
        } catch (Exception broken) {
            return "";
        }
    }

    private static String sourceFrom(String body) {
        try {
            JsonObject json = JsonParser.parseString(body).getAsJsonObject();
            return json.has("source") ? json.get("source").getAsString() : "";
        } catch (Exception broken) {
            return "";
        }
    }

    private static Path cachePath() {
        String pinned = System.getProperty("fullmoon.brand.cache", "");
        if (!pinned.isEmpty()) {
            return Path.of(pinned);
        }
        return FabricLoader.getInstance().getConfigDir().resolve("fullmoon-brand.json");
    }

    private static Saved readCache(Path path) {
        if (path == null || !Files.exists(path)) {
            return null;
        }
        try (Reader reader = Files.newBufferedReader(path)) {
            Saved read = GSON.fromJson(reader, Saved.class);
            if (read == null || read.serverName == null) {
                return null;
            }
            // An answer from a rename the operator has since undone is worse than no answer:
            // the site is asked anyway, and until it replies the shipped name is honest.
            if (read.updatedAt > 0 && System.currentTimeMillis() - read.updatedAt > CACHE_TTL_MS) {
                return null;
            }
            return read;
        } catch (Exception ignored) {
            return null;
        }
    }

    private static void writeCache(Path path, Saved answer) {
        if (path == null) {
            return;
        }
        try {
            Files.createDirectories(path.getParent());
            try (Writer writer = Files.newBufferedWriter(path)) {
                GSON.toJson(answer, writer);
            }
        } catch (Exception ignored) {
            // A read-only config directory costs a fetch per launch, not correctness.
        }
    }
}
