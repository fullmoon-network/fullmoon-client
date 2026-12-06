package dev.fullmoon.client.server;

import java.util.ArrayList;
import java.util.List;

import dev.fullmoon.client.design.Tokens;
import dev.fullmoon.client.layout.Box;

/**
 * Where the 서버 pane's parts go, from the viewport: the same 512×316 dialog of glass the in-game
 * menu is, with its 28-tall header, one line per fact under it, the note along the foot and the
 * hint bar outside the pane.
 *
 * <p>A pane narrower than the design scales with the window, as every other dialog here does, and
 * a shorter one squeezes the facts in one step rather than drawing them past the pane's foot: a
 * fact below the pane is a fact no one can read. The pane is a dialog, not a page, so it does not
 * scroll.
 */
public record ServerStatusLayout(
        Box panel,
        Box header,
        Box body,
        Box foot,
        List<Box> rows,
        int hintY) {

    /** A caption over its value, and the gap between two facts. */
    static final int ROW_H = Tokens.Type.STRONG.leading() + Tokens.Space.TIGHT
        + Tokens.Type.ROW.leading();
    static final int ROW_GAP = Tokens.Space.SNUG;
    /** The shortest a fact may be squeezed to before the gap between facts is spent instead. */
    static final int MIN_ROW = Tokens.Type.BODY.leading();
    static final int PAD = Tokens.Space.SECTION;
    /** The strip under the note, so the note never runs into the pane's foot. */
    static final int FOOT_GAP = Tokens.Space.LOOSE;
    static final int HINT_GAP = Tokens.Space.COZY;

    public ServerStatusLayout {
        rows = List.copyOf(rows);
    }

    public static ServerStatusLayout fit(Box viewport, int count) {
        if (viewport.w() <= 0 || viewport.h() <= 0) {
            throw new IllegalArgumentException("viewport must have positive dimensions");
        }
        if (count < 0) {
            throw new IllegalArgumentException("count must not be negative");
        }
        int panelW = Math.max(0, Math.min(Tokens.Size.PANEL_W,
            viewport.w() - Tokens.Size.EDGE * 2));
        int panelH = Math.max(0, Math.min(Tokens.Size.PANEL_H,
            viewport.h() - (Tokens.Size.HINT + HINT_GAP) * 2));
        Box panel = new Box(viewport.x() + (viewport.w() - panelW) / 2,
            viewport.y() + (viewport.h() - panelH) / 2, panelW, panelH);
        Box header = new Box(panel.x(), panel.y(), panel.w(),
            Math.min(Tokens.Size.HEADER, panel.h()));
        int footH = Tokens.Type.BODY.leading();
        Box foot = Box.between(panel.x() + PAD, panel.bottom() - FOOT_GAP - footH,
            panel.right() - PAD, panel.bottom() - FOOT_GAP);
        Box body = Box.between(panel.x() + PAD, header.bottom() + Tokens.Space.SECTION,
            panel.right() - PAD, foot.y() - Tokens.Space.COZY);
        return new ServerStatusLayout(panel, header, body, foot, place(body, count),
            panel.bottom() + HINT_GAP);
    }

    /** The facts as one block from the body's top, closed up only when the body cannot hold them. */
    private static List<Box> place(Box body, int count) {
        int rowH = Math.clamp((body.h() - ROW_GAP * (count - 1)) / Math.max(1, count),
            MIN_ROW, ROW_H);
        int gap = ROW_GAP;
        if (count * rowH + (count - 1) * gap > body.h()) {
            gap = 0;
        }
        if (count * rowH > body.h()) {
            rowH = Math.max(0, body.h() / Math.max(1, count));
        }
        List<Box> rows = new ArrayList<>(count);
        for (int i = 0; i < count; i++) {
            rows.add(new Box(body.x(), body.y() + i * (rowH + gap), body.w(), rowH));
        }
        return rows;
    }
}
