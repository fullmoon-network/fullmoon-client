package dev.fullmoon.client;

import java.util.LinkedHashSet;
import java.util.Set;
import java.util.UUID;

import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.HoverEvent;
import net.minecraft.network.chat.contents.PlainTextContents;
import net.minecraft.network.chat.contents.TranslatableContents;
import net.minecraft.world.entity.EntityType;

/** Pure clip-event rules, kept free of client state so the JUnit suite can pin them. */
public final class ClipEventRules {
    private ClipEventRules() {}

    /**
     * Classifies a game (system chat) message. Only messages that name this player count. A
     * death message is a kill only when this player is the killer and somebody else died: dying
     * to your own arrow, TNT or fire is a death, never a kill.
     */
    public static String fromMessage(String key, Object[] args, String me, float health) {
        return fromMessage(key, args, me, "", health);
    }

    /**
     * Same as {@link #fromMessage(String, Object[], String, float)} plus the client's own display
     * name. On a server with scoreboard teams the death message names the killer with the team
     * prefix and suffix ("[RED] Player974 [PRO]"), never with the bare profile name.
     */
    public static String fromMessage(
        String key, Object[] args, String me, String displayName, float health) {
        if (me == null) return null;
        Set<String> aliases = new LinkedHashSet<>();
        addAlias(aliases, displayName);
        return fromMessageWithAliases(key, args, me, aliases, health);
    }

    /**
     * Same as {@link #fromMessage(String, Object[], String, String, float)} plus every alias the
     * client knows for this player. A nickname plugin can advertise its nickname through the
     * player-list display name, while the death message uses that nickname instead of the profile
     * name. Without a client-known alias an arbitrary nickname stays unmatched.
     */
    public static String fromMessageWithAliases(
        String key, Object[] args, String me, Set<String> aliases, float health) {
        return fromMessageWithAliases(key, args, me, aliases, health, null);
    }

    /**
     * Same as {@link #fromMessageWithAliases(String, Object[], String, Set, float)} plus this
     * player's entity UUID. In 26.1.2 every {@code Entity.getDisplayName()} component carries a
     * {@code ShowEntity} hover with the entity UUID. When that hover is present it is
     * authoritative: a server-chosen team prefix or suffix that happens to equal this player's
     * name must neither hide our real kill nor make somebody else look like us. If a server
     * plugin strips the hover, a composite argument is still compared by its full rendered
     * string, never by individual decoration leaves, so the same collision cannot return.
     * The companion {@code Style.insertion} survives hover-only stripping: 26.1.2 players insert
     * their profile name while non-player entities insert their entity UUID, so a custom-named
     * mob whose literal name equals our whole decorated alias is still rejected. If a server
     * strips both the hover and insertion down to bare text, a kill is not credited without
     * player proof: a literal alias is indistinguishable from a renamed mob or projectile.
     */
    public static String fromMessageWithAliases(
        String key, Object[] args, String me, Set<String> aliases, float health, UUID selfId) {
        if (key == null || args == null || me == null) return null;
        Set<String> names = new LinkedHashSet<>();
        addAlias(names, me);
        if (aliases != null) {
            for (String alias : aliases) addAlias(names, alias);
        }
        if (key.startsWith("chat.type.advancement.")) {
            return matches(args, 0, names, selfId) ? "advancement" : null;
        }
        if (key.startsWith("death.attack.") || isFellByKill(key)) {
            if (isEnvironmentDeath(key)) return null;
            // A dispenser projectile has no player owner, so 26.1.2 puts the direct
            // entity's display name in slot 1. That is a vanilla entity.translation
            // component (entity.minecraft.arrow -> "Arrow"), not a player display name.
            // A custom-named lingering potion cloud can even replace that translation
            // with a literal player name while keeping its non-player entity hover. Reject
            // both shapes structurally so a client literally named "Arrow" or a cloud
            // named after this player cannot claim an ownerless trap kill.
            if (matches(args, 0, names, selfId)) return null;
            if (isNonPlayerEntity(args)) return null;
            if (!matches(args, 1, names, selfId)) return null;
            // With our entity UUID available, never infer a kill from a bare literal:
            // a custom-named mob/arrow/cloud can render exactly like our full alias when
            // the server strips both ShowEntity hover and Style.insertion. Require either
            // our player hover or the profile-name insertion written by Player.getDisplayName().
            if (selfId != null && !hasPlayerKillerProof(args[1], selfId, me)) return null;
            return health <= 4 ? "clutch" : "kill";
        }
        return null;
    }

    /**
     * Knockback kills: an arrow, trident or melee hit that knocks somebody off a ledge is not
     * announced as {@code death.attack.*}. 26.1.2 {@code CombatTracker.getFallMessage} uses
     * {@code death.fell.assist} ("%1$s was doomed to fall by %2$s") or {@code death.fell.finish}
     * ("%1$s fell too far and was finished by %2$s") with the same victim-then-killer argument
     * order, plus a {@code .item} variant when the killer's held item has a custom name.
     * {@code death.fell.accident.*} and {@code death.fell.killer} never name a killer.
     */
    static boolean isFellByKill(String key) {
        return switch (key) {
            case "death.fell.assist", "death.fell.assist.item",
                 "death.fell.finish", "death.fell.finish.item" -> true;
            default -> false;
        };
    }

    /**
     * Ownerless environmental deaths whose second argument is a badge, not a killer.
     * 26.1.2 {@code CombatTracker.getDeathMessage} builds
     * {@code death.attack.badRespawnPoint.message} for INTENTIONAL_GAME_DESIGN damage (a bed
     * or respawn anchor used in the wrong dimension) as
     * {@code [victim, wrapInSquareBrackets(Component.translatable(
     * "death.attack.badRespawnPoint.link"))]}. The square-bracketed link badge is rendered
     * in the client's own locale and carries a bug-tracker click event, never an entity
     * name, yet a server-chosen tab-list display name can render to exactly that text.
     */
    static boolean isEnvironmentDeath(String key) {
        return "death.attack.badRespawnPoint.message".equals(key);
    }

    /** Only accepted server notices; never inspect players' free-form chat. */
    public static String fromNotice(String id) {
        return fromNotice(id, null);
    }

    /**
     * Same as {@link #fromNotice(String)} plus every alias the client knows for this player.
     * A server that broadcasts {@code pvp_kill:<killer>} reaches every client, so the suffix is
     * credited only when it is one of this player's own names (the profile name, the rendered
     * display name or the player-list display name). A suffix naming somebody else is ignored
     * rather than credited. A bare {@code pvp_kill} names nobody and stays a per-player notice,
     * and without client-known aliases an attributed notice is rejected rather than guessed.
     */
    public static String fromNotice(String id, Set<String> aliases) {
        if (id == null) return null;
        String[] parts = id.split("[.:/]", 2);
        return switch (parts[0]) {
            case "boss", "boss_kill" -> "boss";
            case "casino_win", "jackpot" -> "casino";
            case "rare_drop" -> "rare_drop";
            case "pvp_kill" -> parts.length < 2 || parts[1].isBlank()
                ? "kill"
                : aliases != null && aliases.contains(parts[1]) ? "kill" : null;
            case "highlight" -> "highlight";
            default -> null;
        };
    }

    static boolean matches(Object[] args, int slot, String name) {
        if (name == null) return false;
        Set<String> aliases = new LinkedHashSet<>();
        addAlias(aliases, name);
        return matches(args, slot, aliases);
    }

    static boolean matches(Object[] args, int slot, String name, String displayName) {
        if (name == null) return false;
        Set<String> aliases = new LinkedHashSet<>();
        addAlias(aliases, name);
        addAlias(aliases, displayName);
        return matches(args, slot, aliases);
    }

    static boolean matches(Object[] args, int slot, Set<String> aliases) {
        return matches(args, slot, aliases, null);
    }

    static boolean matches(Object[] args, int slot, Set<String> aliases, UUID selfId) {
        if (args == null || args.length <= slot || aliases == null || aliases.isEmpty()) return false;
        return names(args[slot], aliases, selfId);
    }

    /**
     * Adds a full player-name component string as an alias. Its leaves are deliberately not
     * promoted: a shared team prefix or rank decoration must never become a match key on its own.
     */
    static void collectAliases(Component component, Set<String> out) {
        if (component == null || out == null) return;
        addAlias(out, component.getString());
    }

    private static boolean isNonPlayerEntity(Object[] args) {
        return args != null
            && args.length > 1
            && args[1] instanceof Component component
            && (isEntityDescription(component) || hasNonPlayerHover(component));
    }

    private static boolean isEntityDescription(Component component) {
        if (component.getContents() instanceof TranslatableContents translated) {
            if (translated.getKey().startsWith("entity.minecraft.")) return true;
            // Plugins wrap an entity name in another translation ("%s", "chat.square_brackets",
            // ...); the entity key then lives in the format arguments, not in a sibling.
            for (Object arg : translated.getArgs()) {
                if (arg instanceof Component nested && isEntityDescription(nested)) return true;
            }
        }
        for (Component sibling : component.getSiblings()) {
            if (isEntityDescription(sibling)) return true;
        }
        return false;
    }

    private static boolean hasNonPlayerHover(Component component) {
        if (component.getStyle().getHoverEvent() instanceof HoverEvent.ShowEntity show) {
            EntityType<?> type = show.entity().type;
            String descriptionId = type == null ? null : type.getDescriptionId();
            if (isNonPlayerDescriptionId(descriptionId)) return true;
        }
        if (component.getContents() instanceof TranslatableContents translated) {
            for (Object arg : translated.getArgs()) {
                if (arg instanceof Component nested && hasNonPlayerHover(nested)) return true;
            }
        }
        for (Component sibling : component.getSiblings()) {
            if (hasNonPlayerHover(sibling)) return true;
        }
        return false;
    }

    /** Pure predicate so the JUnit suite can pin it without bootstrapping registries. */
    static boolean isNonPlayerDescriptionId(String descriptionId) {
        return !"entity.minecraft.player".equals(descriptionId);
    }

    private static boolean names(Object arg, Set<String> aliases, UUID selfId) {
        if (arg instanceof Component component) {
            UUID hovered = hoveredPlayerId(component);
            if (selfId != null) {
                if (hovered != null && !hovered.equals(selfId)) return false;
                // Do not decompose a composite display name into leaf aliases when the
                // caller supplied our entity UUID. A server-chosen prefix or suffix can
                // equal our name while the rendered player is somebody else, and a plugin
                // can strip the ShowEntity hover. Only the full rendered argument that is
                // already known to belong to this player may identify us.
                if (!aliases.contains(component.getString())) return false;
                // 26.1.2 Entity.getDisplayName() writes a second identity marker beside the
                // hover: players insert their profile name while non-player entities insert
                // their entity UUID. A hover-only stripper leaves it in place. Require any
                // surviving insertion to be one of our known names, otherwise a custom-named
                // zombie/arrow/cloud rendering as our full alias would still spoof a kill.
                String insertion = firstInsertion(component);
                return insertion == null || aliases.contains(insertion);
            }
            return containsName(component, aliases);
        }
        return arg instanceof String text && aliases.contains(text);
    }

    /**
     * A 26.1.2 player display name proves identity either through its ShowEntity(player UUID)
     * hover or through Player.decorateDisplayNameComponent's profile-name insertion. With
     * both stripped there is no way to distinguish a real player killer from a renamed mob.
     */
    private static boolean hasPlayerKillerProof(Object arg, UUID selfId, String me) {
        if (!(arg instanceof Component component)) return false;
        UUID hovered = hoveredPlayerId(component);
        if (hovered != null) return hovered.equals(selfId);
        String insertion = firstInsertion(component);
        return insertion != null && insertion.equals(me);
    }

    /**
     * The first Style.insertion in root-first order. 26.1.2 puts the profile name on player
     * display names and the entity UUID on non-player display names. Root-first matters: a
     * custom name's own style is cleared by Entity.getName(), while the display-name wrapper
     * owns the authoritative insertion.
     */
    private static String firstInsertion(Component component) {
        String insertion = component.getStyle().getInsertion();
        if (insertion != null) return insertion;
        if (component.getContents() instanceof TranslatableContents translated) {
            for (Object arg : translated.getArgs()) {
                if (arg instanceof Component nested) {
                    String found = firstInsertion(nested);
                    if (found != null) return found;
                }
            }
        }
        for (Component sibling : component.getSiblings()) {
            String found = firstInsertion(sibling);
            if (found != null) return found;
        }
        return null;
    }

    /** The player UUID attached by 26.1.2 Entity.getDisplayName(), when present. */
    private static UUID hoveredPlayerId(Component component) {
        if (component.getStyle().getHoverEvent() instanceof HoverEvent.ShowEntity show
            && show.entity() != null
            && show.entity().type != null
            && "entity.minecraft.player".equals(show.entity().type.getDescriptionId())
            && show.entity().uuid != null) {
            return show.entity().uuid;
        }
        if (component.getContents() instanceof TranslatableContents translated) {
            for (Object arg : translated.getArgs()) {
                if (arg instanceof Component nested) {
                    UUID found = hoveredPlayerId(nested);
                    if (found != null) return found;
                }
            }
        }
        for (Component sibling : component.getSiblings()) {
            UUID found = hoveredPlayerId(sibling);
            if (found != null) return found;
        }
        return null;
    }

    private static boolean containsName(Component component, Set<String> aliases) {
        if (aliases.contains(component.getString())) return true;
        if (component.getContents() instanceof PlainTextContents plain
            && aliases.contains(plain.text())) {
            return true;
        }
        for (Component sibling : component.getSiblings()) {
            if (containsName(sibling, aliases)) return true;
        }
        return false;
    }

    private static void addAlias(Set<String> out, String alias) {
        if (alias != null && !alias.isBlank()) out.add(alias);
    }
}
