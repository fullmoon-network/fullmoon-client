package dev.fullmoon.client.menu;

import static org.junit.jupiter.api.Assertions.assertEquals;

import java.util.List;
import java.util.Optional;
import java.util.OptionalDouble;

import dev.fullmoon.client.network.MenuProtocol;

import org.junit.jupiter.api.Test;

/**
 * What a menu cell is for, from the three things the server marks a control with: its slot, its
 * material and its name. The screen draws the way back and the way out as chrome and everything
 * else as content, so a cell read as the wrong kind either vanishes from a grid or becomes a
 * button that does nothing.
 *
 * <p>The names are the server's own: {@code ui/Ui.kt:457} draws the back button as an arrow named
 * {@code « 뒤로} in slot 0 and {@code ui/Ui.kt:478} the close button as a barrier named
 * {@code ✖ 닫기} in slot 8. The client strips the decoration before comparing.
 */
final class ServerMenuEntryKindTest {

    @Test
    void theServersBackButtonIsTheWayBack() {
        assertEquals(ServerMenuEntry.Kind.BACK,
            kindOf(item(0, "« 뒤로", "minecraft:arrow", List.of(MenuProtocol.Click.LEFT))));
    }

    @Test
    void theServersCloseButtonIsTheWayOut() {
        assertEquals(ServerMenuEntry.Kind.CLOSE,
            kindOf(item(8, "✖ 닫기", "minecraft:barrier", List.of(MenuProtocol.Click.LEFT))));
    }

    @Test
    void anArrowSomewhereElseIsJustACell() {
        assertEquals(ServerMenuEntry.Kind.CHOICE,
            kindOf(item(9, "« 뒤로", "minecraft:arrow", List.of(MenuProtocol.Click.LEFT))),
            "the way back is the corner, not every arrow");
        assertEquals(ServerMenuEntry.Kind.CHOICE,
            kindOf(item(0, "다음 »", "minecraft:arrow", List.of(MenuProtocol.Click.LEFT))),
            "and not the paging buttons");
    }

    @Test
    void aBarrierThatIsNotTheCloseButtonIsJustACell() {
        assertEquals(ServerMenuEntry.Kind.CHOICE,
            kindOf(item(8, "잠김", "minecraft:barrier", List.of(MenuProtocol.Click.LEFT))));
        assertEquals(ServerMenuEntry.Kind.FACT,
            kindOf(item(8, "닫기", "minecraft:paper", List.of())),
            "the name alone does not make a control");
    }

    @Test
    void theCloseButtonIsTheCornerAndNotEveryBarrierNamedClose() {
        // A board may carry a barrier the server routes as content, and the server always puts
        // its own close button in slot 8. Reading it as chrome anywhere drops a real cell.
        assertEquals(ServerMenuEntry.Kind.CHOICE,
            kindOf(item(3, "✖ 닫기", "minecraft:barrier", List.of(MenuProtocol.Click.LEFT))),
            "the way out is the corner, like the way back");
        assertEquals(ServerMenuEntry.Kind.CLOSE,
            kindOf(item(ServerMenuEntry.CLOSE_SLOT, "✖ 닫기", "minecraft:barrier",
                List.of(MenuProtocol.Click.LEFT))));
    }

    @Test
    void aCellWithNothingToClickStatesSomething() {
        assertEquals(ServerMenuEntry.Kind.FACT,
            kindOf(item(40, "내 잔액", "minecraft:paper", List.of())));
    }

    @Test
    void aBlockedCellIsStillAChoiceSoItsClickTravels() {
        // The chest runs the menu's own handler for a refused cell and the player reads why. A
        // native screen that reclassified it as a fact would answer the click with nothing.
        ServerMenuEntry.Kind kind = kindOf(new MenuProtocol.Item(
            13, "강화", "minecraft:anvil", 1, List.of("✖ 골드가 부족해요"), List.of(MenuProtocol.Click.LEFT),
            "", OptionalDouble.empty(), Optional.empty()));
        assertEquals(ServerMenuEntry.Kind.CHOICE, kind);
    }

    private static ServerMenuEntry.Kind kindOf(MenuProtocol.Item item) {
        return ServerMenuEntry.kindOf(item, label(item));
    }

    /** The label as the screen reads it: the server's decoration stripped, as the channel draws it. */
    private static String label(MenuProtocol.Item item) {
        return ServerMenuCopy.label(item.label());
    }

    private static MenuProtocol.Item item(
            int slot, String label, String material, List<MenuProtocol.Click> actions) {
        return new MenuProtocol.Item(slot, label, material, 1, List.of(), actions, "",
            OptionalDouble.empty(), Optional.empty());
    }
}
