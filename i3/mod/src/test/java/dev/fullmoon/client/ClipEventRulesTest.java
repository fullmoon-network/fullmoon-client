package dev.fullmoon.client;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import net.minecraft.network.chat.Component;

import org.junit.jupiter.api.Test;

final class ClipEventRulesTest {
    private static final String ME = "Player767";
    private static final Object[] PVP = { name("Player825"), name(ME) };
    private static final Object[] PVP_ITEM = { name("Player825"), name(ME), name("Iron Sword") };
    private static final Object[] OTHER_KILL = { name("Player825"), name("Player999") };
    private static final Object[] I_DIED = { name(ME), name("Player825") };

    private static Component name(String text) {
        return Component.literal(text);
    }

    @Test
    void deathMessageWithMeAsKillerIsAKill() {
        // The 26.1.2 lang keys: death.attack.player "%1$s was slain by %2$s".
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player", PVP, ME, 20f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player.item", PVP_ITEM, ME, 5f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.arrow", PVP, ME, 12f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.mace_smash", PVP, ME, 8f));
    }

    @Test
    void lowHealthKillIsClutchAndBoundaryIsFour() {
        assertEquals("clutch", ClipEventRules.fromMessage("death.attack.player", PVP, ME, 4f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player", PVP, ME, 4.5f));
    }

    @Test
    void dyingToAnotherPlayerIsNotAKill() {
        assertNull(ClipEventRules.fromMessage("death.attack.player", I_DIED, ME, 0f));
        assertNull(ClipEventRules.fromMessage("death.attack.player", I_DIED, ME, 20f));
    }

    @Test
    void selfInflictedDeathIsNotAKill() {
        // Own arrow ("Player767 was shot by Player767") or own TNT ("blown up by Player767").
        Object[] self = { name(ME), name(ME) };
        assertNull(ClipEventRules.fromMessage("death.attack.arrow", self, ME, 0f));
        assertNull(ClipEventRules.fromMessage("death.attack.explosion.player", self, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.lava.player", self, ME, 20f));
    }

    @Test
    void deathMessageForSomebodyElseIsIgnored() {
        assertNull(ClipEventRules.fromMessage("death.attack.player", OTHER_KILL, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.lava", new Object[] { name("Player825") }, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.generic", new Object[0], ME, 20f));
    }

    @Test
    void advancementAndUnrelatedMessages() {
        Object[] mine = { name(ME), name("Stone Age") };
        Object[] theirs = { name("Player825"), name("Stone Age") };
        assertEquals("advancement", ClipEventRules.fromMessage("chat.type.advancement.task", mine, ME, 20f));
        assertEquals("advancement", ClipEventRules.fromMessage("chat.type.advancement.challenge", mine, ME, 20f));
        assertNull(ClipEventRules.fromMessage("chat.type.advancement.task", theirs, ME, 20f));
        // Free-form chat is never inspected, even when it copies a death message shape.
        assertNull(ClipEventRules.fromMessage("chat.type.text", new Object[] { name(ME), name("was slain by Player767") }, ME, 20f));
        assertNull(ClipEventRules.fromMessage("multiplayer.player.joined", new Object[] { name(ME) }, ME, 20f));
    }

    @Test
    void malformedInputNeverThrows() {
        assertNull(ClipEventRules.fromMessage(null, PVP, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.player", null, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.player", PVP, null, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.player", new Object[] { name("x") }, ME, 20f));
        assertFalse(ClipEventRules.matches(null, 0, ME));
        assertFalse(ClipEventRules.matches(new Object[0], 0, ME));
        assertTrue(ClipEventRules.matches(new Object[] { "Player767" }, 0, ME));
        assertTrue(ClipEventRules.matches(new Object[] { "x", name(ME) }, 1, ME));
        assertFalse(ClipEventRules.matches(new Object[] { name("Player1"), name(ME) }, 0, ME));
    }

    @Test
    void onlyApprovedServerNoticesMapToKinds() {
        assertEquals("boss", ClipEventRules.fromNotice("boss_kill:fullmoon-clips-e2e"));
        assertEquals("boss", ClipEventRules.fromNotice("boss.1"));
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill:Player825"));
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill/Player825"));
        assertEquals("casino", ClipEventRules.fromNotice("casino_win"));
        assertEquals("casino", ClipEventRules.fromNotice("jackpot:100"));
        assertEquals("rare_drop", ClipEventRules.fromNotice("rare_drop:netherite"));
        assertEquals("highlight", ClipEventRules.fromNotice("highlight"));
        assertNull(ClipEventRules.fromNotice("chat:hello"));
        assertNull(ClipEventRules.fromNotice(""));
        assertNull(ClipEventRules.fromNotice(null));
    }
}
