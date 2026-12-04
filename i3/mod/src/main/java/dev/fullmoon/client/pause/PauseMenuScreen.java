package dev.fullmoon.client.pause;

import java.util.ArrayList;
import java.util.List;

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
import dev.fullmoon.client.sound.UiSounds;
import dev.fullmoon.client.text.Typeset;
import dev.fullmoon.client.ui.Chord;
import dev.fullmoon.client.ui.Glass;
import dev.fullmoon.client.ui.IconButton;
import dev.fullmoon.client.ui.ListRow;
import dev.fullmoon.client.ui.SurfaceScreen;
import dev.fullmoon.client.warp.WarpScreen;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.gui.screens.options.OptionsScreen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.multiplayer.ClientLevel;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.resources.language.I18n;
import net.minecraft.network.chat.Component;

import com.mojang.blaze3d.platform.InputConstants;

/**
 * The in-game menu: what Esc opens instead of the game's own pause screen. It is the same pane of
 * glass every other surface is, with the same header, rows and hint bar — the way back to the
 * world first, then the client's own surfaces at one remove, and the way out last.
 *
 * <p>The rows are the client's own routes, not a copy of the vanilla menu: the hub's pages, the
 * HUD editor, the map and the route book are the conveniences this client is for, and they belong
 * on the screen a player opens without thinking. Two things are deliberately still the game's: the
 * full options tree is one row away, because the client owns a handful of settings and should not
 * pretend to own render distance, resource packs and the rest; and the row that leaves the world
 * is the game's own disconnect, so a single-player save happens where it always did.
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
    private static final float DOT = 2.5f;
    private static final int DOT_GAP = Tokens.Space.SNUG + 1;

    private final List<ListRow> rows = new ArrayList<>();
    private final IconButton closeButton;
    private final Fade fade = Fade.opening();

    private PauseLayout layout;
    private int cursor;
    private boolean keyboard;

    public PauseMenuScreen() {
        super(Component.literal(Brand.text("fullmoon.pause.title")));
        Minecraft client = Minecraft.getInstance();
        add(I18n.get("fullmoon.pause.resume"), this::resume);
        add(Brand.text("fullmoon.title.fullmoon_settings"), () -> open(new SettingsScreen(this)));
        add(I18n.get("fullmoon.hud.editor.title"), () -> open(new HudEditorScreen(this)));
        add(I18n.get("fullmoon.pause.map"), () -> open(new MapScreen(this)));
        if (!FullmoonChannel.waypoints().isEmpty()) {
            add(I18n.get("fullmoon.warp.title"), () -> open(new WarpScreen(this)));
        }
        add(I18n.get("fullmoon.title.options"), () -> open(new OptionsScreen(this, client.options, false)));
        add(I18n.get(client.isLocalServer() ? "fullmoon.pause.quit.save" : "fullmoon.pause.quit"),
            () -> client.disconnectFromWorld(ClientLevel.DEFAULT_QUIT_MESSAGE));
        this.closeButton = surface.add(new IconButton(IconButton.Glyph.CLOSE, "", this::onClose));
        point(0);
        UiSounds.play(UiSounds.Cue.OPEN);
    }

    /** It stands where the game's own pause screen stands, so a single-player world holds still. */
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
        header(painter);
        surface.draw(painter);
        gfx.pose().popMatrix();
        Glass.hints(painter, layout.panel().midX(), layout.hintY(), hints(), keyboard);
    }

    private List<Glass.Hint> hints() {
        return List.of(new Glass.Hint("↑↓", I18n.get("fullmoon.menu.hint.move")),
            new Glass.Hint("Enter", I18n.get("fullmoon.menu.hint.select")),
            new Glass.Hint("Esc", I18n.get("fullmoon.pause.hint.resume")));
    }

    /** The menu's name on the left, where the player is on the right, then Esc and ✕. */
    private void header(Painter painter) {
        Box header = layout.header();
        int x = header.x() + Tokens.Space.LOOSE;
        int bodyY = Typeset.centred(Tokens.Type.BODY, header.y(), header.h());
        Typeset.draw(painter, Tokens.Type.TITLE, Brand.text("fullmoon.pause.title"), x,
            Typeset.centred(Tokens.Type.TITLE, header.y(), header.h()), Tokens.Color.INK_PRIMARY);

        int right = closeButton.bounds().x() - Tokens.Space.COZY;
        right -= Glass.keycapWidth("Esc");
        Glass.keycap(painter, right, header.y() + (header.h() - Tokens.Size.KEYCAP) / 2, "Esc");
        right -= Tokens.Space.LOOSE;
        String where = where();
        int whereW = Typeset.width(Tokens.Type.BODY, where);
        Typeset.draw(painter, Tokens.Type.BODY, where, right - whereW, bodyY, Tokens.Color.INK_TERTIARY);
        painter.dot(right - whereW - DOT_GAP - DOT, header.midY(), DOT,
            connected() ? Tokens.Color.STATUS_LIVE : Tokens.Color.STATUS_IDLE);
        Glass.hair(painter, header.x(), header.bottom() - 1, header.w());
    }

    private static boolean connected() {
        Minecraft client = Minecraft.getInstance();
        return client.level != null && client.getCurrentServer() != null;
    }

    /** The server the player is on, or the single-player world they are in. */
    private static String where() {
        Minecraft client = Minecraft.getInstance();
        ServerData server = client.getCurrentServer();
        if (server != null) {
            return I18n.get("fullmoon.settings.server.connected", server.ip);
        }
        return client.level == null ? "" : I18n.get("fullmoon.pause.local");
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
