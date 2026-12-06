package dev.fullmoon.client.pause;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;

import org.junit.jupiter.api.Test;

/** The in-game menu's geometry: the hub's pane, and rows that stay inside it at every size. */
final class PauseLayoutTest {
    private static final Box DESIGN = new Box(0, 0, 640, 360);

    /**
     * The rows the menu can show: eight where the server offers no routes and the row set has
     * neither statistics nor LAN, eleven with all three. The server pane's row is always there.
     */
    private static final List<Integer> COUNTS = List.of(8, 11);

    /** The shapes a player sees: the design, the truncated GUI, the auto-scaled 720p, a small window. */
    private static final List<Box> VIEWPORTS = List.of(
        DESIGN, new Box(0, 0, 640, 244), new Box(0, 0, 640, 243), new Box(0, 0, 426, 240),
        new Box(0, 0, 320, 240));

    private static String size(int count, Box viewport) {
        return count + " rows at " + viewport.w() + "x" + viewport.h();
    }

    @Test
    void thePaneAndItsRowsAtTheDesignSize() {
        PauseLayout layout = PauseLayout.fit(DESIGN, 7);
        assertEquals(new Box(64, 22, 512, 316), layout.panel(), "the hub's and the menus' own pane");
        assertEquals(new Box(64, 22, 512, 28), layout.header());
        assertEquals(new Box(64, 74, 512, 252), layout.area(), "full-bleed to the pane, under the header");
        assertEquals(new Box(64, 90, 512, 28), layout.rows().getFirst());
        assertEquals(new Box(64, 282, 512, 28), layout.rows().getLast());
        assertEquals(346, layout.hintY(), "the hint bar hangs under the pane");
    }

    @Test
    void theRowsAreOneCentredBlockThatNeverOverlaps() {
        PauseLayout layout = PauseLayout.fit(DESIGN, 6);
        List<Box> rows = layout.rows();
        assertEquals(6, rows.size());
        int block = rows.getLast().bottom() - rows.getFirst().y();
        assertEquals(layout.area().midY(), rows.getFirst().y() + block / 2, "centred in the area");
        for (int i = 1; i < rows.size(); i++) {
            assertFalse(rows.get(i - 1).overlaps(rows.get(i)), "row " + i + " must not touch the one above");
            assertEquals(rows.getFirst().h(), rows.get(i).h(), "one height for every row");
        }
    }

    @Test
    void theRowsAreAsWideAsThePaneSoTheBarStandsOnItsEdge() {
        for (int count : COUNTS) {
            PauseLayout layout = PauseLayout.fit(DESIGN, count);
            for (Box row : layout.rows()) {
                assertEquals(layout.panel().x(), row.x(), "a row starts on the pane's edge");
                assertEquals(layout.panel().right(), row.right(), "and ends on the other one");
            }
        }
    }

    @Test
    void aTallerViewportCentresThePaneAndKeepsItsRows() {
        PauseLayout layout = PauseLayout.fit(new Box(0, 0, 960, 540), 7);
        assertEquals(new Box(224, 112, 512, 316), layout.panel());
        assertEquals(new Box(224, 180, 512, 28), layout.rows().getFirst());
        assertEquals(112 + 316 + 8, layout.hintY());
    }

    @Test
    void everyRowStaysInsideThePaneAtEverySizeTheGameDraws() {
        for (int count : COUNTS) {
            for (Box viewport : VIEWPORTS) {
                PauseLayout layout = PauseLayout.fit(viewport, count);
                String which = size(count, viewport);
                assertTrue(layout.header().bottom() <= layout.panel().bottom(), "header in the pane: " + which);
                assertTrue(layout.rows().getFirst().y() >= layout.area().y(), "rows start in the area: " + which);
                assertTrue(layout.rows().getLast().bottom() <= layout.area().bottom(),
                    "last row bottom " + layout.rows().getLast().bottom() + " over the pane's "
                        + layout.area().bottom() + ": " + which);
                assertTrue(layout.hintY() + Tokens.Size.HINT <= viewport.bottom(),
                    "hint bar in the window: " + which);
            }
        }
    }

    @Test
    void aShrinkingWindowNeverMakesARowTaller() {
        // The shape the review caught: 244 gave 16-pixel rows with gaps and 243 gave 19 without.
        // A row height is a monotone function of the height the window has left, or the menu grows
        // as the window shrinks.
        for (int count : COUNTS) {
            int previous = Integer.MAX_VALUE;
            for (int height : new int[] {360, 300, 244, 243, 240, 200}) {
                int rowH = PauseLayout.fit(new Box(0, 0, 640, height), count).rows().getFirst().h();
                assertTrue(rowH <= previous,
                    count + " rows at height " + height + ": " + rowH + " after " + previous);
                previous = rowH;
            }
        }
    }

    @Test
    void onePixelShorterSpendsTheGapInsteadOfGrowingTheRows() {
        PauseLayout tall = PauseLayout.fit(new Box(0, 0, 640, 244), 7);
        PauseLayout shorter = PauseLayout.fit(new Box(0, 0, 640, 243), 7);
        assertEquals(16, tall.rows().getFirst().h(), "244: the rows are the short ones, and keep their gap");
        assertEquals(tall.rows().getFirst().bottom() + Tokens.Space.SNUG, tall.rows().get(1).y(),
            "244: the gap is still there");
        assertEquals(16, shorter.rows().getFirst().h(), "243: not a pixel taller for being shorter");
        assertEquals(shorter.rows().getFirst().bottom(), shorter.rows().get(1).y(),
            "243: the gap is what went");
        assertTrue(shorter.rows().getLast().bottom() <= shorter.area().bottom(), "and the block still fits");
    }

    @Test
    void theAutoScaledSevenTwentyShapeHoldsItsRows() {
        // 1280x720 at the GUI scale the game picks itself is 426x240: ten rows in a 512 x 316 pane
        // that has shrunk to 378 x 196, and the last one is still above the pane's foot.
        PauseLayout layout = PauseLayout.fit(new Box(0, 0, 426, 240), 10);
        assertEquals(new Box(24, 22, 378, 196), layout.panel());
        assertEquals(layout.panel().midX(), layout.rows().getFirst().midX(), "rows centred in the pane");
        assertTrue(layout.rows().getLast().bottom() <= layout.panel().bottom(), "last row in the pane");
    }

    @Test
    void aMenuWithNoRowsIsStillAPane() {
        PauseLayout layout = PauseLayout.fit(DESIGN, 0);
        assertEquals(List.of(), layout.rows());
        assertEquals(new Box(64, 22, 512, 316), layout.panel());
    }

    @Test
    void aSingleRowIsNotStretched() {
        PauseLayout layout = PauseLayout.fit(DESIGN, 1);
        assertEquals(28, layout.rows().getFirst().h(), "one row is a row, not the whole body");
        assertEquals(layout.area().midY(), layout.rows().getFirst().midY());
    }

    @Test
    void aViewportWithNoRoomIsRefused() {
        assertThrows(IllegalArgumentException.class, () -> PauseLayout.fit(new Box(0, 0, 0, 360), 7));
        assertThrows(IllegalArgumentException.class, () -> PauseLayout.fit(new Box(0, 0, 360, 0), 7));
        assertThrows(IllegalArgumentException.class, () -> PauseLayout.fit(DESIGN, -1));
    }

    @Test
    void aViewportSmallerThanTheChromeKeepsItsRowsInTheWindow() {
        // A window shorter than the header, the inset and the hint bar: the area under the header
        // is empty, so the rows are squeezed to one pixel each and clamped inside the window. They
        // used to be laid at the empty area's top, twenty-one pixels below the window's foot, where
        // no pointer can reach them.
        for (int count : COUNTS) {
            PauseLayout layout = PauseLayout.fit(new Box(0, 0, 100, 60), count);
            assertEquals(count, layout.rows().size());
            for (Box row : layout.rows()) {
                assertEquals(1, row.h());
                assertTrue(row.bottom() <= 60, "row " + row + " inside the window: "
                    + size(count, new Box(0, 0, 100, 60)));
            }
        }
    }
}
