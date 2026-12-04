package dev.fullmoon.client.ui;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;
import dev.fullmoon.client.render.Painter;
import dev.fullmoon.client.text.Typeset;

import net.minecraft.client.Minecraft;
import net.minecraft.client.multiplayer.ServerData;
import net.minecraft.client.resources.language.I18n;

/**
 * The header every Fullmoon surface wears: its name on the left with the figure that belongs
 * beside it, and on the right where the client is — a dot that burns while a world is loaded —
 * then Esc and the way out.
 *
 * <p>It is one drawing rather than a copy per screen, so a pane narrower than the design shortens
 * the right-hand line once, here, and every surface keeps its header whole instead of one of them
 * running the line into the surface's name. The dot follows the world, not the server: a
 * single-player world is loaded, so it burns there too, and the line says which world it is.
 */
public final class Header {
    /** The dot's radius: the smallest mark the glass draws that still reads as a light. */
    private static final float DOT = 2.0f;
    private static final int DOT_GAP = Tokens.Space.SNUG + 1;

    private Header() {}

    /** Where the client is, in the words the header has room for, and whether the dot burns. */
    public record Where(String text, boolean live) {}

    /**
     * Where the client is: the server it is on with its address when the pane is the design's own
     * width, only that it is connected when the pane is narrower, the world it is in when there is
     * no server, and that there is nothing when no world is loaded at all.
     */
    public static Where where(int panelWidth) {
        Minecraft client = Minecraft.getInstance();
        ServerData server = client.getCurrentServer();
        if (server != null) {
            return new Where(panelWidth < Tokens.Size.PANEL_W
                ? I18n.get("fullmoon.settings.server.live")
                : I18n.get("fullmoon.settings.server.connected", server.ip), true);
        }
        if (client.level != null) {
            return new Where(I18n.get("fullmoon.settings.server.local"), true);
        }
        return new Where(I18n.get("fullmoon.settings.server.disconnected"), false);
    }

    /**
     * Draws the header into {@code header}: {@code title} in display ink, {@code beside} after it
     * (a page's count, or nothing), the right-hand end laid out from the close button's left edge,
     * and the hairline under the whole of it.
     */
    public static void draw(Painter painter, Box header, IconButton close, String title, String beside) {
        int x = header.x() + Tokens.Space.LOOSE;
        int titleY = Typeset.centred(Tokens.Type.TITLE, header.y(), header.h());
        int bodyY = Typeset.centred(Tokens.Type.BODY, header.y(), header.h());
        x += Typeset.draw(painter, Tokens.Type.TITLE, title, x, titleY,
            Tokens.Color.INK_PRIMARY) + Tokens.Space.COZY;
        if (!beside.isEmpty()) {
            Typeset.draw(painter, Tokens.Type.BODY, beside, x, bodyY, Tokens.Color.INK_TERTIARY);
        }

        int right = close.bounds().x() - Tokens.Space.COZY;
        right -= Glass.keycapWidth("Esc");
        Glass.keycap(painter, right, header.y() + (header.h() - Tokens.Size.KEYCAP) / 2, "Esc");
        right -= Tokens.Space.LOOSE;
        Where where = where(header.w());
        int whereW = Typeset.width(Tokens.Type.BODY, where.text());
        Typeset.draw(painter, Tokens.Type.BODY, where.text(), right - whereW, bodyY,
            Tokens.Color.INK_TERTIARY);
        painter.dot(right - whereW - DOT_GAP - DOT, header.midY(), DOT,
            where.live() ? Tokens.Color.STATUS_LIVE : Tokens.Color.STATUS_IDLE);
        Glass.hair(painter, header.x(), header.bottom() - 1, header.w());
    }
}
