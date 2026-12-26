package dev.fullmoon.client;

import net.minecraft.network.chat.Component;

/** Pure clip-event rules, kept free of client state so the JUnit suite can pin them. */
public final class ClipEventRules {
    private ClipEventRules() {}

    /**
     * Classifies a game (system chat) message. Only messages that name this player count. A
     * death message is a kill only when this player is the killer and somebody else died: dying
     * to your own arrow, TNT or fire is a death, never a kill.
     */
    public static String fromMessage(String key, Object[] args, String me, float health) {
        if (key == null || args == null || me == null) return null;
        if (key.startsWith("chat.type.advancement.")) {
            return matches(args, 0, me) ? "advancement" : null;
        }
        if (key.startsWith("death.attack.")) {
            if (matches(args, 0, me)) return null;
            if (!matches(args, 1, me)) return null;
            return health <= 4 ? "clutch" : "kill";
        }
        return null;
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
        if (args == null || args.length <= slot) return false;
        return name.equals(args[slot] instanceof Component c ? c.getString() : args[slot]);
    }
}
