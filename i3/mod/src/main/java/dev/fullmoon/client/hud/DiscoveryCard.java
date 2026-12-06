package dev.fullmoon.client.hud;

import java.util.List;
import java.util.Optional;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.network.BridgeProtocol;
import dev.fullmoon.client.network.BridgeState;
import dev.fullmoon.client.network.FullmoonChannel;
import dev.fullmoon.client.render.Painter;
import dev.fullmoon.client.render.Rgb;
import dev.fullmoon.client.text.Typeset;

import net.minecraft.client.resources.language.I18n;

/**
 * 발견: the card for a photo zone the player has just found.
 *
 * <p>{@code discovery} is a money feed, not a decoration: the server has already written the find
 * to its album and paid the reward when the payload leaves, and for a handshaken client it replaces
 * the fallback it would otherwise show — {@code ExplorationRuntime} pushes the card and only falls
 * back to the "발견" title when the bridge refuses. A client that decodes the type and draws nothing
 * therefore costs its player the announcement of a paid, one-shot event.
 *
 * <p>Two things are deliberately not drawn. {@code reward} is ledger units and the frame carries no
 * display scale or unit name ({@code BRIDGE.md} in the server repository tells a client to convert
 * with figures it does not send), so the card says nothing about money rather than inventing a
 * figure. {@code title_granted} is a titles.yml id, so the card says a title was granted and never
 * names one.
 *
 * <p>A card on the top band, in the same stack as the notice and the warp receipt, fading in and out
 * and taking no input: the player is walking when it arrives, and nothing here may take the pointer,
 * pause the world or need dismissing.
 */
public final class DiscoveryCard {
    static final int WIDTH = Tokens.Size.CARD + Tokens.Space.BAY + Tokens.Space.BAY;
    private static final int PAD = Tokens.Space.COZY;
    private static final int RULE = Tokens.Stroke.FOCUS;
    private static final long LIFE = BridgeState.DISCOVERY_CARD_MILLIS;
    private static final int FADE = Tokens.Duration.BASE;
    /** Caption, heading, two body lines and the meta line, with the card's own padding. */
    static final int HEIGHT = Tokens.Space.COZY + Tokens.Type.BODY.leading()
        + Tokens.Space.TIGHT + Tokens.Type.TITLE.leading() + Tokens.Type.BODY.leading()
        + Tokens.Type.BODY.leading() + Tokens.Space.TIGHT + Tokens.Type.MICRO.leading()
        + Tokens.Space.COZY;
    private static final int LINE_MAX = 2;

    private DiscoveryCard() {}

    public static void draw(Painter painter, long now) {
        draw(painter, now, FullmoonChannel.discovery(now));
    }

    /**
     * The card for a find already known to be live. An empty optional draws nothing and touches no
     * graphics, so a world with no discovery costs nothing and cannot fail.
     */
    static void draw(Painter painter, long now, Optional<BridgeState.DiscoveryCard> card) {
        card.ifPresent(live -> draw(painter, live, now));
    }

    private static void draw(Painter painter, BridgeState.DiscoveryCard card, long now) {
        float alpha = opacity(now - card.receivedAt());
        if (alpha <= 0.0f) {
            return;
        }
        int width = Math.min(WIDTH, painter.width() - Tokens.Space.SECTION * 2);
        if (width <= 0) {
            return;
        }
        BridgeProtocol.Discovery found = card.discovery();
        int x = (painter.width() - width) / 2;
        int y = top(FullmoonChannel.notice(now).isPresent(), receiptLive(now));
        int tier = difficultyColour(found.difficulty());

        float was = painter.opacity();
        painter.opacity(was * alpha);
        painter.fill(x, y, width, HEIGHT, Tokens.Radius.SM,
            Rgb.alpha(Tokens.Color.SURFACE_VOID, 0.92f));
        painter.border(x, y, width, HEIGHT, Tokens.Radius.SM,
            Tokens.Stroke.HAIR, Tokens.Color.LINE_HAIRLINE);
        painter.fill(x, y, RULE, HEIGHT, Tokens.Radius.NONE, tier);

        int textX = x + PAD;
        int room = width - PAD * 2;
        int row = y + Tokens.Space.COZY;
        Typeset.draw(painter, Tokens.Type.BODY, I18n.get("fullmoon.discovery.label"),
            textX, row, Tokens.Color.ACCENT);
        String tierKey = difficultyKey(found.difficulty());
        if (!tierKey.isEmpty()) {
            Typeset.drawRight(painter, Tokens.Type.MICRO, I18n.get(tierKey), textX + room, row,
                Tokens.Color.INK_TERTIARY);
        }
        row += Tokens.Type.BODY.leading() + Tokens.Space.TIGHT;
        Typeset.draw(painter, Tokens.Type.TITLE,
            Typeset.ellipsized(Tokens.Type.TITLE, found.title(), room), textX, row,
            Tokens.Color.INK_PRIMARY);
        row += Tokens.Type.TITLE.leading();
        List<String> lines = Typeset.lines(Tokens.Type.BODY, found.line(), room, LINE_MAX);
        for (String line : lines) {
            Typeset.draw(painter, Tokens.Type.BODY, line, textX, row, Tokens.Color.INK_SECONDARY);
            row += Tokens.Type.BODY.leading();
        }
        row = y + HEIGHT - Tokens.Space.COZY - Tokens.Type.MICRO.leading();
        meta(painter, found, textX, row, room);
        painter.opacity(was);
    }

    /** The last line: who found it first, whether the day's cap cut the payout, and any title. */
    private static void meta(Painter painter, BridgeProtocol.Discovery found, int x, int y, int room) {
        StringBuilder text = new StringBuilder();
        Optional<String> finder = found.firstDiscoverer();
        if (finder.isPresent()) {
            text.append(I18n.get("fullmoon.discovery.first", finder.orElseThrow()));
        }
        if (found.capped()) {
            text.append(text.isEmpty() ? "" : " · ").append(I18n.get("fullmoon.discovery.capped"));
        }
        if (found.titleGranted().isPresent()) {
            text.append(text.isEmpty() ? "" : " · ").append(I18n.get("fullmoon.discovery.title_granted"));
        }
        if (text.isEmpty()) {
            return;
        }
        Typeset.draw(painter, Tokens.Type.MICRO,
            Typeset.ellipsized(Tokens.Type.MICRO, text.toString(), room), x, y,
            Tokens.Color.INK_TERTIARY);
    }

    /** Where the card sits: under the notice, then under the warp receipt when one is showing. */
    static int top(boolean noticeLive, boolean outcomeLive) {
        int y = Tokens.Space.LOOSE;
        if (noticeLive) {
            y += ServerNoticeOverlay.HEIGHT + Tokens.Space.COZY;
        }
        if (outcomeLive) {
            y += Tokens.Size.CARD_H + Tokens.Space.COZY;
        }
        return y;
    }

    private static boolean receiptLive(long now) {
        return WarpOutcomeCard
            .receipt(FullmoonChannel.warpOutcome(now), FullmoonChannel.waypoints())
            .isPresent();
    }

    /** The card's envelope: in over a base duration, whole, then out over the last of its life. */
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
     * The tier's own words, or nothing. The server sends a key (`normal`, `hard`, or a tier a later
     * build invents) and the client has copy for the ones it knows; an unknown tier draws no chip
     * rather than an English word in a Korean card.
     */
    static String difficultyKey(String difficulty) {
        return switch (difficulty) {
            case "normal" -> "fullmoon.discovery.difficulty.normal";
            case "hard" -> "fullmoon.discovery.difficulty.hard";
            default -> "";
        };
    }

    private static int difficultyColour(String difficulty) {
        return "hard".equals(difficulty) ? Tokens.Color.STATUS_DANGER : Tokens.Color.ACCENT;
    }
}
