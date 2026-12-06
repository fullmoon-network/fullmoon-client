package dev.fullmoon.client.pause;

import java.util.ArrayList;
import java.util.List;

import dev.fullmoon.client.FullmoonClient;
import dev.fullmoon.client.brand.Brand;
import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.hud.HudEditorScreen;
import dev.fullmoon.client.layout.Box;
import dev.fullmoon.client.map.MapScreen;
import dev.fullmoon.client.network.FullmoonChannel;
import dev.fullmoon.client.render.Fade;
import dev.fullmoon.client.render.Painter;
import dev.fullmoon.client.render.Rgb;
import dev.fullmoon.client.settings.SettingsScreen;
import dev.fullmoon.client.server.ServerStatusScreen;
import dev.fullmoon.client.sound.UiSounds;
import dev.fullmoon.client.ui.Chord;
import dev.fullmoon.client.ui.Glass;
import dev.fullmoon.client.ui.Header;
import dev.fullmoon.client.ui.IconButton;
import dev.fullmoon.client.ui.ListRow;
import dev.fullmoon.client.ui.SurfaceScreen;
import dev.fullmoon.client.warp.WarpScreen;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.PauseScreen;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.ShareToLanScreen;
import net.minecraft.client.gui.screens.achievement.StatsScreen;
import net.minecraft.client.gui.screens.options.OptionsScreen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.resources.language.I18n;
import net.minecraft.network.chat.Component;

import com.mojang.blaze3d.platform.InputConstants;

/**
 * The in-game menu: what Esc opens instead of the game's own pause screen. It is the same pane of
 * glass every other surface is, with the same header, rows and hint bar — the way back to the
 * world first, then the client's own surfaces at one remove, then the game's own menu for the
 * things this client does not own, and the way out last.
 *
 * <p>The rows are the client's own routes, not a copy of the vanilla menu: the hub's pages, the
 * HUD editor, the map and the route book are the conveniences this client is for, and they belong
 * on the screen a player opens without thinking. What is deliberately still the game's: statistics
 * and options are one row away, because the client owns a handful of settings and should not
 * pretend to own render distance, resource packs, the advancement tree and the rest; a
 * single-player world gets the game's LAN row while it is not yet published; and the row that
 * leaves the world is the game's own disconnect, draft bug report and all, so a single-player save
 * happens where it always did.
 *
 * <p>게임 메뉴 opens the game's own pause screen itself, once, for the things only it carries: the
 * advancement tree, the feedback and bug-report buttons, and the dialogs a server sends to a
 * paused player. It is a door into the game, not a second in-game menu, so it asks the swap that
 * stands in for Esc to stand aside for the one screen it built.
 *
 * <p>Nothing here is server data. The menu is the client's alone, so it is drawn without a bridge,
 * on any server, exactly as it is on a server that speaks {@code fullmoon:v1}; the one row that
 * needs the server — 항로, whose destinations arrive in the handshake's welcome — is only offered
 * when there are destinations to draw.
 *
 * <p>Keyboard: ↑↓ walk the rows, Enter fires one, Esc is the way back to the world, and the rows
 * are the surface's own Tab stops, so the usual traversal still works. The pointer lifts a row
 * without moving the cursor and a click moves it there and fires it, the same bargain as every
 * other list in this client.
 */
public final class PauseMenuScreen extends SurfaceScreen {
    private static final float SCRIM = 0.62f;
    private static final int RISE = Tokens.Space.COZY;

    private final List<ListRow> rows = new ArrayList<>();
    private final IconButton closeButton;
    private final Fade fade = Fade.opening();

    private PauseLayout layout;
    private int cursor;
    private boolean keyboard;

    public PauseMenuScreen() {
        this(true);
    }

    /**
     * @param asked whether the player asked for this menu. The game builds a pause screen of its
     *     own when the window loses focus; the player comes back to the same screen, but silent,
     *     because no one was there to open it and a menu should not announce itself to an empty
     *     room.
     */
    public PauseMenuScreen(boolean asked) {
        super(null, Component.literal(Brand.text("fullmoon.pause.title")));
        Minecraft client = Minecraft.getInstance();
        add(I18n.get("fullmoon.pause.resume"), this::resume);
        add(Brand.text("fullmoon.title.fullmoon_settings"), () -> open(new SettingsScreen(this)));
        add(I18n.get("fullmoon.hud.editor.title"), () -> open(new HudEditorScreen(this)));
        add(I18n.get("fullmoon.pause.map"), () -> open(new MapScreen(this)));
        if (!FullmoonChannel.waypoints().isEmpty()) {
            add(I18n.get("fullmoon.warp.title"), () -> open(new WarpScreen(this)));
        }
        add(I18n.get("fullmoon.pause.server"), () -> open(new ServerStatusScreen(this)));
        if (client.player != null) {
            add(I18n.get("gui.stats"), () -> open(new StatsScreen(this, client.player.getStats())));
        }
        if (lanAllowed(client)) {
            add(I18n.get("menu.shareToLan"), () -> open(new ShareToLanScreen(this)));
        }
        add(I18n.get("menu.game"), this::gameMenu);
        add(I18n.get("fullmoon.title.options"), () -> open(new OptionsScreen(this, client.options, true)));
        add(I18n.get(client.isLocalServer() ? "fullmoon.pause.quit.save" : "fullmoon.pause.quit"),
            () -> quit(client));
        this.closeButton = surface.add(new IconButton(IconButton.Glyph.CLOSE, "", this::onClose));
        point(0);
        if (asked) {
            UiSounds.play(UiSounds.Cue.OPEN);
        }
    }

    /**
     * The base rule follows the parent and this menu's parent is the world, so it answers for
     * itself: it stands where the game's own pause screen stands, and a single-player world holds
     * still behind it.
     */
    @Override
    public boolean isPauseScreen() {
        return true;
    }

    @Override
    public void onClose() {
        if (fade.closing()) {
            return;
        }
        UiSounds.play(UiSounds.Cue.CLOSE);
        resume();
    }

    /**
     * The way back to the world, without a sound of its own: Esc and ✕ name it with the close cue,
     * and the row that does the same thing is already answering the confirm cue the row plays.
     */
    private void resume() {
        if (fade.closing()) {
            return;
        }
        fade.close();
        if (fade.gone()) {
            Minecraft.getInstance().setScreen(null);
        }
    }

    /** The game's own pause screen, once: the swap that answers Esc is told to stand aside. */
    private void gameMenu() {
        FullmoonClient.askForVanillaPause();
        open(new PauseScreen(true));
    }

    /**
     * The way out of the world, in the order the game leaves it: an unsent bug report is put to
     * the player first, and the disconnect happens from that answer. Leaving without the wrapper
     * drops the report, which is why the game's own pause screen does not simply disconnect.
     */
    private void quit(Minecraft client) {
        client.getReportingContext().draftReportHandled(client, this,
            () -> client.disconnectFromWorld(ClientLevel.DEFAULT_QUIT_MESSAGE), true);
    }

    /** The game's own test for the LAN row: this client's own world, not yet published to it. */
    private static boolean lanAllowed(Minecraft client) {
        return client.hasSingleplayerServer() && !client.getSingleplayerServer().isPublished();
    }

    @Override
    protected void init() {
        layout = PauseLayout.fit(new Box(0, 0, width, height), rows.size());
        for (int i = 0; i < rows.size(); i++) {
            rows.get(i).place(layout.rows().get(i));
        }
        Box header = layout.header();
        closeButton.place(new Box(header.right() - Tokens.Space.LOOSE - IconButton.SIZE + Tokens.Space.BASE,
            header.y() + (header.h() - IconButton.SIZE) / 2, IconButton.SIZE, IconButton.SIZE));
    }

    @Override
    public void tick() {
        if (fade.gone()) {
            Minecraft.getInstance().setScreen(null);
        }
    }

    @Override
    public boolean keyPressed(KeyEvent event) {
        if (fade.closing()) {
            return true;
        }
        keyboard = true;
        Chord chord = Chord.from(event);
        if (chord.is(InputConstants.KEY_UP) || chord.is(InputConstants.KEY_DOWN)) {
            move(chord.is(InputConstants.KEY_UP) ? -1 : 1);
            return true;
        }
        return super.keyPressed(event);
    }

    @Override
    public void mouseMoved(double mouseX, double mouseY) {
        keyboard = false;
        super.mouseMoved(mouseX, mouseY);
    }

    @Override
    public void extractBackground(GuiGraphicsExtractor gfx, int mouseX, int mouseY, float partialTick) {
        Painter painter = new Painter(gfx);
        painter.blurredStratum();
        painter.fill(0, 0, painter.width(), painter.height(),
            Rgb.alpha(Tokens.Color.SURFACE_VOID, SCRIM * fade.appearance()));
    }

    @Override
    public void extractRenderState(GuiGraphicsExtractor gfx, int mouseX, int mouseY, float partialTick) {
        if (!fade.closing()) {
            surface.hover(mouseX, mouseY);
        }
        Painter painter = new Painter(gfx);
        float t = fade.appearance();
        painter.opacity(t);
        gfx.pose().pushMatrix();
        gfx.pose().translate(0.0f, (1.0f - t) * RISE);
        Glass.panel(painter, layout.panel());
        Header.draw(painter, layout.header(), closeButton, Brand.text("fullmoon.pause.title"), "");
        surface.draw(painter);
        gfx.pose().popMatrix();
        Glass.hints(painter, layout.panel().midX(), layout.hintY(), hints(), keyboard);
    }

    private List<Glass.Hint> hints() {
        return List.of(new Glass.Hint("↑↓", I18n.get("fullmoon.menu.hint.move")),
            new Glass.Hint("Enter", I18n.get("fullmoon.menu.hint.select")),
            new Glass.Hint("Esc", I18n.get("fullmoon.pause.hint.resume")));
    }

    /**
     * Adds one row. The callback names the row it is on before it runs, so a click and the ring
     * agree about which row the keyboard is on when the next screen opens over this one.
     */
    private void add(String label, Runnable action) {
        int index = rows.size();
        rows.add(surface.add(new ListRow(label, "", () -> {
            point(index);
            UiSounds.play(UiSounds.Cue.CONFIRM);
            action.run();
        })));
    }

    /** Moves the cursor {@code step} rows, wrapping, and says so in the menu's own voice. */
    private void move(int step) {
        if (rows.isEmpty() || step == 0) {
            return;
        }
        point(Math.floorMod(cursor + step, rows.size()));
        UiSounds.play(UiSounds.Cue.FOCUS);
    }

    /** Puts the cursor on one row: the gold bar and wash follow it, and so does the keyboard. */
    private void point(int index) {
        if (rows.isEmpty()) {
            return;
        }
        cursor = Math.clamp(index, 0, rows.size() - 1);
        for (int i = 0; i < rows.size(); i++) {
            rows.get(i).selected(i == cursor);
        }
        surface.focus().point(rows.get(cursor));
    }

    private static void open(Screen screen) {
        Minecraft.getInstance().setScreen(screen);
    }
}
