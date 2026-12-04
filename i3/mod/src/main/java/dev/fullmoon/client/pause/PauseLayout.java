package dev.fullmoon.client.pause;

import java.util.ArrayList;
import java.util.List;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;

/**
 * Where the in-game menu's parts go, from the viewport: the same 512×316 pane of glass the hub and
 * the server menus are, with their 28-tall header, and the rows under it as one block centred in
 * what the header leaves. The design size is the 640×360 GUI, where seven rows of 28 are 220 tall
 * and sit in the 252 between the header and the pane's foot.
 *
 * <p>A pane narrower than the design scales with the window; a shorter one gives the rows less
 * room, and they close up in one step — the gap first, then the row — so the menu is never a list
 * of half-drawn slices and the hint bar under the pane keeps its edge. The pane is a dialog, not a
 * page: it is centred in whatever window it is given, and it does not scroll.
 */
public record PauseLayout(Box panel, Box header, Box area, List<Box> rows, int hintY) {
    static final int INSET = Tokens.Space.LOOSE;
    static final int ROW_H = Tokens.Size.ROW_ONE;
    static final int ROW_GAP = Tokens.Space.SNUG;
    /** The shortest a row may be squeezed to before the gap between rows is spent instead. */
    static final int MIN_ROW = Tokens.Space.GUTTER;
    static final int HINT_GAP = Tokens.Space.COZY;

    public PauseLayout {
        rows = List.copyOf(rows);
    }

    public static PauseLayout fit(Box viewport, int count) {
        if (viewport.w() <= 0 || viewport.h() <= 0) {
            throw new IllegalArgumentException("viewport must have positive dimensions");
        }
        if (count < 0) {
            throw new IllegalArgumentException("count must not be negative");
        }
        int panelW = Math.min(Tokens.Size.PANEL_W, viewport.w() - Tokens.Size.EDGE * 2);
        int panelH = Math.min(Tokens.Size.PANEL_H,
            viewport.h() - (Tokens.Size.HINT + HINT_GAP) * 2);
        Box panel = new Box(viewport.x() + (viewport.w() - panelW) / 2,
            viewport.y() + (viewport.h() - panelH) / 2, panelW, panelH);
        Box header = new Box(panel.x(), panel.y(), panel.w(), Tokens.Size.HEADER);
        Box area = Box.between(panel.x() + INSET, header.bottom() + Tokens.Space.SECTION,
            panel.right() - INSET, panel.bottom() - INSET);
        List<Box> rows = count == 0 ? List.of() : placeRows(area, count);
        return new PauseLayout(panel, header, area, rows, panel.bottom() + HINT_GAP);
    }

    /** The rows as one block: one height for all of them, then centred in the area. */
    private static List<Box> placeRows(Box area, int count) {
        int gap = ROW_GAP;
        int rowH = Math.min(ROW_H, (area.h() - gap * (count - 1)) / count);
        if (rowH < MIN_ROW) {
            gap = 0;
            rowH = Math.min(ROW_H, area.h() / count);
        }
        rowH = Math.max(1, rowH);
        int block = count * rowH + (count - 1) * gap;
        int top = area.y() + Math.max(0, (area.h() - block) / 2);
        List<Box> rows = new ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            rows.add(new Box(area.x(), top + i * (rowH + gap), area.w(), rowH));
        }
        return rows;
    }
}
