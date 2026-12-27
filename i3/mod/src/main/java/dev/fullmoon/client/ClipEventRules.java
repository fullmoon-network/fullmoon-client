package dev.fullmoon.client;

import net.minecraft.network.chat.Component;
import net.minecraft.network.chat.contents.PlainTextContents;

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
        if (key == null || args == null || me == null) return null;
        if (key.startsWith("chat.type.advancement.")) {
            return matches(args, 0, me, displayName) ? "advancement" : null;
        }
        if (key.startsWith("death.attack.") || isFellByKill(key)) {
            if (matches(args, 0, me, displayName)) return null;
            if (!matches(args, 1, me, displayName)) return null;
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

    /** Only accepted server notices; never inspect players' free-form chat. */
    public static String fromNotice(String id) {
        if (id == null) return null;
        return switch (id.split("[.:/]", 2)[0]) {
            case "boss", "boss_kill" -> "boss";
            case "casino_win", "jackpot" -> "casino";
            case "rare_drop" -> "rare_drop";
            case "pvp_kill" -> "kill";
            case "highlight" -> "highlight";
            default -> null;
        };
    }

    static boolean matches(Object[] args, int slot, String name) {
        return matches(args, slot, name, "");
    }

    static boolean matches(Object[] args, int slot, String name, String displayName) {
        if (args == null || args.length <= slot) return false;
        return names(args[slot], name, displayName);
    }

    /**
     * True when the argument names this player: the profile name, the client's own display name
     * (team prefix, suffix and colour included), or one plain-text leaf of the argument. The
     * death message is built from {@code Player.getDisplayName()}, so a team-formatted killer is
     * a component of prefix + name + suffix whose string is no longer the profile name.
     */
    private static boolean names(Object arg, String name, String displayName) {
        if (name.equals(arg)) return true;
        if (!(arg instanceof Component component)) return false;
        String text = component.getString();
        if (name.equals(text)) return true;
        if (displayName != null && !displayName.isEmpty() && displayName.equals(text)) return true;
        return hasLeaf(component, name);
    }

    private static boolean hasLeaf(Component component, String name) {
        if (component.getContents() instanceof PlainTextContents plain
            && name.equals(plain.text())) {
            return true;
        }
        for (Component sibling : component.getSiblings()) {
            if (hasLeaf(sibling, name)) return true;
        }
        return false;
    }
}
