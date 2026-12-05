package dev.fullmoon.client.menu;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.util.List;

import dev.fullmoon.client.network.MenuProtocol;

import org.junit.jupiter.api.Test;

/**
 * The rule that decides what a snapshot does to the screen already drawn: the same menu is a
 * redraw, an older revision of it is a replay, and another menu is a new screen.
 */
final class ServerMenuRevisionTest {

    @Test
    void aNewerRevisionOfTheSameMenuIsAdoptedInPlace() {
        assertEquals(ServerMenuRevision.Decision.REFRESH,
            ServerMenuRevision.decide(open("casino", 5), "casino", 4));
    }

    @Test
    void anEqualRevisionIsTheServersOwnNoBumpRedraw() {
        assertEquals(ServerMenuRevision.Decision.REFRESH,
            ServerMenuRevision.decide(open("casino", 4), "casino", 4),
            "a frame that only moved must not be refused: its clicks still name 4");
    }

    @Test
    void anOlderRevisionIsStaleAndNeverReachesTheScreen() {
        assertEquals(ServerMenuRevision.Decision.STALE,
            ServerMenuRevision.decide(open("casino", 3), "casino", 4),
            "adopting it would put the next click on a revision the server moved past");
        assertEquals(ServerMenuRevision.Decision.STALE,
            ServerMenuRevision.decide(open("casino", 0), "casino", 1));
    }

    @Test
    void anotherMenuOpenedOverThisOneReplacesItWhateverTheRevision() {
        assertEquals(ServerMenuRevision.Decision.REPLACE,
            ServerMenuRevision.decide(open("shop", 9), "casino", 4),
            "a different id is a new screen, not a redraw, even at a lower revision");
    }

    @Test
    void aBadSnapshotIsProgrammerErrorNotAScreenDecision() {
        assertThrows(NullPointerException.class,
            () -> ServerMenuRevision.decide(null, "casino", 1));
        assertThrows(NullPointerException.class,
            () -> ServerMenuRevision.decide(open("casino", 1), null, 1));
    }

    private static MenuProtocol.Open open(String id, long revision) {
        return new MenuProtocol.Open(1, id, revision, "카지노", 6, List.of(), MenuProtocol.Layout.GRID);
    }
}
