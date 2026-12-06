package dev.fullmoon.client.server;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;

import org.junit.jupiter.api.Test;

/** The 서버 pane's geometry: the hub's dialog, facts inside it, and the hint bar under it. */
final class ServerStatusLayoutTest {
    private static final Box DESIGN = new Box(0, 0, 640, 360);
    /** The shapes a player sees: the design, a truncated GUI, and a small window. */
    private static final List<Box> VIEWPORTS = List.of(
        DESIGN, new Box(0, 0, 640, 244), new Box(0, 0, 426, 240), new Box(0, 0, 320, 240));

    @Test
    void thePaneIsTheDialogsOwnSizeAtTheDesignSize() {
        ServerStatusLayout layout = ServerStatusLayout.fit(DESIGN, 4);

        assertEquals(new Box(64, 22, Tokens.Size.PANEL_W, Tokens.Size.PANEL_H), layout.panel());
        assertEquals(Tokens.Size.HEADER, layout.header().h());
        assertEquals(4, layout.rows().size());
        assertEquals(layout.panel().bottom() + ServerStatusLayout.HINT_GAP, layout.hintY());
        Box first = layout.rows().getFirst();
        assertEquals(layout.body().y(), first.y(), "the first fact starts at the body's top");
        assertEquals(layout.body().x(), first.x());
        assertEquals(layout.body().w(), first.w(), "a fact spans the body, captions and values alike");
        assertEquals(ServerStatusLayout.ROW_H, first.h());
    }

    @Test
    void everyFactSitsInsideTheBodyAndAboveTheNote() {
        for (Box viewport : VIEWPORTS) {
            ServerStatusLayout layout = ServerStatusLayout.fit(viewport, 4);
            String size = viewport.w() + "x" + viewport.h();
            for (Box row : layout.rows()) {
                assertTrue(row.y() >= layout.body().y(), "row above the body at " + size);
                assertTrue(row.bottom() <= layout.foot().y(), "row over the note at " + size);
                assertTrue(row.right() <= layout.panel().right(), "row past the pane at " + size);
            }
            for (int i = 1; i < layout.rows().size(); i++) {
                assertFalse(layout.rows().get(i - 1).overlaps(layout.rows().get(i)),
                    "facts touch at " + size);
            }
        }
    }

    @Test
    void thePaneStaysInsideASmallWindow() {
        for (Box viewport : VIEWPORTS) {
            ServerStatusLayout layout = ServerStatusLayout.fit(viewport, 4);
            assertTrue(layout.panel().x() >= viewport.x());
            assertTrue(layout.panel().right() <= viewport.right());
            assertTrue(layout.panel().y() >= viewport.y());
            assertTrue(layout.panel().bottom() <= viewport.bottom());
            assertTrue(layout.hintY() + Tokens.Size.HINT <= viewport.bottom(),
                "the hint bar is outside the window at " + viewport.w() + "x" + viewport.h());
        }
    }

    @Test
    void aPaneWithNoFactsStillHasSomewhereToPutThem() {
        ServerStatusLayout layout = ServerStatusLayout.fit(DESIGN, 0);

        assertEquals(List.of(), layout.rows());
        assertFalse(layout.body().empty());
        assertFalse(layout.foot().empty());
    }

    @Test
    void afactBlockTooBigForTheBodyIsClosedUpRatherThanDrawnPastIt() {
        ServerStatusLayout layout = ServerStatusLayout.fit(new Box(0, 0, 426, 240), 12);

        assertEquals(12, layout.rows().size());
        for (Box row : layout.rows()) {
            assertTrue(row.bottom() <= layout.foot().y(), "a squeezed fact still ends above the note");
        }
    }

    @Test
    void nonsenseIsRefusedRatherThanDrawn() {
        assertThrows(IllegalArgumentException.class,
            () -> ServerStatusLayout.fit(new Box(0, 0, 0, 360), 4));
        assertThrows(IllegalArgumentException.class,
            () -> ServerStatusLayout.fit(DESIGN, -1));
    }
}
