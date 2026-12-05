package dev.fullmoon.client.menu;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;
import dev.fullmoon.client.menu.ServerMenuLayout.Density;
import dev.fullmoon.client.menu.ServerMenuLayout.Mode;
import dev.fullmoon.client.network.MenuProtocol;

import org.junit.jupiter.api.Test;

/**
 * The menu's geometry at the design size and away from it. The numbers at 640×360 are the
 * concept mockup's, which is what the in-game capture is compared against pixel for pixel.
 */
final class ServerMenuLayoutTest {
    private static final Box DESIGN = new Box(0, 0, 640, 360);

    @Test
    void theModeFollowsHowManyThingsThereAreToChoose() {
        assertEquals(Mode.LIST, ServerMenuLayout.modeFor(0));
        assertEquals(Mode.LIST, ServerMenuLayout.modeFor(6));
        assertEquals(Mode.LIST, ServerMenuLayout.modeFor(8));
        assertEquals(Mode.COLUMNS, ServerMenuLayout.modeFor(9));
        assertEquals(Mode.COLUMNS, ServerMenuLayout.modeFor(14));
        assertEquals(Mode.COLUMNS, ServerMenuLayout.modeFor(18));
        assertEquals(Mode.GRID, ServerMenuLayout.modeFor(19));
    }

    @Test
    void theWiresListLayoutIsOneSlotPerRowHoweverManyThereAre() {
        assertEquals(Mode.LIST, ServerMenuLayout.modeFor(30, MenuProtocol.Layout.LIST));
        assertEquals(Mode.GRID, ServerMenuLayout.modeFor(30, MenuProtocol.Layout.GRID),
            "a grid stays the client's own presentation of the board");

        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 30, true, MenuProtocol.Layout.LIST);
        assertEquals(Mode.LIST, layout.mode());
        assertEquals(1, layout.columns());
        List<Integer> slots = List.of(10, 19, 28, 37);
        List<GridCursor.Cell> cells = layout.cells(slots);
        assertEquals(new GridCursor.Cell(0, 0), cells.get(0), "slot order, one per row");
        assertEquals(new GridCursor.Cell(0, 3), cells.get(3));
        Box row = layout.item(cells.get(1));
        assertEquals(layout.list().x(), row.x());
        assertEquals(layout.list().w(), row.w(), "a row spans the list");
        assertEquals(layout.list().y() + layout.listInset() + layout.pitch(), row.y());
        assertTrue(layout.maxScroll(layout.cells(Collections.nCopies(54, 1))) > 0,
            "a full chest scrolls rather than clipping");
    }

    @Test
    void theWiresBoardLayoutKeepsTheChestColumnsWhateverTheCountIs() {
        assertEquals(Mode.GRID, ServerMenuLayout.modeFor(6, MenuProtocol.Layout.BOARD),
            "a slot machine's reels sit in one row, not one per row");

        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 6, true, MenuProtocol.Layout.BOARD);
        assertEquals(9, layout.columns(), "the board is nine columns");
        // The reels and the button are four neighbouring cells, so on a nine-column board
        // they share one row: the spin happens in view instead of past the visible rows.
        List<Integer> slots = List.of(37, 38, 39, 40);
        List<GridCursor.Cell> cells = layout.cells(slots);
        assertEquals(cells.get(0).row(), cells.get(3).row(), "the reels and the button share a row");
        assertEquals(cells.get(0).column() + 1, cells.get(1).column());
        assertEquals(cells.get(0).column() + 3, cells.get(3).column());
    }

    @Test
    void theMockupsPanelAtTheDesignSize() {
        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 6, true, Density.MOCK);
        assertEquals(new Box(64, 30, 512, 300), layout.panel());
        assertEquals(28, layout.header().h());
        assertEquals(312, layout.list().w(), "the list column");
        assertEquals(64 + 316, layout.divider(), "the hairline between list and detail, at 316 in the panel");
        assertEquals(64 + 324, layout.detail().x(), "the detail column starts at 324 in the panel");
        assertEquals(176, layout.detail().w());
        assertEquals(30 + 36, layout.detail().y());
        assertEquals(300 - 40, layout.facts().y() - 30, "the facts strip is the last 40");
        assertEquals(338, layout.hintY(), "the hint bar sits 8 under the panel");
        assertEquals(36, layout.pitch());
    }

    @Test
    void theShippedDensityIsTallerAndStillFitsSixGamesWithoutScrolling() {
        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 6, true, Density.SHIPPED);
        assertEquals(512, layout.panel().w());
        assertEquals(Tokens.Size.PANEL_H, layout.panel().h());
        assertTrue(layout.pitch() > Density.MOCK.row(), "rows are taller than the mockup's");
        List<GridCursor.Cell> cells = layout.cells(List.of(19, 20, 21, 22, 23, 24));
        assertEquals(0, layout.maxScroll(cells), "the casino's six games are all in view");
        assertTrue(layout.hintY() + Tokens.Size.HINT <= DESIGN.bottom(), "the hint bar stays on screen");
        assertEquals((DESIGN.h() - Tokens.Size.PANEL_H) / 2, layout.panel().y(), "centred alone");
    }

    @Test
    void columnsSplitThePanelInTwoWithAStripUnderThem() {
        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 14, true, Density.MOCK);
        assertEquals(Mode.COLUMNS, layout.mode());
        assertEquals(2, layout.columns());
        assertEquals(-1, layout.divider());
        assertEquals(layout.panel().w(), layout.list().w());
        assertEquals(30 + 208, layout.detail().y(), "the strip starts at 208 in the panel");
        assertEquals(92, layout.detail().h());
        List<Integer> slots = List.of(10, 11, 12, 13, 14, 15, 16, 19, 20, 21, 22, 23, 24, 25);
        List<GridCursor.Cell> cells = layout.cells(slots);
        assertEquals(new GridCursor.Cell(1, 0), cells.get(1));
        assertEquals(new GridCursor.Cell(0, 6), cells.get(12));
        Box seventh = layout.item(cells.get(12));
        assertEquals(layout.list().x(), seventh.x());
        assertEquals(256, seventh.w());
        assertEquals(24, seventh.h());
        // This menu has read-only cells, so the list stops a facts band above the strip and
        // fourteen rows no longer all fit: the band costs a row, which is the trade the layout
        // makes and the reason the strip is the focused choice's figures rather than the menu's.
        assertFalse(layout.facts().empty());
        assertEquals(layout.facts().bottom(), layout.detail().y() + 0, "the band sits on the strip");
        assertTrue(layout.maxScroll(cells) > 0, "the band costs the list a row, so it scrolls");
    }

    @Test
    void columnsKeepTheirFactsAboveTheStrip() {
        // Eleven choices is the columns mode, and a shop's daily limit is a cell with no click.
        // The strip draws the focused choice's figures; the facts are the menu's own read-outs,
        // and both have to be on screen at once.
        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 11, true);
        assertEquals(Mode.COLUMNS, layout.mode());
        assertFalse(layout.facts().empty(), "a columns menu with read-only cells keeps a band");
        assertEquals(Tokens.Size.FACTS, layout.facts().h());
        assertEquals(layout.panel().x(), layout.facts().x());
        assertEquals(layout.panel().w(), layout.facts().w());
        assertTrue(layout.facts().bottom() <= layout.detail().y(), "the band sits above the strip");
        assertEquals(layout.facts().y(), layout.list().bottom(), "the list stops above the band");

        ServerMenuLayout without = ServerMenuLayout.fit(DESIGN, 11, false);
        assertTrue(without.facts().empty(), "no read-only cells, no band: the list keeps the row");
        assertEquals(without.list().bottom(), without.detail().y(),
            "the list still reaches the strip when there is nothing to draw");
    }

    @Test
    void theGridKeepsTheServersNineColumns() {
        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 20, false, Density.SHIPPED);
        assertEquals(Mode.GRID, layout.mode());
        assertEquals(9, layout.columns());
        List<GridCursor.Cell> cells = layout.cells(List.of(10, 11, 19));
        assertEquals(new GridCursor.Cell(1, 1), cells.get(0));
        assertEquals(new GridCursor.Cell(1, 2), cells.get(2));
        Box a = layout.item(cells.get(0));
        Box b = layout.item(cells.get(1));
        assertEquals(Tokens.Size.CELL, a.w());
        assertEquals(a.x() + Tokens.Size.CELL + Tokens.Size.CELL_GAP, b.x());
        assertTrue(a.x() >= layout.list().x());
        assertTrue(layout.gridLeft() + 9 * layout.pitch() - Tokens.Size.CELL_GAP <= layout.list().right());
        assertTrue(layout.detail().x() > layout.list().right());
    }

    @Test
    void aGridWithNothingToReadKeepsTheGeometryItAlwaysHad() {
        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 20, false, Density.SHIPPED);
        assertTrue(layout.facts().empty(), "no facts, no band: the grid reaches the panel's foot");
        assertEquals(layout.panel().bottom(), layout.list().bottom());
        assertEquals(layout.panel().bottom() - Tokens.Space.LOOSE, layout.detail().bottom());
    }

    @Test
    void aGridWithReadOnlyCellsDrawsThemAlongTheFoot() {
        // The shop: a catalogue past eighteen entries, plus the daily limit the chest draws in a
        // frame slot. That cell has no click, so the nine columns cannot hold it — the foot does.
        ServerMenuLayout withFacts = ServerMenuLayout.fit(DESIGN, 20, true, Density.SHIPPED);
        assertFalse(withFacts.facts().empty(), "the read-only cell is drawn somewhere");
        assertEquals(Tokens.Size.FACTS, withFacts.facts().h());
        assertEquals(withFacts.panel().bottom(), withFacts.facts().bottom(), "the panel's last band");
        assertEquals(withFacts.facts().x(), withFacts.panel().x());
        assertEquals(withFacts.facts().w(), withFacts.panel().w());
        assertEquals(withFacts.facts().y(), withFacts.list().bottom(), "the grid stops above it");
        assertTrue(withFacts.detail().bottom() < withFacts.facts().y(), "the detail column too");

        ServerMenuLayout without = ServerMenuLayout.fit(DESIGN, 20, false, Density.SHIPPED);
        assertEquals(Tokens.Size.FACTS, without.list().h() - withFacts.list().h(),
            "the band is the only thing that moved");
    }

    @Test
    void fiftyFourCellsStayOnTheBoardAboveTheFacts() {
        // A full six-row chest: the widest shape any menu can send (the trade window is one).
        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 54, true, Density.SHIPPED);
        assertEquals(Mode.GRID, layout.mode());
        List<Integer> slots = new ArrayList<>();
        for (int slot = 0; slot < 54; slot++) {
            slots.add(slot);
        }
        List<GridCursor.Cell> cells = layout.cells(slots);
        assertEquals(54, cells.size());
        assertEquals(new GridCursor.Cell(8, 0), cells.get(8), "nine columns, first row");
        assertEquals(new GridCursor.Cell(8, 5), cells.get(53), "and the sixth is the last row");
        for (GridCursor.Cell cell : cells) {
            Box box = layout.item(cell);
            assertTrue(box.x() >= layout.list().x(), "no cell left of the grid: " + cell);
            assertTrue(box.right() <= layout.list().right(), "no cell past it: " + cell);
        }
        Box last = layout.item(cells.get(53));
        assertTrue(last.bottom() < layout.facts().y(), "the sixth row clears the band");
        assertTrue(layout.maxScroll(cells) >= 0);
        assertTrue(layout.detail().x() > layout.list().right(), "the detail column is still beside it");
        assertTrue(layout.facts().y() >= layout.list().bottom(), "and the band is under both");
    }

    @Test
    void aViewportTooShortForTheBandDropsItInsteadOfSqueezingTheGrid() {
        Box cramped = new Box(0, 0, 320, 100);
        ServerMenuLayout layout = ServerMenuLayout.fit(cramped, 20, true, Density.SHIPPED);
        assertTrue(layout.facts().empty(), "no room for a foot, so the grid keeps the height");
        assertTrue(layout.list().bottom() <= layout.panel().bottom());
        assertTrue(layout.list().h() > 0);
    }

    @Test
    void aDensityWithNoFootNeverAsksForOne() {
        Density flat = new Density(Tokens.Size.ROW, Tokens.Size.ROW_ONE, Tokens.Size.PANEL_H, 0);
        ServerMenuLayout layout = ServerMenuLayout.fit(DESIGN, 20, true, flat, Mode.GRID);
        assertTrue(layout.facts().empty());
        assertEquals(layout.panel().bottom(), layout.list().bottom());
    }

    @Test
    void theEntryPointsTheScreenCallsAndTheirGuards() {
        // The three-argument fit is what the screen asks for when it has no opinion to pass on:
        // the mode comes from the count and the density from the process it runs in.
        ServerMenuLayout shipped = ServerMenuLayout.fit(DESIGN, 6, false);
        assertEquals(Mode.LIST, shipped.mode());
        assertEquals(Density.SHIPPED, shipped.density());
        assertEquals(shipped.panel().bottom(), shipped.list().bottom(),
            "a list with no facts keeps its full height");
        assertThrows(IllegalArgumentException.class,
            () -> ServerMenuLayout.fit(new Box(0, 0, 0, 360), 6, true));
        assertThrows(IllegalArgumentException.class,
            () -> ServerMenuLayout.fit(new Box(0, 0, 640, 0), 6, false));

        // The capture rig starts the client with -Dfullmoon.density=mock, and the mockup's band
        // is the mockup's height too.
        String previous = System.getProperty("fullmoon.density");
        try {
            System.setProperty("fullmoon.density", "mock");
            assertEquals(Density.MOCK, Density.current());
            ServerMenuLayout mock = ServerMenuLayout.fit(DESIGN, 20, true);
            assertEquals(Mode.GRID, mock.mode());
            assertEquals(Tokens.Size.FACTS_MOCK, mock.facts().h());
        } finally {
            if (previous == null) {
                System.clearProperty("fullmoon.density");
            } else {
                System.setProperty("fullmoon.density", previous);
            }
        }
    }

    @Test
    void aSmallViewportShrinksThePanelAndScrollsTheList() {
        Box small = new Box(0, 0, 426, 240);
        ServerMenuLayout layout = ServerMenuLayout.fit(small, 6, true, Density.SHIPPED);
        assertTrue(layout.panel().w() <= small.w() - Tokens.Size.EDGE * 2);
        assertTrue(layout.hintY() + Tokens.Size.HINT <= small.bottom());
        assertTrue(layout.detail().right() <= layout.panel().right());
        assertTrue(layout.facts().bottom() <= layout.panel().bottom());
        List<GridCursor.Cell> cells = layout.cells(List.of(19, 20, 21, 22, 23, 24));
        assertTrue(layout.maxScroll(cells) > 0, "six tall rows no longer fit, so the list scrolls");
    }

    @Test
    void everyRegionStaysInsideThePanelAtAnySize() {
        for (Box viewport : List.of(new Box(0, 0, 320, 240), new Box(0, 0, 960, 540), new Box(0, 0, 1280, 720))) {
            for (int choices : List.of(0, 2, 8, 14, 30)) {
                ServerMenuLayout layout = ServerMenuLayout.fit(viewport, choices, choices % 2 == 0, Density.SHIPPED);
                Box panel = layout.panel();
                assertTrue(layout.list().bottom() <= panel.bottom(), viewport + " " + choices);
                assertTrue(layout.detail().bottom() <= panel.bottom(), viewport + " " + choices);
                assertTrue(layout.detail().right() <= panel.right(), viewport + " " + choices);
                assertEquals(viewport.x() + (viewport.w() - panel.w()) / 2, panel.x());
            }
        }
    }
}
