package dev.fullmoon.client.hud;

import java.util.List;
import java.util.Objects;
import java.util.Optional;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.map.MapScreen;
import dev.fullmoon.client.network.BridgeProtocol;
import dev.fullmoon.client.network.BridgeState;
import dev.fullmoon.client.network.FullmoonChannel;
import dev.fullmoon.client.render.Painter;
import dev.fullmoon.client.render.Rgb;
import dev.fullmoon.client.text.Typeset;
import dev.fullmoon.client.warp.WarpRoutes;
import dev.fullmoon.client.warp.WarpScreen;

import net.minecraft.client.Minecraft;
import net.minecraft.client.gui.screens.Screen;
import net.minecraft.client.resources.language.I18n;

/**
 * Why a warp did not happen, when the screen that asked for it is no longer open.
 *
 * <p>{@code tp_result} is the server's answer to {@code tp_request}, and the reason it carries is
 * the one thing a player needs: a cooldown, a permission, the wrong world, a destination the server
 * has not loaded. The client decodes it, translates it, and drew it in the route screen's status
 * line — and nowhere else. The route screen is exactly what the player closes after asking to be
 * moved, so the commonest path through the feature is: press 이동, press Esc, and never learn that
 * the server refused. A refusal is not cosmetic: the cooldown is still running.
 *
 * <p>So the refusal gets a card of its own, on every surface, at the top of the screen in the
 * notice band and stacked under the notice card while one is showing. It is deliberately a card
 * and not a dialog: it never takes the pointer, never pauses the world, and fades out on its own
 * after the window {@link BridgeState#liveWarpOutcome} calls live, so Esc keeps doing what it did
 * before and the player is never trapped in a message about a message. A successful warp gets no
 * card: the server moves the player, chat says so, and the route screen keeps its own line, so
 * repeating it here would be the client celebrating a teleport the player already took.
 *
 * <p>Nothing is inferred: only the reason the server sent (or the local send failure and timeout
 * the channel records itself) is shown, and a reason the client does not know is presented as the
 * server's own refusal rather than guessed at.
 */
public final class WarpOutcomeCard {
    private static final int WIDTH = Tokens.Size.CARD;
    private static final int HEIGHT = Tokens.Size.CARD_H;
    private static final int PAD_X = Tokens.Space.COZY + Tokens.Space.TIGHT;
    private static final int PAD_Y = Tokens.Space.BASE;
    private static final int RULE = Tokens.Stroke.FOCUS;
    private static final long LIFE = BridgeState.WARP_OUTCOME_MILLIS;
    private static final int FADE = Tokens.Duration.BASE;

    private WarpOutcomeCard() {}

    public static void draw(Painter painter, long now) {
        Minecraft client = Minecraft.getInstance();
        draw(painter, now, client.screen, FullmoonChannel.warpOutcome(now),
            FullmoonChannel.waypoints());
    }

    /**
     * The card for one answer. An empty optional, or a screen that already shows the answer, draws
     * nothing and touches no graphics — the empty state costs nothing and cannot throw.
     */
    static void draw(Painter painter, long now, Screen screen,
            Optional<BridgeState.WarpOutcome> outcome,
            List<BridgeProtocol.Waypoint> waypoints) {
        if (covered(screen)) {
            return;
        }
        Receipt receipt = receipt(outcome, waypoints).orElse(null);
        if (receipt == null) {
            return;
        }
        float alpha = opacity(now - receipt.receivedAt());
        if (alpha <= 0.0f) {
            return;
        }
        int width = Math.min(WIDTH, painter.width() - Tokens.Space.SECTION * 2);
        if (width <= 0) {
            return;
        }
        int x = (painter.width() - width) / 2;
        int y = band(now);
        int tone = tone(receipt.reasonKey());

        float was = painter.opacity();
        painter.opacity(was * alpha);
        painter.fill(x, y, width, HEIGHT, Tokens.Radius.SM,
            Rgb.alpha(Tokens.Color.SURFACE_VOID, 0.90f));
        painter.border(x, y, width, HEIGHT, Tokens.Radius.SM,
            Tokens.Stroke.HAIR, Tokens.Color.LINE_HAIRLINE);
        painter.fill(x, y, RULE, HEIGHT, Tokens.Radius.NONE, tone);

        int textX = x + Tokens.Space.LOOSE;
        int textWidth = width - Tokens.Space.SECTION;
        Typeset.draw(painter, Tokens.Type.STRONG,
            Typeset.fittingPrefix(Tokens.Type.STRONG, I18n.get("fullmoon.warp.receipt.denied"),
                textWidth),
            textX, y + PAD_Y, tone);
        Typeset.draw(painter, Tokens.Type.BODY,
            Typeset.fittingPrefix(Tokens.Type.BODY, detail(receipt), textWidth),
            textX, y + PAD_Y + Tokens.Type.STRONG.leading() + Tokens.Space.TIGHT,
            Tokens.Color.INK_SECONDARY);
        painter.opacity(was);
    }

    /**
     * Whether the screen on display already says this. The route book and the map both draw the
     * outcome in their own status line, and a card over them would be the same sentence twice.
     */
    static boolean covered(Screen screen) {
        return screen instanceof WarpScreen || screen instanceof MapScreen;
    }

    /** The card's band: the notice card's own, and under it while a notice is showing. */
    static int band(long now) {
        return Tokens.Space.LOOSE + (FullmoonChannel.notice(now).isPresent()
            ? ServerNoticeOverlay.HEIGHT + Tokens.Space.COZY : 0);
    }

    /**
     * What to say about one answer: a refusal only, the destination as the snapshot names it, and
     * the reason's own key. A destination that has since left the snapshot keeps the id the player
     * asked for, because an id is the truth and an invented name is not.
     */
    static Optional<Receipt> receipt(Optional<BridgeState.WarpOutcome> outcome,
            List<BridgeProtocol.Waypoint> waypoints) {
        Objects.requireNonNull(outcome, "outcome");
        Objects.requireNonNull(waypoints, "waypoints");
        return outcome.filter(value -> !value.ok()).map(value -> new Receipt(
            destination(value.id(), waypoints),
            WarpRoutes.reasonKey(value.reason()),
            value.receivedAt()));
    }

    static String destination(String id, List<BridgeProtocol.Waypoint> waypoints) {
        for (BridgeProtocol.Waypoint waypoint : waypoints) {
            if (waypoint.id().equals(id)) {
                return waypoint.name();
            }
        }
        return id;
    }

    /**
     * How solid the card is: in over a base duration, whole for the middle of the outcome's life,
     * out over the last of it. The same envelope as the notice card, so two server cards on one
     * screen move together.
     */
    static float opacity(long age) {
        if (age < 0 || age >= LIFE) {
            return 0.0f;
        }
        if (age < FADE) {
            return age / (float) FADE;
        }
        long left = LIFE - age;
        if (left < FADE) {
            return Math.clamp(left / (float) FADE, 0.0f, 1.0f);
        }
        return 1.0f;
    }

    /**
     * The rule colour. A cooldown, a timeout and a send that never left are waits — warn amber; a
     * refusal of permission, world or destination is a door that is shut — the red the route
     * screen already uses for it.
     */
    static int tone(String reasonKey) {
        return switch (reasonKey) {
            case "cooldown", "timeout", "client_send" -> Tokens.Color.STATUS_WARN;
            default -> Tokens.Color.STATUS_DANGER;
        };
    }

    private static String detail(Receipt receipt) {
        return I18n.get("fullmoon.warp.receipt.detail", receipt.destination(),
            I18n.get("fullmoon.warp.reason." + receipt.reasonKey()));
    }

    /** One refused warp, ready to draw: the destination as the snapshot names it and the reason's key. */
    record Receipt(String destination, String reasonKey, long receivedAt) {}
}
