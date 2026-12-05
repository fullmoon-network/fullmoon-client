package dev.fullmoon.client.menu;

import java.util.Objects;

import dev.fullmoon.client.network.MenuProtocol;

/**
 * What a {@code menu_open} means to the screen that is already up.
 *
 * <p>The server answers a click with a fresh snapshot, and an animated menu pushes one every other
 * tick, so most snapshots are the screen that is already drawn at a newer revision. Two cases have
 * to be told apart from those, and both were mistakes once:
 *
 * <ul>
 *   <li>a snapshot <em>older</em> than the one drawn is a replay or a reorder, not news. Adopting
 *       it puts the player's next click on a revision the server has moved past, and the refusal
 *       is logged at a level the player never sees;
 *   <li>a snapshot naming a <em>different</em> menu opened over this one is a new screen that must
 *       remember its way back, not a redraw of this one.
 * </ul>
 *
 * <p>Kept as a pure decision so the rule is held by a test rather than by a live game: the screen
 * itself cannot be built without a client, and this is the part of it that decides.
 */
public final class ServerMenuRevision {

    /** What the channel does with a snapshot given the screen that is up. */
    public enum Decision {
        /** Older than the drawn one: drop it, and keep drawing what the player is clicking. */
        STALE,
        /** The same menu at the same or a newer revision: adopt it in place. */
        REFRESH,
        /** A different menu over the open one: open it, remembering the way back. */
        REPLACE
    }

    private ServerMenuRevision() {}

    /**
     * The decision for {@code next} while the screen named {@code drawnId} at {@code
     * drawnRevision} is up. A screen of the same id is never {@link Decision#REPLACE}, and an
     * equal revision is a refresh: the server's own no-bump redraw, which it sends for a frame
     * that only moved.
     */
    public static Decision decide(MenuProtocol.Open next, String drawnId, long drawnRevision) {
        Objects.requireNonNull(next, "next");
        Objects.requireNonNull(drawnId, "drawnId");
        if (!drawnId.equals(next.id())) {
            return Decision.REPLACE;
        }
        return next.revision() < drawnRevision ? Decision.STALE : Decision.REFRESH;
    }
}
