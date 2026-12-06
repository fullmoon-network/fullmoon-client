package dev.fullmoon.client.hud;

import java.util.Optional;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.network.BridgeProtocol;
import dev.fullmoon.client.network.BridgeState;
import dev.fullmoon.client.network.FullmoonChannel;
import dev.fullmoon.client.render.Painter;
import dev.fullmoon.client.render.Rgb;
import dev.fullmoon.client.text.Typeset;

/**
 * The server's notice: a card across the top of whatever the player is looking at.
 *
 * <p>{@code notice} is the one feed the server uses to say something <em>now</em> — a purchase that
 * went through, a maintenance window, a rule — and it lives for the duration the server chose, one
 * to ten seconds. It used to be drawn from the HUD layer only, which the game skips whenever a
 * screen is open, so a player standing in the chest, in this client's own menu, or on the map lost
 * the message outright and the client never queued it. That is the defect the casino card already
 * had fixed for its own feed; this card is drawn from the same screen hook now, and it is the
 * reason it exists rather than the notice being copied into chat.
 *
 * <p>It fades in and out over the design's base duration instead of appearing for a frame, because
 * a message that pops in over a menu reads as a rendering fault. Severity is a rule down its left
 * edge and nothing else: the words are the server's, and the client has no opinion about them.
 */
public final class ServerNoticeOverlay {
    static final int WIDTH = 300;
    /** Also the band the warp receipt stacks under, so two cards never land on each other. */
    static final int HEIGHT = 44;
    private static final int RULE = Tokens.Stroke.FOCUS;

    private ServerNoticeOverlay() {}

    public static void draw(Painter painter, long now) {
        draw(painter, now, FullmoonChannel.notice(now));
    }

    /**
     * The card for a notice already known to be live. An empty optional draws nothing and touches no
     * graphics, so a surface with no server message costs nothing and cannot fail.
     */
    static void draw(Painter painter, long now, Optional<BridgeState.ActiveNotice> notice) {
        notice.ifPresent(live -> draw(painter, live, now));
    }

    private static void draw(Painter painter, BridgeState.ActiveNotice notice, long now) {
        int width = Math.min(WIDTH, painter.width() - Tokens.Space.SECTION * 2);
        if (width <= 0) {
            return;
        }
        int duration = (int) Math.max(0, Math.min(Integer.MAX_VALUE,
            notice.expiresAt() - notice.receivedAt()));
        float alpha = opacity(Math.max(0, now - notice.receivedAt()), duration);
        if (alpha <= 0.0f) {
            return;
        }
        int x = (painter.width() - width) / 2;
        int y = Tokens.Space.LOOSE;
        int rule = severityColor(notice.severity());

        float was = painter.opacity();
        painter.opacity(was * alpha);
        painter.fill(x, y, width, HEIGHT, Tokens.Radius.SM,
            Rgb.alpha(Tokens.Color.SURFACE_VOID, 0.90f));
        painter.border(x, y, width, HEIGHT, Tokens.Radius.SM,
            Tokens.Stroke.HAIR, Tokens.Color.LINE_HAIRLINE);
        painter.fill(x, y, RULE, HEIGHT, Tokens.Radius.NONE, rule);

        int textX = x + Tokens.Space.LOOSE;
        int textWidth = width - Tokens.Space.SECTION;
        String title = Typeset.fittingPrefix(Tokens.Type.STRONG, notice.title(), textWidth);
        String body = Typeset.fittingPrefix(Tokens.Type.BODY, notice.body(), textWidth);
        Typeset.draw(painter, Tokens.Type.STRONG, title,
            textX, y + Tokens.Space.COZY, Tokens.Color.INK_PRIMARY);
        Typeset.draw(painter, Tokens.Type.BODY, body,
            textX, y + Tokens.Space.SECTION, Tokens.Color.INK_SECONDARY);
        painter.opacity(was);
    }

    /**
     * How solid the card is at {@code age}: in over the base duration, whole for the middle of the
     * notice's own life, out over the last of it. A notice shorter than two base durations never
     * reaches full ink, which is the honest reading of a message the server gave half a second.
     */
    static float opacity(long age, int durationMillis) {
        int fade = Tokens.Duration.BASE;
        if (age < 0 || age >= durationMillis) {
            return 0.0f;
        }
        if (age < fade) {
            return age / (float) fade;
        }
        long left = durationMillis - age;
        if (left < fade) {
            return Math.clamp(left / (float) fade, 0.0f, 1.0f);
        }
        return 1.0f;
    }

    static int severityColor(BridgeProtocol.Severity severity) {
        return switch (severity) {
            case INFO -> Tokens.Color.ACCENT;
            case SUCCESS -> Tokens.Color.STATUS_LIVE;
            case WARNING -> Tokens.Color.STATUS_WARN;
            case ERROR -> Tokens.Color.STATUS_DANGER;
        };
    }
}
