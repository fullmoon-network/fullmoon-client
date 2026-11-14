package dev.fullmoon.client.season;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import dev.fullmoon.client.network.SeasonProtocol;

import org.junit.jupiter.api.Test;

/**
 * The copy's words come from a lang table handed in, so the phrases are checked against the
 * resources themselves — English and Korean — with no global language state to set or undo.
 */
final class SeasonCopyTest {
    private static final SeasonCopy.Words EN = SeasonLang.table("/assets/fullmoon/lang/en_us.json");
    private static final SeasonCopy.Words KO = SeasonLang.table("/assets/fullmoon/lang/ko_kr.json");

    @Test
    void theHeaderPresentsTheServersCountdownUnchanged() {
        // The producer names the phase inside endsIn itself; the client adds nothing to it.
        assertEquals("3 days", SeasonCopy.context(EN, season(SeasonProtocol.Phase.UPCOMING, "3 days")));
        assertEquals("17 days left", SeasonCopy.context(EN, season(SeasonProtocol.Phase.LIVE, "17 days left")));
        assertEquals("2 days left", SeasonCopy.context(EN, season(SeasonProtocol.Phase.CLAIM, "2 days left")));
        assertEquals("Season ended", SeasonCopy.context(EN, season(SeasonProtocol.Phase.ENDED, "2 days left")));
        assertEquals("", SeasonCopy.context(EN, season(SeasonProtocol.Phase.LIVE, "")));
        assertEquals("시즌 종료", SeasonCopy.context(KO, season(SeasonProtocol.Phase.ENDED, "2 days left")));
    }

    @Test
    void aCellSaysWhichOfTheServersStatesItIsIn() {
        SeasonProtocol.Phase live = SeasonProtocol.Phase.LIVE;
        assertEquals("Claimed", SeasonCopy.status(EN, reward(SeasonProtocol.Status.CLAIMED), 3, 0, "XP", live));
        assertEquals("Ready to claim",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.CLAIMABLE), 3, 0, "XP", live));
        assertEquals("Unlocks at level 30 · 1,204 XP to go",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.LOCKED), 30, 1_204, "XP", live));
        assertEquals("Unlocks at level 30",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.LOCKED), 30, 0, "XP", live));
        assertEquals("Plus unlocks this reward",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.PLUS_LOCKED), 3, 0, "XP", live));
        assertEquals("Daily limit reached; claimable when it resets",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.PENDING), 3, 0, "XP", live));
    }

    @Test
    void aCellSaysTheSameInKorean() {
        SeasonProtocol.Phase live = SeasonProtocol.Phase.LIVE;
        assertEquals("받음", SeasonCopy.status(KO, reward(SeasonProtocol.Status.CLAIMED), 3, 0, "XP", live));
        assertEquals("레벨 30 해금 · 1,204 틔빛 남음",
            SeasonCopy.status(KO, reward(SeasonProtocol.Status.LOCKED), 30, 1_204, "틔빛", live));
        assertEquals("플러스로 해금되는 보상",
            SeasonCopy.status(KO, reward(SeasonProtocol.Status.PLUS_LOCKED), 3, 0, "XP", live));
    }

    @Test
    void afterTheClaimWindowALockedCellIsClosedByTheCalendar() {
        SeasonProtocol.Phase ended = SeasonProtocol.Phase.ENDED;
        assertEquals("Claim window closed",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.LOCKED), 30, 1_204, "XP", ended));
        assertEquals("Claim window closed",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.LOCKED), 3, 0, "XP", ended));
        assertEquals("Claim window closed",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.PLUS_LOCKED), 3, 0, "XP", ended));
        assertEquals("Claimed", SeasonCopy.status(EN, reward(SeasonProtocol.Status.CLAIMED), 3, 0, "XP", ended));
        // Even a stale claimable flag cannot advertise a claim the window cannot honour.
        assertEquals("Claim window closed",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.CLAIMABLE), 3, 0, "XP", ended));
        assertEquals("Claim window closed",
            SeasonCopy.status(EN, reward(SeasonProtocol.Status.PENDING), 3, 0, "XP", ended));
        assertEquals("받기 기간 종료",
            SeasonCopy.status(KO, reward(SeasonProtocol.Status.CLAIMABLE), 3, 0, "XP", ended));
    }

    @Test
    void figuresAreGroupedAndThePointIsTheServersWord() {
        assertEquals("1,530 / 6,000 units", SeasonCopy.count(1_530, 6_000, " units"));
        assertEquals("+40 Moonlight", SeasonCopy.reward(40, "Moonlight"));
        assertEquals("95 / 147 XP", SeasonCopy.toNext(95, 147, "XP"));
        assertEquals("Stage 1 / 3", SeasonCopy.stage(EN, 0, 3));
        assertEquals("Stage 3 / 3", SeasonCopy.stage(EN, 3, 3));
        assertEquals("단계 2 / 3", SeasonCopy.stage(KO, 1, 3));
    }

    @Test
    void rewardKindsAndTabsHaveTheirWords() {
        assertEquals("Currency", SeasonCopy.kind(EN, reward(SeasonProtocol.Status.CLAIMED)));
        assertEquals("5,000 units", SeasonCopy.shortKind(EN, reward(SeasonProtocol.Status.CLAIMED)));
        assertEquals("재화", SeasonCopy.kind(KO, reward(SeasonProtocol.Status.CLAIMED)));
        SeasonProtocol.Reward skin = new SeasonProtocol.Reward(SeasonProtocol.Kind.COSMETIC, "Moonlight Pickaxe",
            "minecraft:iron_pickaxe", SeasonProtocol.Status.LOCKED, "", "moonlight_pickaxe",
            "fullmoon.skin.moonlight_pickaxe.1");
        assertEquals("Growing cosmetic", SeasonCopy.kind(EN, skin));
        assertEquals("Cosmetic", SeasonCopy.shortKind(EN, skin));
        assertEquals("성장 외형", SeasonCopy.kind(KO, skin));
        assertEquals("Missions", SeasonCopy.tab(EN, SeasonProtocol.Tab.MISSIONS));
        assertEquals("미션", SeasonCopy.tab(KO, SeasonProtocol.Tab.MISSIONS));
        assertEquals("Plus", SeasonCopy.track(EN, SeasonProtocol.Track.PLUS));
        assertEquals("플러스", SeasonCopy.track(KO, SeasonProtocol.Track.PLUS));
        assertEquals("Free", SeasonCopy.track(EN, SeasonProtocol.Track.FREE));
        assertEquals("무료", SeasonCopy.track(KO, SeasonProtocol.Track.FREE));
    }

    @Test
    void anUntrackableMissionSaysWhereItMoves() {
        assertEquals("", SeasonCopy.untrackable(EN, mission(false, false, true, false), false));
        assertEquals("", SeasonCopy.untrackable(EN, mission(true, false, false, false), false));
        assertEquals("Available with Plus", SeasonCopy.untrackable(EN, mission(false, true, false, false), false));
        assertEquals("Runs in Discord · link your Minecraft account",
            SeasonCopy.untrackable(EN, mission(false, false, false, true), true));
        assertEquals("Progresses in the wild", SeasonCopy.untrackable(EN, mission(false, true, false, false), true));
        assertEquals("플러스 필요", SeasonCopy.untrackable(KO, mission(false, true, false, false), false));
        assertEquals("야외에서 진행", SeasonCopy.untrackable(KO, mission(false, true, false, false), true));
    }

    @Test
    void aSeasonWithoutAPhaseIsRejectedAtConstruction() {
        assertThrows(NullPointerException.class,
            () -> new SeasonProtocol.Season("s1", "Season 1", null, "", ""));
    }


    private static SeasonProtocol.Season season(SeasonProtocol.Phase phase, String endsIn) {
        return new SeasonProtocol.Season("s1", "Season 1", phase, endsIn, "");
    }

    private static SeasonProtocol.Reward reward(SeasonProtocol.Status status) {
        return new SeasonProtocol.Reward(SeasonProtocol.Kind.WON, "5,000 units", "minecraft:gold_nugget",
            status, "", "", "");
    }

    private static SeasonProtocol.Mission mission(boolean done, boolean plusExtra, boolean trackable, boolean discord) {
        return new SeasonProtocol.Mission("m", "Mission", "minecraft:coal", 1, 10, " units", 30, 0, 1, done,
            plusExtra, false, trackable, discord);
    }
}
