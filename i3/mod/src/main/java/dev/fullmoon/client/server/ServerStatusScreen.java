package dev.fullmoon.client.server;

import java.util.ArrayList;
import java.util.List;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;
import dev.fullmoon.client.network.BridgeProtocol;
import dev.fullmoon.client.network.BridgeState;
import dev.fullmoon.client.network.FullmoonChannel;
import dev.fullmoon.client.render.Fade;
import dev.fullmoon.client.render.Painter;
import dev.fullmoon.client.render.Rgb;
import dev.fullmoon.client.sound.UiSounds;
import dev.fullmoon.client.text.Typeset;
import dev.fullmoon.client.ui.Glass;
import dev.fullmoon.client.ui.IconButton;
import dev.fullmoon.client.ui.SurfaceScreen;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.GuiGraphicsExtractor;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.input.KeyEvent;
import net.minecraft.client.resources.language.I18n;
import net.minecraft.network.chat.Component;

/**
 * 서버: the handshake's own result, on the pane a player opens when the chest came back.
 *
 * <p>A player who has never seen this client before cannot tell a server that speaks
 * {@code fullmoon:v1} from one that does not: both draw a game, and the difference only shows when
 * a menu opens as glass here and as a chest there. So the two feeds that answer that question get
 * the surface they never had — {@code welcome} (which protocol answered, and how many routes came
 * with it) and {@code hud_sync} (the tick rate and tick time, while the server still sends them,
 * with the age of the last figure beside them).
 *
 * <p>Nothing here is a client opinion. The link line reads the session mode the channel holds, the
 * route count is the snapshot's length, and the tick figures are dropped the moment
 * {@link BridgeState#liveMetrics} stops calling them live, so a dead backend cannot be drawn as a
 * live one. There is no retry button: the protocol has no renegotiation, and a client that offered
 * one would be inventing a message. The way out is Esc, the ✕ in the header, or the row that
 * opened it.
 */
public final class ServerStatusScreen extends SurfaceScreen {
    private static final float SCRIM = 0.62f;
    private static final int RISE = Tokens.Space.COZY;
    private static final float DOT = 2.5f;
    /** Caption line, then the value under it. */
    private static final int LINE = Tokens.Type.STRONG.leading() + Tokens.Space.TIGHT;

    private final IconButton closeButton;
    private final Fade fade = Fade.opening();
    private ServerStatusLayout layout;
    private boolean keyboard;

    public ServerStatusScreen(Screen parent) {
        super(parent, Component.literal(tr("title")));
        closeButton = surface.add(new IconButton(IconButton.Glyph.CLOSE, "", this::onClose));
        surface.focus().point(closeButton);
        UiSounds.play(UiSounds.Cue.OPEN);
    }

    @Override
    protected void init() {
        layout = ServerStatusLayout.fit(new Box(0, 0, width, height), rows(status()).size());
        Box header = layout.header();
        closeButton.place(new Box(
            header.right() - Tokens.Space.LOOSE - IconButton.SIZE + Tokens.Space.BASE,
            header.y() + (header.h() - IconButton.SIZE) / 2, IconButton.SIZE, IconButton.SIZE));
    }

    @Override
    public void onClose() {
        if (fade.closing()) {
            return;
        }
        UiSounds.play(UiSounds.Cue.CLOSE);
        fade.close();
        if (fade.gone()) {
            Minecraft.getInstance().setScreen(parent);
        }
    }

    @Override
    public void tick() {
        if (fade.gone()) {
            Minecraft.getInstance().setScreen(parent);
        }
    }

    @Override
    public boolean keyPressed(KeyEvent event) {
        keyboard = true;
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
        ServerStatus status = status();
        Glass.panel(painter, layout.panel());
        header(painter);
        facts(painter, status);
        foot(painter, status);
        surface.draw(painter);
        gfx.pose().popMatrix();
        hints(painter);
    }

    private void header(Painter painter) {
        Box header = layout.header();
        int x = header.x() + Tokens.Space.LOOSE;
        int right = closeButton.bounds().x() - Tokens.Space.COZY;
        int capW = Glass.keycapWidth("Esc");
        Glass.keycap(painter, right - capW, header.y() + (header.h() - Tokens.Size.KEYCAP) / 2, "Esc");
        right -= capW + Tokens.Space.COZY;
        int titleY = Typeset.centred(Tokens.Type.TITLE, header.y(), header.h());
        x += Typeset.draw(painter, Tokens.Type.TITLE, tr("title"), x, titleY,
            Tokens.Color.INK_PRIMARY) + Tokens.Space.COZY;
        Typeset.draw(painter, Tokens.Type.BODY,
            Typeset.ellipsized(Tokens.Type.BODY, tr("subtitle"), Math.max(0, right - x)), x,
            Typeset.centred(Tokens.Type.BODY, header.y(), header.h()), Tokens.Color.INK_TERTIARY);
        Glass.hair(painter, header.x() + Tokens.Space.LOOSE, header.bottom() - 1,
            header.w() - Tokens.Space.LOOSE * 2);
    }

    /** One fact per box: its caption in micro ink, its value under it, and a dot where one is earned. */
    private void facts(Painter painter, ServerStatus status) {
        List<Row> rows = rows(status);
        List<Box> boxes = layout.rows();
        for (int index = 0; index < Math.min(rows.size(), boxes.size()); index++) {
            Row row = rows.get(index);
            Box box = boxes.get(index);
            if (box.empty()) {
                continue;
            }
            Typeset.draw(painter, Tokens.Type.STRONG, tr(row.caption()), box.x(), box.y(),
                Tokens.Color.INK_TERTIARY);
            int valueY = box.y() + LINE;
            int x = box.x();
            if (row.dot() != 0) {
                painter.dot(x + DOT, valueY + Typeset.capHeight(Tokens.Type.ROW) / 2.0f, DOT, row.dot());
                x += Tokens.Space.LOOSE;
            }
            Typeset.draw(painter, Tokens.Type.ROW,
                Typeset.ellipsized(Tokens.Type.ROW, row.value(), Math.max(0, box.right() - x)),
                x, valueY, row.ink());
        }
    }

    private void foot(Painter painter, ServerStatus status) {
        Box foot = layout.foot();
        if (foot.empty()) {
            return;
        }
        Typeset.draw(painter, Tokens.Type.BODY,
            Typeset.ellipsized(Tokens.Type.BODY, footNote(status), foot.w()), foot.x(), foot.y(),
            Tokens.Color.INK_TERTIARY);
    }

    private void hints(Painter painter) {
        List<Glass.Hint> hints = new ArrayList<>();
        hints.add(new Glass.Hint("Esc", tr("hint.close")));
        Glass.hints(painter, layout.panel().midX(), layout.hintY(), hints, keyboard);
    }

    /** The pane's four facts, read fresh every frame: a server that goes quiet changes them. */
    private static List<Row> rows(ServerStatus status) {
        int link = switch (status.mode()) {
            case ACTIVE -> Tokens.Color.STATUS_LIVE;
            case WAITING, FALLBACK -> Tokens.Color.STATUS_WARN;
            case INCOMPATIBLE -> Tokens.Color.STATUS_DANGER;
            case DISCONNECTED -> Tokens.Color.STATUS_IDLE;
        };
        List<Row> rows = new ArrayList<>(4);
        // stateKey() is already a full key: it goes to I18n directly, never through tr(),
        // which prefixes "fullmoon.server." to whatever it is given.
        rows.add(new Row("row.link", I18n.get(status.stateKey()), link, link));
        rows.add(new Row("row.protocol", protocol(status), Tokens.Color.INK_PRIMARY, 0));
        rows.add(new Row("row.routes",
            tr("routes.value", Integer.toString(status.waypoints())), Tokens.Color.INK_PRIMARY, 0));
        rows.add(new Row("row.tick", tick(status), Tokens.Color.INK_PRIMARY, 0));
        return rows;
    }

    private static ServerStatus status() {
        return ServerStatus.of(FullmoonChannel.state(), System.currentTimeMillis());
    }

    private static String protocol(ServerStatus status) {
        return switch (status.mode()) {
            case DISCONNECTED, WAITING -> tr("protocol.waiting");
            default -> tr("protocol.value", Integer.toString(status.protocol()),
                Integer.toString(BridgeProtocol.VERSION));
        };
    }

    private static String tick(ServerStatus status) {
        ServerStatus.Figures figures = status.figures().orElse(null);
        if (figures == null) {
            return tr(status.bridges() ? "tick.none" : "tick.unknown");
        }
        long seconds = figures.ageMillis() / 1_000;
        String age = seconds == 0 ? tr("age.now") : tr("age.seconds", Long.toString(seconds));
        return tr("tick.value", Long.toString(figures.tps()), Long.toString(figures.millis()), age);
    }

    private static String footNote(ServerStatus status) {
        return switch (status.mode()) {
            case ACTIVE -> tr("foot.active");
            case FALLBACK -> tr("foot.fallback");
            case INCOMPATIBLE -> tr("foot.incompatible");
            case DISCONNECTED, WAITING -> tr("foot.waiting");
        };
    }

    private static String tr(String key, Object... args) {
        return I18n.get("fullmoon.server." + key, args);
    }

    /** A caption key and the value under it, already resolved. */
    private record Row(String caption, String value, int ink, int dot) {}
}
