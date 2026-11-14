package dev.fullmoon.client.season;

import java.text.NumberFormat;
import java.util.Locale;

import dev.fullmoon.client.network.SeasonProtocol;

/**
 * The words the season screen puts around the server's own. Amounts, names and times arrive
 * finished; what is said here is only which of the server's states a cell or a row is in, in the
 * same phrases the pass's chest menu uses, so the two read as one pass.
 *
 * <p>Every phrase is a lang key resolved through a {@link Words} table — the game's language in
 * the renderer, the lang resource itself in tests — so the copy never spells a player-facing
 * word of its own.
 */
public final class SeasonCopy {
    private SeasonCopy() {}

    /** A lang table: what a key says, with its placeholders filled. */
    @FunctionalInterface
    public interface Words {
        String get(String key, Object... args);
    }

    public static String tab(Words tr, SeasonProtocol.Tab tab) {
        return switch (tab) {
            case TRACK -> tr.get("fullmoon.season.tab.rewards");
            case MISSIONS -> tr.get("fullmoon.season.tab.missions");
            case PLUS -> tr.get("fullmoon.season.word.plus");
        };
    }

    public static String track(Words tr, SeasonProtocol.Track track) {
        return track == SeasonProtocol.Track.FREE ? tr.get("fullmoon.season.track.free")
            : tr.get("fullmoon.season.word.plus");
    }

    /**
     * The header's context. {@code endsIn} arrives with the phase's own wording in it — the
     * server names the phase and the time together — so it is presented unchanged; the one
     * client-owned line is the closed state that outlives the server's countdown.
     */
    public static String context(Words tr, SeasonProtocol.Season season) {
        if (season.phase() == SeasonProtocol.Phase.ENDED) {
            return tr.get("fullmoon.season.context.ended");
        }
        return season.endsIn();
    }

    /** What a reward is, for the line under the track: a title is said to be one, a cosmetic too. */
    public static String kind(Words tr, SeasonProtocol.Reward reward) {
        return switch (reward.kind()) {
            case WON -> tr.get("fullmoon.season.kind.currency");
            case TITLE -> tr.get("fullmoon.season.kind.title");
            case COSMETIC -> tr.get("fullmoon.season.kind.cosmetic");
        };
    }

    /** The short word a cell shows when the reward's own name is wider than the cell. */
    public static String shortKind(Words tr, SeasonProtocol.Reward reward) {
        return switch (reward.kind()) {
            case WON -> reward.label();
            case TITLE -> tr.get("fullmoon.season.short.title");
            case COSMETIC -> tr.get("fullmoon.season.short.cosmetic");
        };
    }

    /**
     * Where a cell stands, said for the line under the track. {@code xpLeft} is how much more the
     * player needs to reach the cell's level; it is only said while the season still pays. Once
     * the claim window has closed, a locked cell is closed by the calendar, not by the level.
     */
    public static String status(
            Words tr, SeasonProtocol.Reward reward, int level, long xpLeft, String point,
            SeasonProtocol.Phase phase) {
        boolean claimOpen = phase != SeasonProtocol.Phase.ENDED;
        return switch (reward.status()) {
            case CLAIMED -> tr.get("fullmoon.season.status.claimed");
            case CLAIMABLE -> !claimOpen ? tr.get("fullmoon.season.status.window_closed")
                : tr.get("fullmoon.season.status.ready");
            case LOCKED -> !claimOpen ? tr.get("fullmoon.season.status.window_closed")
                : xpLeft > 0
                    ? tr.get("fullmoon.season.status.locked", level, number(xpLeft), point)
                    : tr.get("fullmoon.season.status.locked.level", level);
            case PLUS_LOCKED -> !claimOpen ? tr.get("fullmoon.season.status.window_closed")
                : tr.get("fullmoon.season.status.plus_locked");
            case PENDING -> claimOpen ? tr.get("fullmoon.season.status.pending")
                : tr.get("fullmoon.season.status.window_closed");
        };
    }

    /** {@code 12 / 32}, with the thousands grouped and the server's own unit after the goal. */
    public static String count(long progress, long goal, String unit) {
        return number(progress) + " / " + number(goal) + unit;
    }

    /** {@code +40 XP}, in the season point's current name. */
    public static String reward(int xp, String point) {
        return "+" + number(xp) + " " + point;
    }

    /** {@code 95 / 147 XP}: the way to the next level. */
    public static String toNext(long into, long step, String point) {
        return number(into) + " / " + number(step) + " " + point;
    }

    public static String number(long value) {
        return NumberFormat.getIntegerInstance(Locale.ROOT).format(value);
    }

    /** A season mission's stage: the one the player is working on, of how many there are. */
    public static String stage(Words tr, int tier, int tiers) {
        return tr.get("fullmoon.season.mission.stage", Math.min(tier + 1, tiers), tiers);
    }

    /** What the missions page says about a mission that cannot be tracked, or empty when it can be or is done. */
    public static String untrackable(Words tr, SeasonProtocol.Mission mission, boolean plus) {
        if (mission.done() || mission.trackable()) {
            return "";
        }
        if (mission.plusExtra() && !plus) {
            return tr.get("fullmoon.season.mission.plus_required");
        }
        if (mission.discord()) {
            return tr.get("fullmoon.season.mission.discord");
        }
        return tr.get("fullmoon.season.mission.wild");
    }
}
