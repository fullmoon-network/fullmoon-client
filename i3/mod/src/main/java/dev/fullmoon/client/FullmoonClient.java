package dev.fullmoon.client;

import java.util.List;

import dev.fullmoon.client.map.MapScreen;
import dev.fullmoon.client.menu.ServerMenuSample;
import dev.fullmoon.client.menu.ServerMenuScreen;
import dev.fullmoon.client.network.FullmoonChannel;
import dev.fullmoon.client.pause.PauseMenuScreen;
import dev.fullmoon.client.prefs.ClientPrefs;
import dev.fullmoon.client.season.SeasonSample;
import dev.fullmoon.client.season.SeasonScreen;
import dev.fullmoon.client.settings.SettingsScreen;
import dev.fullmoon.client.sound.GameSounds;
import dev.fullmoon.client.text.Typeset;
import dev.fullmoon.client.title.FullmoonTitleScreen;
import dev.fullmoon.client.ui.DevScreen;
import dev.fullmoon.client.warp.WarpScreen;

import net.fabricmc.api.ClientModInitializer;
import net.fabricmc.fabric.api.client.event.lifecycle.v1.ClientTickEvents;
import net.fabricmc.fabric.api.client.keymapping.v1.KeyMappingHelper;
import net.fabricmc.fabric.api.client.screen.v1.ScreenEvents;
import net.fabricmc.fabric.api.client.screen.v1.ScreenKeyboardEvents;
import net.fabricmc.fabric.api.resource.v1.ResourceLoader;
import net.fabricmc.fabric.api.resource.v1.reloader.ResourceReloaderKeys;

import net.minecraft.client.KeyMapping;
import net.minecraft.client.gui.screens.PauseScreen;
import net.minecraft.client.gui.screens.TitleScreen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.resources.Identifier;
import net.minecraft.server.packs.PackType;
import net.minecraft.server.packs.resources.ResourceManagerReloadListener;

import com.mojang.blaze3d.platform.InputConstants;

/**
 * Client entrypoint. Every hook here is a public Fabric API surface, and the one place this
 * client needs something vanilla keeps to itself — the GUI render state — is opened by a single
 * access-widener line instead of an injected method. The only mixins are the four under
 * {@code dev.fullmoon.client.mixin}, which cut the cost of loading this client's fonts.
 */
public final class FullmoonClient implements ClientModInitializer {
    public static final String NAMESPACE = "fullmoon";

    private static final KeyMapping.Category CATEGORY =
        KeyMapping.Category.register(Identifier.fromNamespaceAndPath(NAMESPACE, "client"));

    /**
     * A key and the page it opens. One binding per page, in the rail's own order, so a key that
     * reached a page the rail could not is a key that would have to be added here to exist.
     */
    private record Binding(KeyMapping mapping, DevScreen.Page page) {}

    private static final List<Binding> BINDINGS = List.of(
        new Binding(key("specimen", InputConstants.KEY_F6), DevScreen.Page.SPECIMEN),
        new Binding(key("kit", InputConstants.KEY_F7), DevScreen.Page.KIT),
        new Binding(key("list", InputConstants.KEY_F8), DevScreen.Page.LIST));

    private static final KeyMapping SETTINGS = key("settings", InputConstants.KEY_F9);
    private static final KeyMapping HUD_EDITOR = key("hud", InputConstants.KEY_F10);
    private static final KeyMapping MAP = key("map", InputConstants.KEY_M);

    private static boolean fixtureShown;
    private static boolean seasonFixtureShown;
    /** Whether the screen being built is the game's own menu, asked for from the client's menu. */
    private static boolean vanillaPauseAsked;

    @Override
    public void onInitializeClient() {
        for (Binding binding : BINDINGS) {
            KeyMappingHelper.registerKeyMapping(binding.mapping());
        }
        KeyMappingHelper.registerKeyMapping(SETTINGS);
        KeyMappingHelper.registerKeyMapping(HUD_EDITOR);
        KeyMappingHelper.registerKeyMapping(MAP);
        FullmoonChannel.register();
        GameSounds.install();
        ClientPrefs.load();
        // The name the operator set in Discord, asked for here rather than baked into the
        // jar: the site's /api/brand answers it, the cache makes the first frame right, and
        // a fetch that fails leaves the shipped name alone.
        dev.fullmoon.client.brand.Brand.load();
        ClipEvents.register();
        FpsProbe.register();
        dev.fullmoon.client.hud.HudOverlay.init();

        ClientTickEvents.END_CLIENT_TICK.register(client -> {
            while (SETTINGS.consumeClick()) {
                client.setScreen(new SettingsScreen(client.screen));
            }
            while (HUD_EDITOR.consumeClick()) {
                client.setScreen(new dev.fullmoon.client.hud.HudEditorScreen(client.screen));
            }
            // The map is deliberately absent from the screen route below. Its default key is a
            // letter, and that route fires after a screen has already taken the key — so on any
            // surface with a text field, typing the letter would open the map. In play, where a
            // map is asked for, this queue is the only source of clicks anyway.
            while (MAP.consumeClick()) {
                client.setScreen(new MapScreen(client.screen));
            }
            for (Binding binding : BINDINGS) {
                while (binding.mapping().consumeClick()) {
                    client.setScreen(DevScreen.open(binding.page()));
                }
            }
        });

        // The game only drains KeyMapping clicks while no screen is open, so a binding that
        // opens a surface would be dead on the title screen and in every menu — exactly where
        // a client's own screens are reached from. These are the same bindings, read directly.
        ScreenEvents.AFTER_INIT.register((client, screen, scaledWidth, scaledHeight) ->
            ScreenKeyboardEvents.afterKeyPress(screen).register((current, key) -> {
                if (bound(SETTINGS, key)) {
                    // A surface already showing the hub's pages closes on F9; the HUD editor and
                    // the in-game menu do not, because settings over them is what the key is for
                    // and closing the menu would drop the player back into the world instead.
                    if (current instanceof dev.fullmoon.client.ui.SurfaceScreen surfaceScreen
                            && !(current instanceof dev.fullmoon.client.hud.HudEditorScreen)
                            && !(current instanceof FullmoonTitleScreen)
                            && !(current instanceof PauseMenuScreen)) {
                        surfaceScreen.onClose();
                    } else {
                        client.setScreen(new SettingsScreen(current));
                    }
                    return;
                }
                if (bound(HUD_EDITOR, key)) {
                    if (current instanceof dev.fullmoon.client.hud.HudEditorScreen hudEditor) {
                        hudEditor.onClose();
                    } else {
                        client.setScreen(new dev.fullmoon.client.hud.HudEditorScreen(current));
                    }
                    return;
                }
                for (Binding binding : BINDINGS) {
                    // Re-opening a page on top of itself throws its state away, and on this route
                    // the binding fires while that very page holds the keyboard.
                    boolean up = current instanceof DevScreen dev && dev.page() == binding.page();
                    if (!up && bound(binding.mapping(), key)) {
                        client.setScreen(DevScreen.open(binding.page()));
                        return;
                    }
                }
            }));

        // Every route to the menu — boot, a disconnect, closing a screen with no world — builds a
        // vanilla TitleScreen, so swapping it here catches all of them without a mixin. The swap
        // waits a task so it does not replace a screen from inside that screen's own init.
        ScreenEvents.AFTER_INIT.register((client, screen, scaledWidth, scaledHeight) -> {
            if (screen instanceof TitleScreen) {
                client.execute(() -> {
                    if (client.screen == screen) {
                        client.setScreen(new FullmoonTitleScreen());
                    }
                });
            }
        });

        // Esc, F3+Esc on a server, and the pause the game makes for itself when the window loses
        // focus all end in the same screen, the game's PauseScreen with its menu — in 26.1.2 the
        // first two come from KeyboardHandler through Minecraft.pauseGame, the third from
        // Minecraft.pauseIfInactive, half a second after the window stopped being focused. The one
        // pause that shows no menu at all is F3+Esc in a single-player world, which the game builds
        // as PauseScreen(false): that one is left alone, because the player asked for a pause and
        // not for a menu. So the guard is about the menu the game chose to draw, not about who
        // asked for it.
        //
        // The player's own Esc gets the opening cue; a pause the game made because the window lost
        // focus does not, because the player is not looking at it — the menu is there, silent, when
        // they come back. And the one PauseScreen the client opens itself, from the 게임 메뉴 row,
        // is a door into the game's own menu, so the swap stands aside for it once.
        ScreenEvents.AFTER_INIT.register((client, screen, scaledWidth, scaledHeight) -> {
            if (screen instanceof PauseScreen pause && pause.showsPauseMenu() && !takeVanillaPause()) {
                boolean asked = client.isWindowActive();
                client.execute(() -> {
                    if (client.screen == screen) {
                        client.setScreen(new PauseMenuScreen(asked));
                    }
                });
            }
        });

        // The game builds its title screen once more when the loading overlay lifts, so a fixture
        // opened on the first one would be replaced; wait until nothing is loading.
        ClientTickEvents.END_CLIENT_TICK.register(client -> {
            if (!fixtureShown && client.getOverlay() == null
                    && client.screen instanceof FullmoonTitleScreen title) {
                fixtureShown = true;
                ServerMenuSample.requested().ifPresent(menu -> client.setScreen(new ServerMenuScreen(title, menu)));
                if (!ServerMenuSample.waypoints().isEmpty()) {
                    client.setScreen(new WarpScreen(title));
                }
            }
            // A season fixture draws reward and mission items, which cannot be built before a
            // world has bound their components, so it waits for one. The error fixture runs the
            // screen's live send path against a bridge-less backend, so the refusal is drawn.
            if (!seasonFixtureShown && client.player != null && client.screen == null) {
                seasonFixtureShown = true;
                if (SeasonSample.liveErrorRequested()) {
                    SeasonSample.requested().ifPresent(pass ->
                        client.setScreen(new SeasonScreen(null, pass)));
                } else {
                    SeasonSample.requested().ifPresent(pass ->
                        client.setScreen(SeasonSample.screen(null, pass)));
                }
            }
        });

        // Font metrics are memoised, and a resource pack can replace a provider under us. The
        // ordering against FONTS is what makes this run after the atlases are rebuilt, not
        // before, when it would re-measure the glyphs it just threw away.
        Identifier typeset = Identifier.fromNamespaceAndPath(NAMESPACE, "typeset");
        ResourceLoader loader = ResourceLoader.get(PackType.CLIENT_RESOURCES);
        loader.registerReloadListener(typeset,
            (ResourceManagerReloadListener) manager -> Typeset.invalidate());
        loader.addListenerOrdering(ResourceReloaderKeys.Client.FONTS, typeset);
    }

    /**
     * Asks the swap that stands in for Esc to leave the next pause screen alone: the in-game menu's
     * 게임 메뉴 row opens the game's own menu for the advancement tree, statistics' siblings, the
     * feedback buttons and the dialogs a server sends, and a swap there would put the player back
     * on the row they just clicked. One shot, because every later pause is Esc's again.
     */
    public static void askForVanillaPause() {
        vanillaPauseAsked = true;
    }

    /** Reads and clears the request, so one answer is spent on exactly one screen. */
    private static boolean takeVanillaPause() {
        boolean asked = vanillaPauseAsked;
        vanillaPauseAsked = false;
        return asked;
    }

    private static KeyMapping key(String name, int code) {
        return new KeyMapping("key.fullmoon." + name, InputConstants.Type.KEYSYM, code, CATEGORY);
    }

    /** Whether an event is the map binding, so the map can close on the key that opened it. */
    public static boolean opensMap(KeyEvent event) {
        return bound(MAP, event);
    }

    private static boolean bound(KeyMapping mapping, KeyEvent event) {
        InputConstants.Key key = KeyMappingHelper.getBoundKeyOf(mapping);
        return key.getType() == InputConstants.Type.KEYSYM && key.getValue() == event.key();
    }

    /** The key a page is bound to, so a surface can name the binding that reaches it. */
    public static String pageKey(DevScreen.Page page) {
        for (Binding binding : BINDINGS) {
            if (binding.page() == page) {
                return KeyMappingHelper.getBoundKeyOf(binding.mapping()).getDisplayName().getString();
            }
        }
        // Unreachable while every page has a binding, which is what the loop above is checking.
        return "";
    }
}
