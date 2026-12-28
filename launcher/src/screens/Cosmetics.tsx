import { useMemo, useState } from "react";
import { Icon } from "../components/Icon";
import { Empty, Segmented } from "../components/ui";
import Skin2D from "../widgets/Skin2D";
import type { Cosmetic, CosmeticSlot } from "../core/bindings";
import { useStore } from "../state/store";
import { useT } from "../i18n";

function rarityClass(r: string): string {
  return `rarity-${r}`;
}

/* What the mod can actually draw. A slot that reaches the game is equippable;
   the rest stay browsable and say so, because a loadout the game ignores is a
   promise the client does not keep. */
const RENDERS: Record<CosmeticSlot, boolean> = { cape: true, wings: false, trail: false };

export function CosmeticsScreen() {
  const { activeAccount, cosmetics, loadout, equip, toast } = useStore();
  const { t } = useT();
  const [slotFilter, setSlotFilter] = useState<CosmeticSlot>("cape");

  const filtered = useMemo(() => cosmetics.filter((c) => c.slot === slotFilter), [cosmetics, slotFilter]);
  const equippedCape = useMemo(
    () => cosmetics.find((c) => c.id === loadout?.cape) ?? null,
    [cosmetics, loadout],
  );

  const equipItem = (item: Cosmetic) => {
    if (!RENDERS[item.slot]) {
      toast("info", t("cosmetics.notYetToast", { slot: t(`cosmetics.${item.slot}`) }));
      return;
    }
    const isEquipped = loadout?.[item.slot] === item.id;
    void equip(item.slot, isEquipped ? null : item.id);
  };

  if (!activeAccount) {
    return (
      <div className="screen-pad">
        <Empty icon="feather" title={t("accounts.add")} hint={t("cosmetics.perAccount")} />
      </div>
    );
  }

  const slots: CosmeticSlot[] = ["cape", "wings", "trail"];

  return (
    <div className="screen-pad">
      <div className="cos-layout">
        {/* loadout column */}
        <section className="cos-slots">
          <h2 className="cos-col-title">{t("cosmetics.loadout")}</h2>
          {slots.map((slot) => {
            const item = cosmetics.find((c) => c.id === loadout?.[slot]) ?? null;
            return (
              /* the slot is a group of two real buttons — selecting the slot and
                 unequipping the item are different acts and get different targets */
              <div
                key={slot}
                className={`cos-slot card ${slotFilter === slot ? "active" : ""} ${item ? rarityClass(item.rarity) : ""}`}
              >
                <button
                  className="cos-slot-main"
                  onClick={() => setSlotFilter(slot)}
                  aria-pressed={slotFilter === slot}
                >
                  <span className="cos-slot-icon" style={item ? { "--h": item.hue } : undefined}>
                    <Icon name={slot === "cape" ? "layers" : slot === "wings" ? "feather" : "zap"} size={17} />
                  </span>
                  <span className="cos-slot-meta">
                    <em>{t(`cosmetics.${slot}`)}</em>
                    <strong className={RENDERS[slot] ? "" : "cos-slot-soon"}>
                      {RENDERS[slot] ? (item ? item.name : t("cosmetics.empty")) : t("cosmetics.notYet")}
                    </strong>
                  </span>
                </button>
                {item && (
                  <button
                    className="cos-unequip"
                    title={t("cosmetics.unequip")}
                    aria-label={t("cosmetics.unequip")}
                    onClick={() => void equip(slot, null)}
                  >
                    <Icon name="x" size={13} />
                  </button>
                )}
              </div>
            );
          })}

          {/* preview stage — the cape side: the one view where an equipped
              cape is actually visible */}
          <div className="cos-stage card">
            <div className="cos-figure">
              <Skin2D
                skin={activeAccount.skinUrl ?? "/skins/blackcow.png"}
                cape={equippedCape?.capeUrl ?? null}
                view="back"
                scale={10}
                label={activeAccount.username}
              />
            </div>
          </div>
        </section>

        {/* catalog */}
        <section className="cos-catalog">
          <Segmented
            options={slots.map((s) => ({ value: s, label: t(`cosmetics.${s}`) }))}
            value={slotFilter}
            onChange={setSlotFilter}
          />
          {!RENDERS[slotFilter] && (
            <div className="cos-soon">
              <Icon name="info" size={15} />
              <div>
                <strong>{t("cosmetics.notYetTitle", { slot: t(`cosmetics.${slotFilter}`) })}</strong>
                <span>{t("cosmetics.notYetHint")}</span>
              </div>
            </div>
          )}
          <div className="cos-grid stagger">
            {filtered.map((item) => {
              const equipped = loadout?.[item.slot] === item.id;
              const renders = RENDERS[item.slot];
              return (
                <button
                  key={item.id}
                  className={`cos-item card ${rarityClass(item.rarity)} ${equipped ? "equipped" : ""} ${renders ? "" : "unbuilt"}`}
                  onClick={() => equipItem(item)}
                >
                  <span className="cos-swatch" style={{ "--h": item.hue }}>
                    {item.capeUrl ? (
                      <span className="cos-cape" style={{ backgroundImage: `url(${item.capeUrl})` }} />
                    ) : (
                      <span className="cos-glyph">
                        <Icon name={item.slot === "wings" ? "feather" : "zap"} size={30} strokeWidth={1.3} />
                      </span>
                    )}
                    {equipped && (
                      <span className="cos-equipped-mark">
                        <Icon name="check" size={12} strokeWidth={2.4} />
                      </span>
                    )}
                  </span>
                  <span className="cos-item-meta">
                    <strong>{item.name}</strong>
                    <span className="cos-item-desc">{item.desc}</span>
                  </span>
                  <span className="cos-item-foot">
                    <span className={`cos-rarity cos-r-${item.rarity}`}>{t(`cosmetics.rarity.${item.rarity}`)}</span>
                    {!renders && <span className="cos-soon-label">{t("cosmetics.notYet")}</span>}
                    {equipped && renders && <span className="cos-equipped-label">{t("cosmetics.equipped")}</span>}
                  </span>
                </button>
              );
            })}
          </div>
        </section>
      </div>
    </div>
  );
}
