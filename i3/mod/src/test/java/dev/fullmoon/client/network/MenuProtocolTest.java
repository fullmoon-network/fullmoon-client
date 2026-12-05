package dev.fullmoon.client.network;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.charset.StandardCharsets;
import java.util.List;

import dev.fullmoon.client.network.MenuProtocol.Layout;
import dev.fullmoon.client.network.MenuProtocol.Tone;

import org.junit.jupiter.api.Test;

/**
 * The {@code menu_open} decoder against the payload coin-bridge writes today: the two fields it
 * gained after the first protocol ({@code layout}, {@code tone}), and the bounds every other
 * field already had. A snapshot the decoder refuses is a snapshot the server believes is on the
 * player's screen, so every refusal here names what was wrong.
 */
final class MenuProtocolTest {
    private static final String ONE_LINE = "[\"한 줄\"]";
    private static final String LEFT = "[\"left\"]";

    @Test
    void everyFieldTheServerSendsIsRead() {
        MenuProtocol.Open menu = menu(",\"layout\":\"list\"", """
            {"slot":19,"label":"동전","material":"minecraft:gold_nugget","count":3,"tone":"current",
             "chance":0.5,"icon":"fullmoon.casino.coinflip","details":["던져서 앞이나 뒤나","배당 1.98배"],
             "actions":["left","shift_left"]}
            """);

        assertEquals(Layout.LIST, menu.layout());
        assertEquals("casino", menu.id());
        assertEquals(4, menu.revision());
        assertEquals("카지노", menu.title());
        assertEquals(6, menu.rows());
        MenuProtocol.Item item = menu.items().getFirst();
        assertEquals(19, item.slot());
        assertEquals("동전", item.label());
        assertEquals("minecraft:gold_nugget", item.material());
        assertEquals(3, item.count());
        assertEquals(List.of("던져서 앞이나 뒤나", "배당 1.98배"), item.details());
        assertEquals(List.of(MenuProtocol.Click.LEFT, MenuProtocol.Click.SHIFT_LEFT), item.actions());
        assertEquals("fullmoon.casino.coinflip", item.icon());
        assertEquals(0.5, item.chance().getAsDouble(), 1e-9);
        assertEquals(Tone.CURRENT, item.tone().orElseThrow());
    }

    @Test
    void layoutIsTheGridUntilTheServerSaysList() {
        assertEquals(Layout.GRID, menu("", row()).layout(), "absent is the chest's own board");
        assertEquals(Layout.GRID, menu(",\"layout\":\"grid\"", row()).layout());
        assertEquals(Layout.LIST, menu(",\"layout\":\"list\"", row()).layout());
        // The trade window's value: its two mirrored halves sit at fixed chest slots, so the
        // client must not reflow them by count.
        assertEquals(Layout.BOARD, menu(",\"layout\":\"board\"", row()).layout());
        // A word this client does not know is still a board it can draw every slot of.
        assertEquals(Layout.GRID, menu(",\"layout\":\"columns\"", row()).layout());
    }

    @Test
    void toneIsOptionalAndOnlyItsThreeNamesAreRead() {
        assertTrue(menu("", row()).items().getFirst().tone().isEmpty());
        for (Tone tone : Tone.values()) {
            assertEquals(tone, menu("", rowOf(",\"tone\":\"" + tone.wireName() + "\""))
                .items().getFirst().tone().orElseThrow());
        }
        // Losing a colour must never cost the player the screen that carries it.
        assertTrue(menu("", rowOf(",\"tone\":\"shiny\"")).items().getFirst().tone().isEmpty());
    }

    @Test
    void fieldsThisClientDoesNotKnowAreIgnored() {
        MenuProtocol.Open menu = menu(",\"sound\":\"chime\"", rowOf(",\"glint\":true"));
        assertEquals(1, menu.items().size());
        assertEquals(Layout.GRID, menu.layout());
    }

    @Test
    void aFieldOutsideItsBoundsRefusesTheWholeSnapshot() {
        assertEquals("menu item 0 count must be between 1 and 99", error(row("19", "100")));
        assertEquals("menu item 0 count must be between 1 and 99", error(row("19", "0")));
        assertEquals("menu item 0 slot is outside the menu", error(row("54", "1")));
        assertEquals("menu item 0 slot is outside the menu", error(row("-1", "1")));
        assertEquals("menu item 0 chance must be between 0 and 1", error(rowOf(",\"chance\":1.5")));
        assertEquals("menu item 0 chance must be between 0 and 1", error(rowOf(",\"chance\":-0.1")));
        assertEquals("menu item 0 chance must be between 0 and 1", error(rowOf(",\"chance\":\"0.5\"")));
        assertEquals("menu item 0 action is invalid", error(row("19", "1", ONE_LINE, "[\"right\"]", "")));
        assertEquals("menu item 0 action is invalid",
            error(row("19", "1", ONE_LINE, "[\"left\",\"left\"]", "")));
        assertEquals("menu item 0 details exceed 8 entries", error(row("19", "1",
            "[\"1\",\"2\",\"3\",\"4\",\"5\",\"6\",\"7\",\"8\",\"9\"]", LEFT, "")));
        assertEquals("menu item 0 details contain oversized text", error(row("19", "1",
            "[\"" + "가".repeat(161) + "\"]", LEFT, "")));
    }

    @Test
    void aSnapshotTheServerCouldNotHaveWrittenIsRefused() {
        assertEquals("menu_open title is required", errorOf(menuJson("", row()).replace("카지노", " ")));
        assertEquals("menu_open rows must be between 1 and 6",
            errorOf(menuJson("", row()).replace("\"rows\":6", "\"rows\":7")));
        assertEquals("menu_open revision must be non-negative",
            errorOf(menuJson("", row()).replace("\"revision\":4", "\"revision\":-1")));
        assertEquals("menu_open items must be an array", errorOf("""
            {"type":"menu_open","proto":1,"id":"casino","revision":4,"title":"카지노","rows":6}
            """));
        assertEquals("menu item slot is duplicated: 19", errorOf(menuJson("", row() + "," + row())));
    }

    @Test
    void protoDefaultsToTheCurrentOneAndTheDecoderDoesNotJudgeANewerOne() {
        // An operational message may omit proto; it then means the protocol this client speaks.
        String withoutProto = "{\"type\":\"menu_open\",\"id\":\"casino\",\"revision\":4,"
            + "\"title\":\"카지노\",\"rows\":6,\"items\":[" + row() + "]}";
        assertEquals(BridgeProtocol.VERSION, assertInstanceOf(MenuProtocol.Open.class,
            decode(withoutProto).message().orElseThrow()).proto());
        // The channel is what compares this with the server's protocol; the decoder only reads it.
        assertEquals(2, assertInstanceOf(MenuProtocol.Open.class,
            decode(menuJson("", row()).replace("\"proto\":1", "\"proto\":2"))
                .message().orElseThrow()).proto());
        assertEquals("menu_open proto must be a non-negative integer",
            errorOf(menuJson("", row()).replace("\"proto\":1", "\"proto\":-1")));
    }

    @Test
    void aDismissalNamesTheIdAndTheRevisionItDrew() {
        MenuProtocol.Close close = assertInstanceOf(MenuProtocol.Close.class,
            decode("{\"type\":\"menu_close\",\"proto\":1,\"id\":\"casino\",\"revision\":4}")
                .message().orElseThrow());
        assertEquals("casino", close.id());
        assertEquals(4, close.revision());
        assertEquals("menu_close revision must be non-negative",
            errorOf("{\"type\":\"menu_close\",\"proto\":1,\"id\":\"casino\",\"revision\":-1}"));
    }

    @Test
    void theActionIsTheSnapshotTheSlotAndAnAdvertisedClick() {
        assertEquals("{\"type\":\"menu_action\",\"id\":\"casino\",\"revision\":4,\"slot\":19,"
                + "\"click\":\"shift_left\"}",
            new String(MenuProtocol.action("casino", 4, 19, MenuProtocol.Click.SHIFT_LEFT),
                StandardCharsets.UTF_8));
        assertThrows(IllegalArgumentException.class,
            () -> MenuProtocol.action("casino", 4, 54, MenuProtocol.Click.LEFT));
        assertThrows(IllegalArgumentException.class,
            () -> MenuProtocol.action("", 4, 19, MenuProtocol.Click.LEFT));
        assertThrows(IllegalArgumentException.class, () -> MenuProtocol.close("casino", -1));
    }

    @Test
    void everyCellOfAFullSixRowBoardIsRead() {
        // The trade window's shape: fifty-four cells, no layout key, and cells that carry a click
        // beside cells that only state something. Nothing may be dropped on the way in.
        StringBuilder items = new StringBuilder();
        for (int slot = 0; slot < 54; slot++) {
            if (slot > 0) {
                items.append(',');
            }
            items.append(row(String.valueOf(slot), "1", "[\"칸 " + slot + "\"]",
                slot % 9 == 0 ? "[]" : LEFT, ""));
        }
        MenuProtocol.Open open = assertInstanceOf(MenuProtocol.Open.class,
            decode("{\"type\":\"menu_open\",\"proto\":1,\"id\":\"trade\",\"revision\":7,"
                + "\"title\":\"거래\",\"rows\":6,\"items\":[" + items + "]}").message().orElseThrow());

        assertEquals(54, open.items().size());
        assertEquals(6, open.rows());
        assertEquals(Layout.GRID, open.layout(), "the trade's frame carries no layout key");
        for (int slot = 0; slot < 54; slot++) {
            MenuProtocol.Item item = open.items().get(slot);
            assertEquals(slot, item.slot(), "the cell keeps the chest slot it names");
            assertEquals(slot % 9 == 0 ? List.of() : List.of(MenuProtocol.Click.LEFT), item.actions(),
                "a frame column states, the rest are clickable");
        }
    }

    @Test
    void aCellsBlockedLineArrivesUnchanged() {
        // The client does not filter what the server wrote: the ✖ line is how the screen knows the
        // cell is refused, and how the player reads why.
        MenuProtocol.Open open = menu("", row("19", "1", "[\"✖ 잔액이 부족해요\"]", "[]", ""));
        assertEquals(List.of("✖ 잔액이 부족해요"), open.items().get(0).details());
    }

    // ── fixtures ──────────────────────────────────────────────────

    private static String menuJson(String extra, String item) {
        return "{\"type\":\"menu_open\",\"proto\":1,\"id\":\"casino\",\"revision\":4,"
            + "\"title\":\"카지노\",\"rows\":6" + extra + ",\"items\":[" + item + "]}";
    }

    private static MenuProtocol.Open menu(String extra, String item) {
        return assertInstanceOf(MenuProtocol.Open.class,
            decode(menuJson(extra, item)).message().orElseThrow());
    }

    private static String error(String item) {
        return decode(menuJson("", item)).error().orElseThrow();
    }

    private static String errorOf(String json) {
        return decode(json).error().orElseThrow();
    }

    private static BridgeProtocol.DecodeResult decode(String json) {
        return BridgeProtocol.decode(json.getBytes(StandardCharsets.UTF_8));
    }

    /** A row with the four fields every item carries, and {@code extra} members after them. */
    private static String row(String slot, String count, String details, String actions, String extra) {
        return "{\"slot\":" + slot + ",\"label\":\"동전\",\"material\":\"minecraft:gold_nugget\","
            + "\"count\":" + count + ",\"details\":" + details + ",\"actions\":" + actions + extra + "}";
    }

    private static String row(String slot, String count) {
        return row(slot, count, ONE_LINE, LEFT, "");
    }

    private static String row() {
        return row("19", "1");
    }

    /** {@link #row} with more members appended: {@code chance}, {@code tone}, an unknown field. */
    private static String rowOf(String extra) {
        return row("19", "1", ONE_LINE, LEFT, extra);
    }
}
