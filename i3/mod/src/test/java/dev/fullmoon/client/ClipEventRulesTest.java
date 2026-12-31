package dev.fullmoon.client;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.util.LinkedHashSet;
import java.util.Set;
import java.util.UUID;

import net.minecraft.SharedConstants;
import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.HoverEvent;
import net.minecraft.server.Bootstrap;
import net.minecraft.world.entity.EntityType;

import org.junit.jupiter.api.BeforeAll;
import org.junit.jupiter.api.Test;

final class ClipEventRulesTest {
    @BeforeAll
    static void bootstrapMinecraftOnce() {
        // HoverEvent.ShowEntity's codec statically touches BuiltInRegistries. Bootstrap once so
        // this class can construct the exact entity-hover shapes the server sends.
        SharedConstants.tryDetectVersion();
        Bootstrap.bootStrap();
    }

    private static final String ME = "Player767";
    private static final String DISPLAY = "[RED] Player767 [PRO]";
    private static final UUID SELF_ID = UUID.fromString("00000000-0000-0000-0000-000000000767");
    private static final UUID OTHER_ID = UUID.fromString("00000000-0000-0000-0000-000000000825");
    private static final Object[] PVP = { name("Player825"), name(ME) };
    private static final Object[] PVP_ITEM = { name("Player825"), name(ME), name("Iron Sword") };
    private static final Object[] OTHER_KILL = { name("Player825"), name("Player999") };
    private static final Object[] I_DIED = { name(ME), name("Player825") };

    private static Component name(String text) {
        return Component.literal(text);
    }

    /** What PlayerTeam.getFormattedName() sends: empty + prefix + name + suffix. */
    private static Component team(String player) {
        return Component.empty()
            .append(Component.literal("[RED] "))
            .append(Component.literal(player))
            .append(Component.literal(" [PRO]"));
    }

    /** What Entity.getDisplayName() attaches after team formatting and hover metadata. */
    private static Component withEntityHover(Component component, EntityType<?> type) {
        return withEntityHover(component, type,
            UUID.fromString("00000000-0000-0000-0000-000000000001"));
    }

    private static Component withEntityHover(Component component, EntityType<?> type, UUID id) {
        return component.copy().withStyle(style -> style.withHoverEvent(new HoverEvent.ShowEntity(
            new HoverEvent.EntityTooltipInfo(type, id, component))));
    }

    /** The other Style metadata 26.1.2 Entity.getDisplayName() attaches beside ShowEntity. */
    private static Component withInsertion(Component component, String insertion) {
        return component.copy().withStyle(style -> style.withInsertion(insertion));
    }

    @Test
    void deathMessageWithMeAsKillerIsAKill() {
        // The 26.1.2 lang keys: death.attack.player "%1$s was slain by %2$s".
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player", PVP, ME, 20f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player.item", PVP_ITEM, ME, 5f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.arrow", PVP, ME, 12f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.arrow.item", PVP_ITEM, ME, 12f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.mace_smash", PVP, ME, 8f));
    }

    @Test
    void spearDeathMessageUsesOnlyThePlayerKillerSlot() {
        // 26.1.2 gives every spear item DataComponents.DAMAGE_TYPE=DamageTypes.SPEAR.
        // ItemStack.getDamageSource() builds DamageSource(SPEAR, attacker), so a real player
        // stab kill is death.attack.spear [victim, killer] (or .item [victim, killer, item]).
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.spear", PVP, ME, 20f));
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.spear.item", PVP_ITEM, ME, 20f));
        assertEquals("clutch", ClipEventRules.fromMessage("death.attack.spear", PVP, ME, 4f));
        assertNull(ClipEventRules.fromMessage("death.attack.spear", OTHER_KILL, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.spear", I_DIED, ME, 20f));
        // A renamed spear's slot 2 is the weapon name, never a killer alias.
        Object[] mine = { team("PvpVictim"), team(ME), name("[Excalibur]") };
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.spear.item", mine, ME, DISPLAY, 20f));
        Object[] theirs = { team("PvpVictim"), team("Player999"), name(ME) };
        assertNull(ClipEventRules.fromMessage(
            "death.attack.spear.item", theirs, ME, DISPLAY, 20f));
        // A mob using a spear is not the player even when its custom name is literally this
        // player's profile name: the component carries a non-player entity hover.
        Component namedZombie = withEntityHover(Component.literal(ME), EntityType.ZOMBIE);
        assertNull(ClipEventRules.fromMessage(
            "death.attack.spear", new Object[] { name("PvpVictim"), namedZombie }, ME, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.spear.item",
            new Object[] { name("PvpVictim"), namedZombie, name(ME) }, ME, 20f));
        // An un-named mob carries the vanilla entity.minecraft.* description component.
        Component zombie = Component.translatable("entity.minecraft.zombie");
        assertNull(ClipEventRules.fromMessage(
            "death.attack.spear", new Object[] { name("PvpVictim"), zombie }, "Zombie", 20f));
    }

    @Test
    void namedBowDeathMessageUsesOnlyTheKillerSlot() {
        // death.attack.arrow.item passes [victim, shooter, bow]. A custom item name that happens
        // to contain the killer's profile name must not turn somebody else's kill into mine.
        Object[] theirs = { team("Player825"), team("Player999"), name("Player767's Bow") };
        assertNull(ClipEventRules.fromMessage("death.attack.arrow.item", theirs, ME, DISPLAY, 20f));
        Object[] mine = { team("Player825"), team(ME), name("[Windforce]") };
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.arrow.item", mine, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.arrow.item", new Object[] { name(ME), name(ME), name("[Windforce]") }, ME, DISPLAY, 20f));
    }

    @Test
    void ownerlessDispenserArrowDeathsAreNotKills() {
        // ProjectileDispenseBehavior spawns an Arrow with owner=null. DamageSource.arrow(arrow, null)
        // leaves causingEntity null, so 26.1.2 getLocalizedDeathMessage puts the direct entity's
        // display name (entity.minecraft.arrow -> "Arrow") in slot 1. That is the same
        // death.attack.arrow key as a bow kill, but neither a dispenser arrow nor a tipped arrow
        // has a player killer slot and must never count as this client's kill.
        Component entityArrow = Component.translatableWithFallback("entity.minecraft.arrow", "Arrow");
        Object[] arrow = { name("Player825"), entityArrow };
        assertNull(ClipEventRules.fromMessage("death.attack.arrow", arrow, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.arrow", arrow, ME, DISPLAY, 4f));
        // Even a client whose own name is the localized entity label must not match the
        // vanilla entity-description component in slot 1.
        assertNull(ClipEventRules.fromMessage("death.attack.arrow", arrow, "Arrow", 20f));
        Set<String> arrowAliases = new LinkedHashSet<>(Set.of("Arrow", "화살"));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.arrow", arrow, "Arrow", arrowAliases, 20f));
        // A real player literally named Arrow still counts through a player-name component.
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.arrow", new Object[] { name("Player825"), name("Arrow") }, "Arrow", 20f));
        Object[] withItem = { name("Player825"), name("Arrow"), name("Tipped Arrow") };
        assertNull(ClipEventRules.fromMessage("death.attack.arrow.item", withItem, ME, 20f));
    }

    @Test
    void allVanillaOwnerlessProjectilesAreRejectedInAnyComponentWrapper() {
        record Case(String key, String descriptionId, String label) {}
        Case[] cases = {
            new Case("death.attack.arrow", "entity.minecraft.arrow", "Arrow"),
            new Case("death.attack.arrow", "entity.minecraft.spectral_arrow", "Spectral Arrow"),
            // DamageTypes.UNATTRIBUTED_FIREBALL uses message_id onFire in 26.1.2.
            new Case("death.attack.onFire", "entity.minecraft.small_fireball", "Small Fireball"),
            new Case("death.attack.fireball", "entity.minecraft.fireball", "Fireball"),
            new Case("death.attack.indirectMagic", "entity.minecraft.splash_potion", "Splash Potion"),
            new Case("death.attack.indirectMagic", "entity.minecraft.lingering_potion", "Lingering Potion"),
            new Case("death.attack.indirectMagic", "entity.minecraft.area_effect_cloud", "Area Effect Cloud"),
        };
        for (Case c : cases) {
            Component description = Component.translatableWithFallback(c.descriptionId(), c.label());
            Object[] direct = { name("Player825"), description };
            assertNull(ClipEventRules.fromMessage(c.key(), direct, c.label(), 20f), c.descriptionId());
            // Paper/plugins can wrap an entity description in an empty component. The guard
            // must inspect nested siblings rather than only the outer contents.
            Object[] wrapped = { name("Player825"), Component.empty().append(description) };
            assertNull(ClipEventRules.fromMessage(c.key(), wrapped, c.label(), 20f), c.descriptionId());
        }
    }

    @Test
    void customNamedEntityHoverIsNotAPlayerKill() {
        // Entity.getDisplayName() attaches ShowEntity hover metadata with the actual entity type.
        // A lingering potion copies CUSTOM_NAME onto its ownerless AreaEffectCloud, so a renamed
        // potion can put this client's literal name in slot 1 while the hover still identifies a
        // non-player entity. That is an ownerless trap, not this player's kill.
        Component cloud = withEntityHover(Component.literal(ME), EntityType.AREA_EFFECT_CLOUD);
        Object[] indirect = { name("Player825"), cloud };
        assertNull(ClipEventRules.fromMessage("death.attack.indirectMagic", indirect, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.indirectMagic", indirect, ME, DISPLAY, 4f));
        // A renamed mob is likewise never a player killer.
        assertNull(ClipEventRules.fromMessage(
            "death.attack.mob",
            new Object[] { name("Player825"), withEntityHover(Component.literal(ME), EntityType.ZOMBIE) },
            ME, 20f));

        // The real server attaches a PLAYER hover to player display names. Its description id
        // must pass, while every entity description id (cloud, arrow, mob, ...) is rejected.
        assertFalse(ClipEventRules.isNonPlayerDescriptionId("entity.minecraft.player"));
        assertTrue(ClipEventRules.isNonPlayerDescriptionId("entity.minecraft.area_effect_cloud"));
        assertTrue(ClipEventRules.isNonPlayerDescriptionId("entity.minecraft.spectral_arrow"));
        assertTrue(ClipEventRules.isNonPlayerDescriptionId("entity.minecraft.zombie"));
        assertTrue(ClipEventRules.isNonPlayerDescriptionId(null));

        // Positive controls: a real player killer carries PLAYER hover metadata, including when
        // the server wraps the player name in scoreboard-team prefix and suffix components.
        Object[] player = { name("Player825"), withEntityHover(Component.literal(ME), EntityType.PLAYER) };
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.indirectMagic", player, ME, 20f));
        Object[] teamPlayer = { name("Player825"), withEntityHover(team(ME), EntityType.PLAYER) };
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.player", teamPlayer, ME, DISPLAY, 20f));
    }

    @Test
    void teamDecoratedOwnerlessNamesAreRejected() {
        // With a scoreboard team the client's own display name is "[RED] Player767 [PRO]" and
        // that whole string becomes an alias. A dispenser arrow or potion cloud renamed to the
        // exact same string must still be rejected, because Entity.getDisplayName() attaches a
        // non-player ShowEntity hover. The team-decorated player killer stays a kill.
        Component teamArrow = withEntityHover(Component.literal(DISPLAY), EntityType.SPECTRAL_ARROW);
        assertNull(ClipEventRules.fromMessage(
            "death.attack.arrow", new Object[] { name("PvpVictim"), teamArrow }, ME, DISPLAY, 20f));
        Component teamCloud = withEntityHover(Component.literal(DISPLAY), EntityType.AREA_EFFECT_CLOUD);
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic",
            new Object[] { name("PvpVictim"), teamCloud },
            ME, Set.of(DISPLAY), 20f));
        Component teamPotion = withEntityHover(Component.literal(DISPLAY), EntityType.SPLASH_POTION);
        assertNull(ClipEventRules.fromMessage(
            "death.attack.indirectMagic", new Object[] { name("PvpVictim"), teamPotion }, ME, DISPLAY, 4f));
        // Positive control: the same team decoration on a real player is still a kill.
        Object[] teamPlayer = { name("PvpVictim"), withEntityHover(team(ME), EntityType.PLAYER) };
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.indirectMagic", teamPlayer, ME, DISPLAY, 20f));
    }

    @Test
    void entityDescriptionsAndHoversNestedInTranslatableArgsAreRejected() {
        // A plugin can wrap an entity name in another translation, so the entity key or the
        // ShowEntity hover sits in the format arguments rather than in a sibling.
        Component nestedEntity = Component.translatableWithFallback(
            "%s", "%s", Component.translatableWithFallback("entity.minecraft.arrow", "Arrow"));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.arrow", new Object[] { name("PvpVictim"), nestedEntity }, "Arrow", 20f));
        Component nestedHover = Component.translatableWithFallback(
            "%s", "%s", withEntityHover(Component.literal(ME), EntityType.SPECTRAL_ARROW));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.arrow", new Object[] { name("PvpVictim"), nestedHover }, ME, 20f));
        // A player hover nested the same way still counts as a kill.
        Component nestedPlayer = Component.translatableWithFallback(
            "%s", "%s", withEntityHover(Component.literal(ME), EntityType.PLAYER));
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.arrow", new Object[] { name("PvpVictim"), nestedPlayer }, ME, 20f));
    }

    @Test
    void fireworkDeathMessageNamesTheKillerOnlyInTheArgs() {
        // 26.1.2 death.attack.fireworks "%1$s went off with a bang" renders just the victim,
        // but DamageSource.getLocalizedDeathMessage passes [victim, owner] as the two args, so
        // the kill is still recognised.  A renamed item uses death.attack.fireworks.item
        // "%1$s went off with a bang due to a firework fired from %3$s by %2$s" (3 args).  An
        // unowned firework (no causing entity) has a single arg and must not count as a kill.
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.fireworks", PVP, ME, 20f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.fireworks.item", PVP_ITEM, ME, 20f));
        assertEquals("clutch", ClipEventRules.fromMessage("death.attack.fireworks", PVP, ME, 4f));
        assertNull(ClipEventRules.fromMessage("death.attack.fireworks", OTHER_KILL, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.attack.fireworks", I_DIED, ME, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.fireworks", new Object[] { name("Player825") }, ME, 20f));
    }

    @Test
    void namedCrossbowFireworkDeathMessageUsesOnlyTheKillerSlot() {
        // death.attack.fireworks.item formats %3$s (the custom item) before %2$s (the owner),
        // but DamageSource still passes [victim, owner, item]. The owner slot must decide the kill.
        Object[] mine = { team("Player825"), team(ME), name("[Starfall]") };
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.fireworks.item", mine, ME, DISPLAY, 20f));
        Object[] theirs = { team("Player825"), team("Player999"), name("Player767's Crossbow") };
        assertNull(ClipEventRules.fromMessage(
            "death.attack.fireworks.item", theirs, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.fireworks.item", new Object[] { name(ME), name(ME), name("[Starfall]") },
            ME, DISPLAY, 20f));
    }

    @Test
    void namedTridentDeathMessageUsesOnlyTheKillerSlot() {
        // A thrown trident keeps the killer as causingEntity. If the killer swaps to a renamed
        // item before impact, DamageSource switches to death.attack.trident.item
        // ("%1$s was impaled by %2$s with %3$s") with args [victim, killer, held item].
        Object[] plain = { team("Player825"), team(ME) };
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.trident", plain, ME, DISPLAY, 20f));
        Object[] mine = { team("Player825"), team(ME), name("[Excalibur]") };
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.trident.item", mine, ME, DISPLAY, 20f));
        Object[] theirs = { team("Player825"), team("Player999"), name("Player767's Trident") };
        assertNull(ClipEventRules.fromMessage(
            "death.attack.trident.item", theirs, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.trident.item", new Object[] { name(ME), name(ME), name("[Excalibur]") },
            ME, DISPLAY, 20f));
    }

    @Test
    void tntExplosionDeathMessageUsesOnlyTheKillerSlot() {
        // A player-ignited PrimedTnt explodes with DamageTypes.PLAYER_EXPLOSION:
        // death.attack.explosion.player ("%1$s was blown up by %2$s") with args [victim, owner],
        // plus .item when the owner holds a renamed item at detonation.
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.explosion.player", PVP, ME, 20f));
        Object[] mine = { team("Player825"), team(ME), name("[Excalibur]") };
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.explosion.player.item", mine, ME, DISPLAY, 20f));
        Object[] theirs = { team("Player825"), team("Player999"), name("Player767's Sword") };
        assertNull(ClipEventRules.fromMessage(
            "death.attack.explosion.player.item", theirs, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.explosion.player", new Object[] { name(ME), name(ME) }, ME, 20f));
    }

    @Test
    void namedItemTntExplosionUsesOnlyTheKillerSlot() {
        // death.attack.explosion.player.item ("%1$s was blown up by %2$s using %3$s") is chosen
        // when the player who primed the TNT holds a custom-named item in the main hand at
        // detonation. Args are [victim, owner, item]: the item name in slot 2 must never be read
        // as a killer name, even when the owner is somebody else and the item is named after me.
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.explosion.player.item",
            new Object[] { team("Player825"), team(ME), name("[Excalibur]") }, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.explosion.player.item",
            new Object[] { team("Player825"), team("Player999"), name(ME) }, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.explosion.player.item",
            new Object[] { team(ME), team(ME), name("[Excalibur]") }, ME, DISPLAY, 20f));
    }

    @Test
    void chainedTntExplosionCreditsThePrimingPlayerOnly() {
        // TntBlock.wasExploded hands the primed TNT's owner to the chained PrimedTnt through
        // Explosion.getIndirectSourceEntity(), so a chain kill keeps the same
        // death.attack.explosion.player[.item] keys and args [victim, priming player, item].
        // An ownerless explosion (death.attack.explosion, args [victim] only: a redstone or
        // dispenser trap, or a chain whose root had no owner) has no killer slot at all.
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.explosion.player.item",
            new Object[] { name("Player825"), name(ME), name("[Excalibur]") }, ME, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.explosion", new Object[] { name("Player825") }, ME, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.explosion", new Object[] { name(ME) }, ME, 20f));
    }

    @Test
    void namedMaceSmashDeathMessageUsesOnlyTheKillerSlot() {
        // MaceItem.getItemDamageSource -> damageSources().mace(entity) while the renamed mace is
        // in hand resolves to death.attack.mace_smash.item ("%1$s was smashed by %2$s with %3$s")
        // and args [victim, killer, mace]. Only slot 1 may decide the kill.
        Object[] mine = { team("Player825"), team(ME), name("[Skysplitter]") };
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.attack.mace_smash.item", mine, ME, DISPLAY, 20f));
        Object[] theirs = { team("Player825"), team("Player999"), name("Player767's Mace") };
        assertNull(ClipEventRules.fromMessage(
            "death.attack.mace_smash.item", theirs, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.mace_smash.item", new Object[] { name(ME), name(ME), name("[Skysplitter]") },
            ME, DISPLAY, 20f));
    }

    @Test
    void knockbackFallKillStillCounts() {
        // 26.1.2 CombatTracker.getFallMessage: death.fell.assist "%1$s was doomed to fall by %2$s"
        // and death.fell.finish "%1$s fell too far and was finished by %2$s" name the victim
        // first and the killer second, and add .item when the killer holds a renamed item.
        assertEquals("kill", ClipEventRules.fromMessage("death.fell.assist", PVP, ME, 20f));
        assertEquals("kill", ClipEventRules.fromMessage("death.fell.assist.item", PVP_ITEM, ME, 20f));
        assertEquals("clutch", ClipEventRules.fromMessage("death.fell.finish", PVP, ME, 4f));
        assertEquals("kill", ClipEventRules.fromMessage("death.fell.finish.item", PVP_ITEM, ME, 4.5f));
        Object[] teamArgs = { team("Player825"), team(ME) };
        assertEquals("kill", ClipEventRules.fromMessage("death.fell.assist", teamArgs, ME, DISPLAY, 20f));
        assertEquals("kill", ClipEventRules.fromMessage("death.fell.finish", teamArgs, ME, DISPLAY, 20f));
    }

    @Test
    void namedFallAssistDeathMessageUsesOnlyTheKillerSlot() {
        // CombatTracker.getMessageForAssistedFall checks the killer's main-hand custom_name and
        // switches to death.fell.assist.item ("%1$s was doomed to fall by %2$s using %3$s") with
        // args [victim, killer, item]. A renamed bow must never be read as the killer.
        Object[] mine = { team("Player825"), team(ME), name("[Windforce]") };
        assertEquals("kill", ClipEventRules.fromMessage(
            "death.fell.assist.item", mine, ME, DISPLAY, 20f));
        Object[] theirs = { team("Player825"), team("Player999"), name("Player767's Bow") };
        assertNull(ClipEventRules.fromMessage(
            "death.fell.assist.item", theirs, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.fell.assist.item", new Object[] { name(ME), name(ME), name("[Windforce]") },
            ME, DISPLAY, 20f));
    }

    @Test
    void fallWithoutAKillerIsNotAKill() {
        assertNull(ClipEventRules.fromMessage("death.fell.assist", I_DIED, ME, 20f));
        assertNull(ClipEventRules.fromMessage("death.fell.finish", I_DIED, ME, 0f));
        assertNull(ClipEventRules.fromMessage("death.fell.finish", OTHER_KILL, ME, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.fell.assist", new Object[] { name(ME), name(ME) }, ME, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.fell.accident.generic", new Object[] { name("Player825") }, ME, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.fell.killer", new Object[] { name("Player825") }, ME, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.fell.assist.item", new Object[] { name("Player825") }, ME, 20f));
        assertFalse(ClipEventRules.isFellByKill("death.fell.accident.generic"));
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
    void teamFormattedKillerNameStillCounts() {
        // Scoreboard team prefix/suffix turns the killer argument into "[RED] Player767 [PRO]".
        Object[] args = { team("Player825"), team(ME) };
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player", args, ME, DISPLAY, 20f));
        assertEquals("clutch", ClipEventRules.fromMessage("death.attack.player", args, ME, DISPLAY, 4f));
        // Even without the client's own display name the name leaf still matches.
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player", args, ME, "", 20f));
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player", args, ME, 20f));
        // The client display name alone matches a decorated argument with no profile-name leaf.
        Object[] decorated = { name("Player825"), name(DISPLAY) };
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player", decorated, ME, DISPLAY, 20f));
    }

    @Test
    void playerUuidHoverBeatsTeamDecorationText() {
        // 26.1.2 Entity.getDisplayName() attaches ShowEntity(player UUID). A team prefix is
        // server-chosen text, so a prefix equal to our profile name must not become our identity
        // when the hover names a different entity.
        Set<String> aliases = Set.of(ME, ME + ME);
        Component prefix = Component.empty().append(Component.literal(ME));
        Component victim = withEntityHover(
            prefix.copy().append(Component.literal("PvpVictim")), EntityType.PLAYER, OTHER_ID);
        Component self = withEntityHover(
            prefix.copy().append(Component.literal(ME)), EntityType.PLAYER, SELF_ID);
        Component other = withEntityHover(
            prefix.copy().append(Component.literal("Player999")), EntityType.PLAYER, OTHER_ID);

        // The victim's prefix equals our name, but the victim hover is another player.
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { victim, self }, ME, aliases, 20f, SELF_ID));
        // Another player's prefix equals our name: their hover is not our UUID, so no kill.
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { name("PvpVictim"), other },
            ME, aliases, 20f, SELF_ID));
        // The victim really is us (self UUID), so the decorated killer is still not a kill.
        Component selfVictim = withEntityHover(
            prefix.copy().append(Component.literal("PvpVictim")), EntityType.PLAYER, SELF_ID);
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { selfVictim, other },
            ME, aliases, 20f, SELF_ID));
        // A server-chosen nickname with our hover is still unknown to the client: fail closed.
        Component nicknameSelf = withEntityHover(
            Component.literal("NightOwl"), EntityType.PLAYER, SELF_ID);
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { name("PvpVictim"), nicknameSelf },
            ME, aliases, 20f, SELF_ID));
        // Without a UUID argument the legacy alias fallback is unchanged.
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { name("PvpVictim"), self },
            ME, aliases, 20f));
    }

    @Test
    void uuidPathRequiresWholeDecoratedNameWhenServerDropsHover() {
        // A server plugin can strip Entity.getDisplayName()'s ShowEntity hover while keeping
        // Style.insertion and a scoreboard-team-style prefix/suffix. With the UUID context
        // present, composite text is not decomposed into alias claims: the full rendered name
        // must be a client-known alias and a surviving player marker must still prove identity.
        Component prefixVictim = Component.empty()
            .append(Component.literal(ME))
            .append(Component.literal("PvpVictim"));
        Component bareSelfKiller = Component.empty()
            .append(Component.literal(ME))
            .append(Component.literal(ME));
        Component selfKiller = withInsertion(bareSelfKiller, ME);
        Set<String> prefixAliases = Set.of(ME, ME + ME);
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { prefixVictim, selfKiller },
            ME, prefixAliases, 20f, SELF_ID));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { prefixVictim, bareSelfKiller },
            ME, prefixAliases, 20f, SELF_ID));

        // Suffix collision: "<victim><our name>" must not match through its trailing leaf.
        Component suffixVictim = Component.empty()
            .append(Component.literal("PvpVictim"))
            .append(Component.literal(ME));
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { suffixVictim, selfKiller },
            ME, prefixAliases, 20f, SELF_ID));

        // Prefix+suffix collision: our name on both sides of another player's name.
        Component wrappedVictim = Component.empty()
            .append(Component.literal(ME))
            .append(Component.literal("PvpVictim"))
            .append(Component.literal(ME));
        Component wrappedSelf = withInsertion(Component.empty()
            .append(Component.literal(ME))
            .append(Component.literal(ME))
            .append(Component.literal(ME)), ME);
        Set<String> wrappedAliases = Set.of(ME, ME + ME + ME);
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { wrappedVictim, wrappedSelf },
            ME, wrappedAliases, 20f, SELF_ID));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player",
            new Object[] { wrappedVictim, Component.empty()
                .append(Component.literal(ME))
                .append(Component.literal(ME))
                .append(Component.literal(ME)) },
            ME, wrappedAliases, 20f, SELF_ID));

        // A different player's decorated name is never our kill even when one leaf is us.
        Component otherKiller = Component.empty()
            .append(Component.literal("Player999"))
            .append(Component.literal(ME));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { name("PvpVictim"), otherKiller },
            ME, prefixAliases, 20f, SELF_ID));

        // Positive control: a full team-rendered alias with profile insertion still matches.
        Set<String> teamAliases = Set.of(ME, DISPLAY);
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { team("PvpVictim"), withInsertion(team(ME), ME) },
            ME, teamAliases, 20f, SELF_ID));
    }

    @Test
    void hoverlessArrowSuffixCollisionUsesWholeDecoratedAlias() {
        // 26.1.2 death.attack.arrow passes [victim, shooter]. When a server strips ShowEntity
        // hover and a team suffix equals our profile name, another player's victim name renders
        // as "PvpVictim<me>" while our own killer name renders as "<me><me>". The full rendered
        // killer argument must match a client-known alias; no trailing suffix leaf may match.
        Component victim = Component.empty()
            .append(Component.literal("PvpVictim"))
            .append(Component.literal(ME));
        Component bareSelfKiller = Component.empty()
            .append(Component.literal(ME))
            .append(Component.literal(ME));
        Component selfKiller = withInsertion(bareSelfKiller, ME);
        Set<String> suffixAliases = Set.of(ME, ME + ME);
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.arrow", new Object[] { victim, selfKiller },
            ME, suffixAliases, 20f, SELF_ID));
        assertEquals("clutch", ClipEventRules.fromMessageWithAliases(
            "death.attack.arrow", new Object[] { victim, selfKiller },
            ME, suffixAliases, 4f, SELF_ID));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.arrow", new Object[] { victim, bareSelfKiller },
            ME, suffixAliases, 20f, SELF_ID));

        // Another shooter whose decorated name ends with our name is still not us.
        Component otherKiller = Component.empty()
            .append(Component.literal("Player999"))
            .append(Component.literal(ME));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.arrow", new Object[] { victim, otherKiller },
            ME, suffixAliases, 20f, SELF_ID));

        // If we are the victim, the whole decorated name matches slot 0 and stays a death.
        Component selfVictim = Component.empty()
            .append(Component.literal(ME))
            .append(Component.literal(ME));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.arrow", new Object[] { selfVictim, selfKiller },
            ME, suffixAliases, 20f, SELF_ID));

        // A decorated arrow/weapon item in slot 2 is never the killer; the shooter slot decides.
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.arrow.item", new Object[] { victim, selfKiller, name(ME) },
            ME, suffixAliases, 20f, SELF_ID));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.arrow.item", new Object[] { victim, otherKiller, name(ME) },
            ME, suffixAliases, 20f, SELF_ID));
    }

    @Test
    void hoverlessIndirectMagicRejectsDecoratedNonPlayerSpoofButKeepsRealPlayer() {
        // 26.1.2 Entity.getDisplayName() attaches Style.insertion beside ShowEntity hover:
        // players insert their profile name, non-player entities insert their entity UUID.
        // Strip only the hover (as the Paper fixture does) and a plugin leaves that identity
        // proof intact. Prefix and suffix both equal our profile name, so our display name is
        // "<me><me><me>". A custom-named zombie whose literal name is that full decorated alias
        // kills somebody with death.attack.indirectMagic. Before the fix its full text matches
        // our alias and the non-player hover is gone, so it is falsely credited as our kill.
        String triple = ME + ME + ME;
        Set<String> bothSidesAliases = Set.of(ME, triple);
        Component victim = Component.empty()
            .append(Component.literal(ME))
            .append(Component.literal("PvpVictim"))
            .append(Component.literal(ME));
        Component spoofedZombie = withInsertion(Component.literal(triple), OTHER_ID.toString());
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, spoofedZombie },
            ME, bothSidesAliases, 20f, SELF_ID));
        // The same UUID insertion is found through a wrapper component.
        Component wrappedZombie = Component.empty().append(spoofedZombie);
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, wrappedZombie },
            ME, bothSidesAliases, 4f, SELF_ID));

        // Positive control: a real player killer after hover stripping inserts the profile name.
        Component realPlayer = withInsertion(Component.literal(triple), ME);
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, realPlayer },
            ME, bothSidesAliases, 20f, SELF_ID));
        assertEquals("clutch", ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, realPlayer },
            ME, bothSidesAliases, 4f, SELF_ID));

        // A foreign profile insertion fails closed even when the rendered text collides.
        Component otherPlayer = withInsertion(Component.literal(triple), "Player999");
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, otherPlayer },
            ME, bothSidesAliases, 20f, SELF_ID));
        // If the decorated victim is us, the kill stays a death even with a real killer.
        Component selfVictim = withInsertion(Component.literal(triple), ME);
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { selfVictim, realPlayer },
            ME, bothSidesAliases, 20f, SELF_ID));
        // Bare text with no hover or insertion has no player proof on the UUID path.
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic",
            new Object[] { victim, Component.literal(triple) },
            ME, bothSidesAliases, 20f, SELF_ID));
        // The legacy overload without our UUID keeps the original full-alias fallback.
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic",
            new Object[] { name("PvpVictim"), Component.literal(triple) },
            ME, bothSidesAliases, 20f));
    }

    @Test
    void plainTextHoverlessInsertionlessIndirectMagicSpoofFailsClosed() {
        // A server plugin can flatten the whole death message to unstyled literals. With both
        // ShowEntity hover and Style.insertion gone, a custom-named zombie whose literal name
        // equals the client's full decorated alias is textually indistinguishable from a real
        // player killer. The UUID-aware path must fail closed instead of guessing the kill.
        String triple = ME + ME + ME;
        Set<String> bothSidesAliases = Set.of(ME, triple);
        Component victim = Component.empty()
            .append(Component.literal(ME))
            .append(Component.literal("PvpVictim"))
            .append(Component.literal(ME));
        Component plainZombie = Component.literal(triple);
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, plainZombie },
            ME, bothSidesAliases, 20f, SELF_ID));
        // An insertion equal to a decorated alias is not the profile-name insertion that
        // 26.1.2 Player.getDisplayName() writes; it is not proof of a player killer.
        Component wrongInsertion = withInsertion(Component.literal(triple), triple);
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, wrongInsertion },
            ME, bothSidesAliases, 20f, SELF_ID));

        // Either surviving player marker is enough proof: self player hover or profile insertion.
        Component hoverOnlyPlayer = withEntityHover(
            Component.literal(triple), EntityType.PLAYER, SELF_ID);
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, hoverOnlyPlayer },
            ME, bothSidesAliases, 20f, SELF_ID));
        Component insertionOnlyPlayer = withInsertion(Component.literal(triple), ME);
        assertEquals("clutch", ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, insertionOnlyPlayer },
            ME, bothSidesAliases, 4f, SELF_ID));

        // The legacy overload without our UUID keeps the original text-alias fallback.
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { name("PvpVictim"), plainZombie },
            ME, bothSidesAliases, 20f));
    }

    @Test
    void realMobTridentAndWitchPotionKillsAreNeverCreditedToThePlayer() {
        // Real 26.1.2 combat channels. ThrownTrident.onHitEntity builds
        // damageSources().trident(trident, owner), so a Drowned thrower is the causing entity
        // and death.attack.trident[.item] names entity.minecraft.drowned in slot 1.
        // ThrownSplashPotion / AreaEffectCloud instant damage builds
        // damageSources().indirectMagic(potion, owner); a Witch thrower is the causing entity, so
        // death.attack.indirectMagic and the kill-credit death.attack.magic.player variant both
        // name entity.minecraft.witch in slot 1. Neither may ever become this player's kill.
        Set<String> aliases = Set.of(ME, DISPLAY);
        Component victim = name("PvpVictim");

        // Drowned trident with the real entity description plus UUID insertion.
        Component drowned = withInsertion(
            withEntityHover(Component.translatable("entity.minecraft.drowned"),
                EntityType.DROWNED, OTHER_ID),
            OTHER_ID.toString());
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.trident", new Object[] { victim, drowned }, ME, aliases, 20f, SELF_ID));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.trident.item", new Object[] { victim, drowned, name("Trident") },
            ME, aliases, 4f, SELF_ID));
        // Fixture mode "hover": ShowEntity hover removed, entity UUID insertion remains.
        Component hoverlessDrowned = withInsertion(
            Component.translatable("entity.minecraft.drowned"), OTHER_ID.toString());
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.trident", new Object[] { victim, hoverlessDrowned },
            ME, aliases, 20f, SELF_ID));
        // A drowned renamed to this player's profile name is still a non-player entity.
        Component renamedDrowned = withInsertion(Component.literal(ME), OTHER_ID.toString());
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.trident", new Object[] { victim, renamedDrowned },
            ME, aliases, 20f, SELF_ID));
        // Fully flattened text has no player proof left: fail closed instead of guessing.
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.trident", new Object[] { victim, Component.literal(ME) },
            ME, aliases, 20f, SELF_ID));

        // Positive control: a real player trident keeps both player markers.
        Component playerTrident = withInsertion(
            withEntityHover(Component.literal(ME), EntityType.PLAYER, SELF_ID), ME);
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.trident", new Object[] { victim, playerTrident },
            ME, aliases, 20f, SELF_ID));

        // Witch splash potion: indirectMagic plus the poison/wither kill-credit variant.
        Component witch = withInsertion(
            withEntityHover(Component.translatable("entity.minecraft.witch"),
                EntityType.WITCH, OTHER_ID),
            OTHER_ID.toString());
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, witch },
            ME, aliases, 20f, SELF_ID));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.magic.player", new Object[] { victim, witch },
            ME, aliases, 20f, SELF_ID));
        Component hoverlessWitch = withInsertion(
            Component.translatable("entity.minecraft.witch"), OTHER_ID.toString());
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, hoverlessWitch },
            ME, aliases, 4f, SELF_ID));

        // Positive control: a real player splash potion keeps the profile-name insertion.
        Component playerPotion = withInsertion(
            withEntityHover(Component.literal(ME), EntityType.PLAYER, SELF_ID), ME);
        assertEquals("clutch", ClipEventRules.fromMessageWithAliases(
            "death.attack.indirectMagic", new Object[] { victim, playerPotion },
            ME, aliases, 4f, SELF_ID));
    }

    @Test
    void teamFormattedVictimSelfKillAndOthersAreNotKills() {
        assertNull(ClipEventRules.fromMessage(
            "death.attack.player", new Object[] { team(ME), team("Player825") }, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.arrow", new Object[] { team(ME), team(ME) }, ME, DISPLAY, 0f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.explosion.player", new Object[] { team(ME), team(ME) }, ME, "", 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.player", new Object[] { team("Player825"), team("Player999") }, ME, DISPLAY, 20f));
        assertNull(ClipEventRules.fromMessage(
            "death.attack.lava", new Object[] { team(ME) }, ME, DISPLAY, 20f));
    }

    @Test
    void teamFormattedAdvancementNamesMe() {
        Object[] mine = { team(ME), name("Stone Age") };
        Object[] theirs = { team("Player825"), name("Stone Age") };
        assertEquals("advancement", ClipEventRules.fromMessage("chat.type.advancement.task", mine, ME, DISPLAY, 20f));
        assertEquals("advancement", ClipEventRules.fromMessage("chat.type.advancement.task", mine, ME, 20f));
        assertNull(ClipEventRules.fromMessage("chat.type.advancement.task", theirs, ME, DISPLAY, 20f));
    }

    @Test
    void aServerNicknameNoClientKnowsIsLeftAlone() {
        // A nickname plugin rewrites the server-side display name; the client cannot tell that
        // "닉네임" is this player, so the message is not treated as a kill.
        Object[] args = { name("Player825"), name("닉네임") };
        assertNull(ClipEventRules.fromMessage("death.attack.player", args, ME, DISPLAY, 20f));
    }

    @Test
    void aClientKnownTabListNicknameCountsAsMe() {
        // A nickname plugin can send the nickname through the player-list display name. The
        // death message then carries that nickname instead of the profile name, and the client
        // knows it belongs to this player.
        Set<String> aliases = Set.of("NightOwl", "[VIP] NightOwl");
        Object[] nickname = { name("Player825"), name("NightOwl") };
        assertEquals("kill", ClipEventRules.fromMessageWithAliases(
            "death.attack.player", nickname, ME, aliases, 20f));
        Object[] decorated = {
            team("Player825"),
            Component.empty().append(Component.literal("[VIP] ")).append(Component.literal("NightOwl"))
        };
        assertEquals("clutch", ClipEventRules.fromMessageWithAliases(
            "death.attack.player", decorated, ME, aliases, 4f));
        // A shared rank prefix alone must not turn another player's decorated name into me.
        Object[] otherSamePrefix = {
            team("Player825"),
            Component.empty().append(Component.literal("[VIP] ")).append(Component.literal("Player999"))
        };
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player", otherSamePrefix, ME, aliases, 20f));
        // The same alias identifies me as the victim, so self-kills and somebody else's kill
        // still do not count.
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { name("NightOwl"), name("Player999") }, ME, aliases, 20f));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player", new Object[] { name("Player825"), name("Player999") }, ME, aliases, 20f));
        // Without aliases the nickname remains unknown, preserving the old strict boundary.
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.player", nickname, ME, null, 20f));
    }

    @Test
    void aliasesKeepOnlyTheFullComponentString() {
        Set<String> aliases = new LinkedHashSet<>();
        ClipEventRules.collectAliases(Component.empty()
            .append(Component.literal("[VIP] "))
            .append(Component.literal("NightOwl")), aliases);
        assertTrue(aliases.contains("[VIP] NightOwl"));
        assertFalse(aliases.contains("[VIP] "));
        assertFalse(aliases.contains("NightOwl"));
        assertFalse(aliases.contains(""));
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
        assertFalse(ClipEventRules.matches(new Object[] { name(DISPLAY) }, 0, ME, null));
        assertFalse(ClipEventRules.matches(new Object[] { team("Player825") }, 0, ME, DISPLAY));
        assertFalse(ClipEventRules.matches(new Object[] { Component.translatable("death.attack.player") }, 0, ME, DISPLAY));
    }

    @Test
    void ownerlessBadRespawnPointBadgeIsNeverAKill() {
        // A bed or respawn anchor used in the wrong dimension is an ownerless environmental
        // death. 26.1.2 CombatTracker builds death.attack.badRespawnPoint.message as
        // [victim, wrapInSquareBrackets(Component.translatable(
        // "death.attack.badRespawnPoint.link"))]; the second argument is the localized
        // "Intentional Game Design" link badge (ClickEvent.OpenUrl + HoverEvent.ShowText),
        // never a killer. A server-chosen tab-list display name can render to exactly the
        // same text (the ko_kr client showed "[의도적 게임 설계]"), so the key must never be
        // credited to a player even when it matches one of the client's aliases.
        Component badge = Component.empty()
            .append(Component.literal("["))
            .append(Component.translatable("death.attack.badRespawnPoint.link"))
            .append(Component.literal("]"));
        Set<String> badgeAliases = new LinkedHashSet<>(Set.of(ME, badge.getString()));
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.badRespawnPoint.message",
            new Object[] { name("PvpVictim"), badge }, ME, badgeAliases, 20f));
        // The already-localized literal rendering is rejected the same way.
        Component literalBadge = Component.literal("[의도적 게임 설계]");
        assertNull(ClipEventRules.fromMessageWithAliases(
            "death.attack.badRespawnPoint.message",
            new Object[] { name("PvpVictim"), literalBadge }, ME,
            Set.of("[의도적 게임 설계]"), 4f));
        assertTrue(ClipEventRules.isEnvironmentDeath("death.attack.badRespawnPoint.message"));
        assertFalse(ClipEventRules.isEnvironmentDeath("death.attack.player"));
        assertFalse(ClipEventRules.isEnvironmentDeath("death.fell.assist"));
        // Positive control: a real player killer is still a kill.
        Object[] player = { name("PvpVictim"), withEntityHover(Component.literal(ME), EntityType.PLAYER) };
        assertEquals("kill", ClipEventRules.fromMessage("death.attack.player", player, ME, 20f));
    }

    @Test
    void onlyApprovedServerNoticesMapToKinds() {
        assertEquals("boss", ClipEventRules.fromNotice("boss_kill:fullmoon-clips-e2e"));
        assertEquals("boss", ClipEventRules.fromNotice("boss.1"));
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill"));
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill:Player825", Set.of("Player825")));
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill/Player825", Set.of("Player825")));
        assertEquals("casino", ClipEventRules.fromNotice("casino_win"));
        assertEquals("casino", ClipEventRules.fromNotice("jackpot:100"));
        assertEquals("rare_drop", ClipEventRules.fromNotice("rare_drop:netherite"));
        assertEquals("highlight", ClipEventRules.fromNotice("highlight"));
        assertNull(ClipEventRules.fromNotice("chat:hello"));
        assertNull(ClipEventRules.fromNotice(""));
        assertNull(ClipEventRules.fromNotice(null));
    }

    @Test
    void pvpKillNoticeMustNameThisPlayer() {
        Set<String> aliases = Set.of(ME, DISPLAY);
        // A broadcast notice that names another player must never credit this client.
        assertNull(ClipEventRules.fromNotice("pvp_kill:Player825", aliases));
        assertNull(ClipEventRules.fromNotice("pvp_kill/Player825", aliases));
        assertNull(ClipEventRules.fromNotice("pvp_kill:PvpVictim", Set.of()));
        // Without client-known aliases an attributed notice is unverifiable: reject, never guess.
        assertNull(ClipEventRules.fromNotice("pvp_kill:Player825"));
        // This player's own name and full team-decorated display name are credited.
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill:" + ME, aliases));
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill:" + DISPLAY, aliases));
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill/" + ME, aliases));
        // Leaves of a decorated name are not match keys: a shared prefix or rank alone is not me.
        assertNull(ClipEventRules.fromNotice("pvp_kill:[RED] ", aliases));
        assertNull(ClipEventRules.fromNotice("pvp_kill:Player767", Set.of("Player767 | [RED]")));
        // A bare pvp_kill names nobody and stays a per-player notice.
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill", aliases));
        assertEquals("kill", ClipEventRules.fromNotice("pvp_kill:", aliases));
        // Other approved notices keep their meaning regardless of aliases.
        assertEquals("boss", ClipEventRules.fromNotice("boss_kill:fullmoon-clips-e2e", aliases));
        assertEquals("casino", ClipEventRules.fromNotice("jackpot:100", aliases));
        assertEquals("rare_drop", ClipEventRules.fromNotice("rare_drop:netherite", aliases));
        assertEquals("highlight", ClipEventRules.fromNotice("highlight", aliases));
        assertNull(ClipEventRules.fromNotice("chat:hello", aliases));
        assertNull(ClipEventRules.fromNotice(null, aliases));
    }
}
