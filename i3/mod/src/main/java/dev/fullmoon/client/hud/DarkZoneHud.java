package dev.fullmoon.client.hud;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;
import dev.fullmoon.client.network.FullmoonChannel;
import dev.fullmoon.client.render.Painter;
import dev.fullmoon.client.text.Typeset;

import net.minecraft.client.Minecraft;
import net.minecraft.client.resources.language.I18n;

/**
 * 다크존: the strip that says the player is standing in a marked chunk.
 *
 * <p>{@code dark_zone} is three fields — a proto, a type and one boolean — and it is the smallest
 * message in the contract with the largest consequence. The zone guard allows PvP and denies block
 * breaking there, and the server tells a handshaken client by message instead of its action-bar
 * line: {@code DarkZonePresence} pushes the payload and returns when the bridge accepted it, so a
 * client that handshakes and then drops the message is a client whose player never learns that the
 * ground they are standing on is a PvP zone. That is worse than vanilla, and it is why this feed is
 * the first of the nine.
 *
 * <p>A strip rather than a card, because the mark is a state and not an event: it stays while the
 * player stays, clears on the {@code active:false} that the server sends when they leave, and never
 * takes the pointer or a key. It is a HUD element like every other readout, so the player can move
 * it and switch it off in the editor, and its default seat is the bottom centre above the hotbar,
 * the one slot no other chip and no card uses.
 */
public final class DarkZoneHud extends BaseHudElement {
    public static final String ID = "darkzone";
    static final int WIDTH = 208;
    static final int HEIGHT = 30;
    private static final int PAD = Tokens.Space.COZY;
    private static final int RULE = Tokens.Stroke.FOCUS;
    private static final float MARK = 3.0f;
    public DarkZoneHud() {
        // The offsets are token arithmetic on this line on purpose: launcher's hud-contract test
        // reads every element's constructor to prove the editor ships the layout the client builds.
        super("darkzone", "다크존", "Server", true, Anchor.BOTTOM_CENTER, 0,
            Tokens.Size.HOTBAR + Tokens.Space.LOOSE + Tokens.Size.CARD_H + Tokens.Space.COZY);
    }

    /** Whether the server says the player is in a mark right now. */
    static boolean marked() {
        return FullmoonChannel.darkZone();
    }

    @Override
    public int measureWidth(Minecraft client) {
        return marked() ? WIDTH : 0;
    }

    @Override
    public int measureWidth(Minecraft client, boolean isEditor) {
        return isEditor || marked() ? WIDTH : 0;
    }

    @Override
    public int measureHeight(Minecraft client) {
        if (client != null && client.screen instanceof HudEditorScreen) {
            return HEIGHT;
        }
        return marked() ? HEIGHT : 0;
    }

    @Override
    public void draw(Painter painter, Box bounds, Minecraft client, boolean isEditor) {
        if (bounds.empty() || (!isEditor && !marked())) {
            return;
        }
        painter.fill(bounds.x(), bounds.y(), bounds.w(), bounds.h(),
            Tokens.Radius.NONE, Tokens.Color.SURFACE_GLASS_HUD);
        painter.fill(bounds.x(), bounds.y(), RULE, bounds.h(), Tokens.Radius.NONE,
            Tokens.Color.STATUS_WARN);
        float cy = bounds.y() + bounds.h() / 2.0f;
        painter.dot(bounds.x() + MARK + PAD, cy - Tokens.Space.SNUG, MARK, Tokens.Color.STATUS_WARN);

        int x = bounds.x() + PAD + Math.round(MARK * 2) + Tokens.Space.BASE;
        int room = Math.max(0, bounds.right() - PAD - x);
        int titleY = bounds.y() + Tokens.Space.BASE;
        Typeset.draw(painter, Tokens.Type.ROW,
            Typeset.ellipsized(Tokens.Type.ROW, I18n.get("fullmoon.zone.title"), room), x, titleY,
            Tokens.Color.INK_PRIMARY);
        Typeset.draw(painter, Tokens.Type.BODY,
            Typeset.ellipsized(Tokens.Type.BODY, I18n.get("fullmoon.zone.rule"), room), x,
            titleY + Tokens.Type.ROW.leading(), Tokens.Color.INK_SECONDARY);
    }
}
