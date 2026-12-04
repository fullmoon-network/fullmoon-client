package dev.fullmoon.client.pause;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.List;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;

import org.junit.jupiter.api.Test;

/** The in-game menu's geometry: the hub's pane, and seven rows that stay inside it at any size. */
final class PauseLayoutTest {
    private static final Box DESIGN = new Box(0, 0, 640, 360);

    @Test
    void thePaneAndItsRowsAtTheDesignSize() {
        PauseLayout layout = PauseLayout.fit(DESIGN, 7);
        assertEquals(new Box(64, 22, 512, 316), layout.panel(), "the hub's and the menus' own pane");
        assertEquals(new Box(64, 22, 512, 28), layout.header());
        assertEquals(new Box(76, 74, 488, 252), layout.area(), "inset, under the header");
        assertEquals(new Box(76, 90, 488, 28), layout.rows().getFirst());
        assertEquals(new Box(76, 282, 488, 28), layout.rows().getLast());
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
    void aTallerViewportCentresThePaneAndKeepsItsRows() {
        PauseLayout layout = PauseLayout.fit(new Box(0, 0, 960, 540), 7);
        assertEquals(new Box(224, 112, 512, 316), layout.panel());
        assertEquals(new Box(236, 180, 488, 28), layout.rows().getFirst());
        assertEquals(112 + 316 + 8, layout.hintY());
    }

    @Test
    void aShortViewportSpendsTheGapBeforeItShortensTheRows() {
        PauseLayout layout = PauseLayout.fit(new Box(0, 0, 320, 240), 7);
        List<Box> rows = layout.rows();
        assertEquals(new Box(24, 22, 272, 196), layout.panel());
        assertEquals(18, rows.getFirst().h(), "seven rows closed up to fit");
        assertEquals(rows.getFirst().bottom(), rows.get(1).y(), "the gap is what went first");
        assertTrue(rows.getLast().bottom() <= layout.area().bottom(), "the last row stays in the pane");
        assertTrue(layout.hintY() + Tokens.Size.HINT <= 240,
            "the hint bar stays in the window");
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
    void aViewportSmallerThanTheChromeStillPlacesEveryRowSomewhere() {
        // A window shorter than the header, the inset and the hint bar: the rows are squeezed to
        // one px and the block starts at the top of what is left rather than above it.
        PauseLayout layout = PauseLayout.fit(new Box(0, 0, 100, 60), 7);
        assertEquals(7, layout.rows().size());
        for (Box row : layout.rows()) {
            assertEquals(1, row.h());
            assertTrue(row.y() >= layout.area().y(), "rows start inside the area");
        }
    }
}
