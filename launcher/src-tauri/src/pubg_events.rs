//! Non-invasive PUBG event detection.
//!
//! The detector reads OS-level screen frames at 2–4 Hz (3 Hz in production),
//! normalises only three small ROIs and classifies visual cues from the kill
//! feed and centre banner. It never opens the game process, reads its memory,
//! injects a DLL, installs a graphics hook or touches network packets.
use crate::{
    clips,
    error::{Error, Result},
    game::GameKind,
    performance,
};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    process::Stdio,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, LazyLock, Mutex,
    },
    time::{Duration, Instant},
};
use tauri::{AppHandle, Emitter};
use tokio::io::AsyncReadExt;

pub const SAMPLE_HZ: u32 = 3;
pub const POST_ROLL: Duration = Duration::from_secs(3);
const AUTO_SAVE_COOLDOWN: Duration = Duration::from_secs(10);
/// Minimum gap between two distinct rows of the same kill-feed kind. Vision
/// already holds a new row for 650 ms, which becomes 666 ms at the 3 Hz
/// sample cadence; this shorter tracker guard preserves that distinct second
/// kill/headshot while still merging same-frame or adjacent duplicate cues.
const KILLFEED_EVENT_COOLDOWN: Duration = Duration::from_millis(600);
/// Detection.roi value used for top-right kill-feed classifications.
const KILLFEED_SOURCE: &str = "killfeed";
const FRAME_W: usize = 640;
const FRAME_H: usize = 360;
const FRAME_BYTES: usize = FRAME_W * FRAME_H * 3;
const CANON_W: usize = 320;
const CANON_H: usize = 180;
/// Canonical height of one HUD text line at the default 16:9 1.0 HUD scale.
/// A smaller in-game HUD scale shrinks the measured band proportionally.
const HUD_TEXT_ROWS: f32 = 7.0;
/// Maximum fraction of foreground cells whose four cardinal neighbours are
/// also foreground for a ROI to count as HUD text. Glyph strokes are thin and
/// stay well below this; a grey smoke bank can match white-text brightness and
/// edge fractions while having a solid interior above it.
const HUD_SOLID_MAX: f32 = 0.65;
/// Minimum fraction of cells in the topmost kill-feed text band whose
/// foreground occupancy must change for a frame to count as a new row rather
/// than the same row fading/brightening in place.
const FEED_SHAPE_CHANGE_MIN: f32 = 0.02;
/// Maximum drop in the top band's peak foreground luma relative to the
/// previous frame before it is treated as a fade of the existing row.
const FEED_FADE_PEAK_RATIO: f32 = 0.90;
/// Maximum share of the previous top-band foreground cells that may become
/// newly foreground while a row is fading under lossy compression. A fade
/// drops glyph cells (with only a little codec noise); a genuinely new row
/// replaces most of the band's glyph mask.
const FEED_FADE_NEW_CELL_RATIO: f32 = 0.15;
/// Maximum number of top rows the band comparison may slide the previous band
/// down to re-align a fading row whose dimmest top glyph rows fell below the
/// foreground floor.
const FEED_FADE_ALIGN_ROWS: usize = 6;
/// Most kill-feed rows that can queue behind the 650 ms spacing guard. A
/// four-player squad wipe scrolls only a handful of rows in one burst; the
/// cap just keeps an anomalous runaway flow from growing the queue forever.
const FEED_PENDING_MAX: usize = 8;
/// Minimum luma separation above the kill-feed ROI's dark background for a
/// low-contrast glyph to count as foreground. Night maps and fading feed rows
/// can render neutral text around luma 120-140, below the fixed 145 floor
/// calibrated for bright daytime HUD text.
const HUD_DIM_FG_CONTRAST: u16 = 45;
/// Absolute lower bound for a dim kill-feed glyph candidate, so an almost
/// black scene cannot promote its own faint texture just because the ROI is
/// uniformly dark.
const HUD_DIM_FG_MIN: u8 = 105;
/// Frames re-learned after a mid-session ROI re-anchor before emitting again.
const RESEAT_WARMUP_FRAMES: u8 = 2;
/// Kill-attribution hold once the death overlay is seen. Killcam and
/// spectator frames keep showing other players' kill-feed rows and centre
/// banners; those must not be reported as the local player's Kill/Knock/
/// Headshot. The hold is renewed while in-match frames keep arriving and
/// only ends at a recognised lobby/loading screen (or once the capture
/// stops), so spectating for minutes cannot resume kill attribution.
const DEATH_KILL_HOLD: Duration = Duration::from_secs(30);
/// Frames a lobby or loading screen must stay still (with UI text inside a
/// sampled ROI) before it is treated as a non-gameplay screen. At 3 Hz this
/// is two seconds.
const STATIC_SCREEN_FRAMES: u8 = 6;
/// Mean absolute luma difference (0-255) between consecutive visible samples
/// below which the captured game window counts as still.
const STATIC_MOTION_MAX: f32 = 1.0;
/// Consecutive moving frames that end a non-gameplay screen before a fresh
/// baseline is learned.
const ALIVE_SCREEN_FRAMES: u8 = 3;
/// Whole-frame mean luma above `baseline * BRIGHT_SPIKE_SCALE + BRIGHT_SPIKE_OFFSET`
/// is a bright transient (flashbang whiteout, explosion, muzzle flash), not a
/// new scene brightness. Folding those frames into the quiet luma baseline
/// would make the normal in-match frame that returns afterwards read as
/// "darkened", so a kill banner during flash recovery is mistaken for the
/// dark death overlay and arms the kill-attribution hold for the rest of the
/// match.
const BRIGHT_SPIKE_SCALE: f32 = 1.45;
const BRIGHT_SPIKE_OFFSET: f32 = 16.0;
/// Consecutive bright frames after which the scene really is brighter (for
/// example moving out of a dark building) and the baseline re-anchors. A
/// PUBG flashbang whiteout fades well before this, so it never pollutes the
/// baseline.
const BRIGHT_SPIKE_COMMIT_FRAMES: u8 = 24;
/// A wholesale scene replacement (lobby, loading screen, map change): most
/// visible samples change and the new frame keeps almost none of the previous
/// scene's structure. The death overlay only darkens the same scene, so its
/// correlation stays high and it is never mistaken for a scene cut.
const SCENE_CUT_CHANGE_MIN: f32 = 0.65;
const SCENE_CUT_CORR_MAX: f32 = 0.30;
const SCENE_CUT_VAR_MIN: f32 = 40.0;
/// Luma ceiling for "background" pixels when checking whether a darkened
/// frame kept the previous scene behind its bright centre text.
const SCENE_CUT_DARK_BG_MAX: u8 = 96;
/// Minimum background correlation for a darkened frame to be treated as a
/// same-scene overlay (death banner) instead of a scene cut.
const SCENE_CUT_OVERLAY_CORR_MIN: f32 = 0.80;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    Kill,
    Knock,
    Headshot,
    ChickenDinner,
    Death,
}

impl EventKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kill => "kill",
            Self::Knock => "knock",
            Self::Headshot => "headshot",
            Self::ChickenDinner => "chicken_dinner",
            Self::Death => "death",
        }
    }

    fn cooldown(self) -> Duration {
        match self {
            Self::Headshot => Duration::from_millis(900),
            Self::Kill | Self::Knock => Duration::from_millis(1400),
            Self::Death => Duration::from_secs(5),
            Self::ChickenDinner => Duration::from_secs(10),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Detection {
    pub kind: EventKind,
    pub confidence: f32,
    pub roi: &'static str,
}

pub struct Frame<'a> {
    pub width: usize,
    pub height: usize,
    pub rgb: &'a [u8],
}

impl Frame<'_> {
    pub fn rows(&self) -> Option<usize> {
        (self.width > 0
            && self.height > 0
            && self.rgb.len() == self.width.saturating_mul(self.height).saturating_mul(3))
        .then_some(self.width)
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Features {
    fg: f32,
    white: f32,
    gold: f32,
    red: f32,
    cyan: f32,
    /// Normalised fraction of centre-ROI samples in the warm accent hue
    /// family (gold/amber/orange/pink/magenta). PUBG's colour-blind modes
    /// recolour the chicken-dinner gold and death-overlay red into these
    /// hues, which the fixed `gold`/`red` gates alone miss.
    warm: f32,
    /// Normalised fraction of centre-ROI samples in the cool accent hue
    /// family (cyan/teal/blue/violet/green). The same colour-blind modes
    /// recolour the cyan knock highlight into these hues, which the fixed
    /// `cyan` gate alone misses.
    cool: f32,
    edge: f32,
    /// Fraction of foreground cells whose four cardinal neighbours are all
    /// foreground. Thin HUD glyphs are low; opaque/translucent smoke banks
    /// have solid interiors and are high.
    solid: f32,
    span_x: f32,
    bands: u8,
    changed: f32,
    /// Fraction of cells in the topmost text band whose foreground occupancy
    /// differs from the previous frame. A new/shifted row changes glyph
    /// shapes; an alpha fade leaves the mask intact until brightness collapse.
    top_shape_changed: f32,
    /// True when the top band is a different row from the previous top band
    /// (not merely the same row shifting down or fading in place).
    top_band_replaced: bool,
    /// True when the top band's peak foreground luma fell relative to the
    /// previous frame for the same row, as happens while it fades out.
    top_fading: bool,
    /// Fraction of the ROI's samples that stayed inside the captured frame.
    /// It drops below 1.0 when only part of a Wayland window is on-screen.
    coverage: f32,
}

#[derive(Debug, Clone, Copy, Default)]
struct Baseline {
    feed_fg: f32,
    feed_edge: f32,
    center_fg: f32,
    center_edge: f32,
    center_gold: f32,
    center_red: f32,
    center_white: f32,
    global_luma: f32,
}

pub struct Vision {
    previous: Vec<u8>,
    luma: Vec<u8>,
    baseline: Baseline,
    frames: usize,
    feed_active: bool,
    feed_quiet: u8,
    feed_last_emit: Option<Instant>,
    /// Feed rows that arrived while the 650 ms spacing guard was closed,
    /// classified when they first became the top band and kept in arrival
    /// order. A squad wipe scrolls several rows in faster than the guard
    /// opens; a single pending flag lost the already-held row as soon as the
    /// next row scrolled in. Emit one entry each time the guard opens.
    feed_pending: VecDeque<(EventKind, f32)>,
    /// Binary foreground occupancy of the previous frame's topmost kill-feed
    /// text band in FEED_ROI-local coordinates. A new or shifted row changes
    /// the glyph mask; a fade keeps it and only lowers its brightness.
    feed_prev_mask: Vec<u8>,
    /// Row span of the previous frame's topmost kill-feed band. Comparing
    /// bands relative to this span distinguishes a moved older row from a new
    /// row inserted above it, even when the new row is still fading in.
    feed_prev_band: Option<(usize, usize)>,
    /// Peak foreground luma in the previous frame's topmost kill-feed band,
    /// used to recognise an in-place fade rather than a new row.
    feed_prev_peak: Option<u8>,
    /// Rows that arrived below the top row in the same sample interval as a
    /// simultaneous multi-kill popup, classified per band and ordered oldest
    /// first (the bottom row before the newer rows above it).
    feed_extra_new: Vec<(EventKind, f32)>,
    center_state: Option<EventKind>,
    center_quiet: u8,
    /// Kill attribution is held after the death overlay (killcam / spectator
    /// flow) until a recognised lobby/loading screen clears it.
    dead_until: Option<Instant>,
    /// Placement of the game window inside the captured frame. `None` means
    /// the frame is the window itself (X11) or the mapping is unknown.
    content: Option<ContentMap>,
    /// Horizontal squeeze of the window's HUD axes in the canonical grid
    /// (see `hud_squeeze_for_size`). 1.0 for 16:9 and narrower windows.
    hud_squeeze: f32,
    /// Last physical window size reported by the capture geometry. Any size
    /// change re-seats the HUD model even when the clamped squeeze is equal.
    window_size: Option<(u32, u32)>,
    /// Frames left to re-learn the background model after the ROI mapping was
    /// re-anchored mid-session. Detections are held while this is non-zero.
    reseat_warmup: u8,
    /// Consecutive still frames whose sampled ROIs contain UI text.
    static_frames: u8,
    /// Consecutive frames of anchored white centre menu text with no survival
    /// HUD; recognises a lobby/loading screen whose background keeps moving.
    menu_frames: u8,
    /// A wholesale cut landed on a multi-line white menu screen with no
    /// survival HUD (lobby menu, loading title + tip). Treat it as menu UI
    /// while it persists so rotating tips are not read as fresh banners.
    cut_menu: bool,
    /// Consecutive whole-frame bright-spike frames held out of the luma
    /// baseline (a flashbang whiteout or explosion).
    bright_frames: u8,
    /// Consecutive moving frames while a non-gameplay screen is leaving.
    alive_frames: u8,
    /// True while the captured window is a recognised lobby/loading screen.
    non_gameplay: bool,
    /// A scene cut was seen; classify the replacement screen once its short
    /// warm-up ends.
    cut_pending: bool,
    /// Optional tract-onnx screen-state / event lens. `None` keeps the pure
    /// rule engine (unit-test fixtures); `Some` (production) makes the CNN the
    /// only event source behind a fail-closed screen-state gate.
    ml: Option<ml::MlLens>,
    /// Last CNN verdict: (state class, state prob, event class, event prob,
    /// health HUD present, gate open).
    ml_last: Option<(usize, f32, usize, f32, bool, bool)>,
}

impl Default for Vision {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Rect {
    x: usize,
    y: usize,
    w: usize,
    h: usize,
}

// Coordinates are in the 320×180 canonical space, i.e. 16:9 PUBG HUD anchors.
const FEED_ROI: Rect = Rect {
    x: 212,
    y: 2,
    w: 106,
    h: 50,
};
const CENTER_ROI: Rect = Rect {
    x: 78,
    y: 60,
    w: 164,
    h: 54,
};
/// Bottom-centre survival HUD anchor: the health bar PUBG draws for the
/// player who is alive in the match (the local player, or the spectated
/// player). A lobby or loading screen has no bar here, so the survival HUD
/// separates an in-match frame from a menu even when the menu background is
/// animated.
const ALIVE_ROI: Rect = Rect {
    x: 110,
    y: 158,
    w: 100,
    h: 16,
};
/// Bottom-centre result banner ("YOU KILLED / YOU KNOCKED OUT / N KILLS")
/// in the same 320x180 canonical space; sampled by the CNN HUD montage.
const BANNER_ROI: Rect = Rect {
    x: 96,
    y: 108,
    w: 128,
    h: 36,
};
/// Top-centre compass strip + "WINNER! WINNER! CHICKEN DINNER!" banner;
/// sampled by the CNN HUD montage.
const TOP_ROI: Rect = Rect {
    x: 78,
    y: 4,
    w: 164,
    h: 48,
};
/// Minimum foreground, light-bar and horizontal-span fractions of `ALIVE_ROI`
/// for the health bar to count as present.
const ALIVE_HUD_MIN_FG: f32 = 0.025;
const ALIVE_HUD_MIN_WHITE: f32 = 0.015;
const ALIVE_HUD_MIN_SPAN: f32 = 0.35;
/// Consecutive frames of anchored white centre menu text (with no survival
/// HUD) before an animated lobby/loading screen is treated as non-gameplay.
/// At 3 Hz this is 3.3 s: well past a transient in-match kill/knock banner,
/// far short of the minutes a lobby or loading screen stays on screen.
const MENU_SCREEN_FRAMES: u8 = 10;
/// Frames of persistent white centre menu text after which a screen is
/// already confirmed as menu UI: rotating loading tips or a highlighted
/// lobby item must stop reading as a fresh Knock banner while the full
/// non-gameplay latch above is still being timed.
const MENU_CONFIRM_FRAMES: u8 = 3;

/// Placement of the game window inside the captured (buffer-oriented) frame,
/// plus the rotation and flip state of the window's own 320x180 HUD axes in
/// that frame. Coordinates are unclipped so a partially off-screen window keeps
/// its HUD anchors aligned with the client surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ContentMap {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    rotation: u16,
    flipped: bool,
}

impl ContentMap {
    /// Map a point in the window's own canonical 320x180 space into the
    /// captured frame's canonical 320x180 space.
    fn point(&self, u: f64, v: f64) -> (f64, f64) {
        let fu = u / CANON_W as f64;
        let fv = v / CANON_H as f64;
        let (ux, vy) = if self.flipped {
            match self.rotation {
                90 => (1.0 - fv, 1.0 - fu),
                180 => (fu, 1.0 - fv),
                270 => (fv, fu),
                _ => (1.0 - fu, fv),
            }
        } else {
            match self.rotation {
                90 => (1.0 - fv, fu),
                180 => (1.0 - fu, 1.0 - fv),
                270 => (fv, 1.0 - fu),
                _ => (fu, fv),
            }
        };
        (
            self.x as f64 + ux * self.w as f64,
            self.y as f64 + vy * self.h as f64,
        )
    }

    /// Inverse of `point`: map a captured-frame point back into the window's
    /// own canonical 320x180 space. An affine transform stays exact even when
    /// the window is rotated/flipped and partly outside the output.
    fn local_point(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        if self.w <= 0 || self.h <= 0 {
            return None;
        }
        let ux = (x - self.x as f64) / self.w as f64;
        let vy = (y - self.y as f64) / self.h as f64;
        let (fu, fv) = if self.flipped {
            match self.rotation {
                90 => (1.0 - vy, 1.0 - ux),
                180 => (ux, 1.0 - vy),
                270 => (vy, ux),
                _ => (1.0 - ux, vy),
            }
        } else {
            match self.rotation {
                90 => (vy, 1.0 - ux),
                180 => (1.0 - ux, 1.0 - vy),
                270 => (1.0 - vy, ux),
                _ => (ux, vy),
            }
        };
        Some((fu * CANON_W as f64, fv * CANON_H as f64))
    }

    /// Whether a captured-frame point lies inside the window's own canonical
    /// content. Callers pass points inside the output frame; the result is
    /// false for desktop pixels outside a partially offscreen window.
    fn covers_output_point(&self, x: f64, y: f64) -> bool {
        self.local_point(x, y).is_some_and(|(u, v)| {
            (0.0..CANON_W as f64).contains(&u) && (0.0..CANON_H as f64).contains(&v)
        })
    }
}

/// Map a canonical 320x180 HUD ROI into the window area of the captured frame.
/// Wayland captures the whole output, so a window on a differently sized,
/// offset, scaled or transformed monitor does not line up with the PUBG HUD
/// anchors unless the ROI follows the view's placement and orientation.
fn map_roi(roi: Rect, content: ContentMap) -> Option<Rect> {
    let corners = [
        content.point(roi.x as f64, roi.y as f64),
        content.point((roi.x + roi.w) as f64, roi.y as f64),
        content.point(roi.x as f64, (roi.y + roi.h) as f64),
        content.point((roi.x + roi.w) as f64, (roi.y + roi.h) as f64),
    ];
    let xs = corners.map(|p| p.0);
    let ys = corners.map(|p| p.1);
    let x0 = xs.iter().copied().fold(f64::INFINITY, f64::min).round() as i64;
    let x1 = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max).round() as i64;
    let y0 = ys.iter().copied().fold(f64::INFINITY, f64::min).round() as i64;
    let y1 = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max).round() as i64;
    let x0 = x0.clamp(0, CANON_W as i64);
    let x1 = x1.clamp(0, CANON_W as i64);
    let y0 = y0.clamp(0, CANON_H as i64);
    let y1 = y1.clamp(0, CANON_H as i64);
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    Some(Rect {
        x: x0 as usize,
        y: y0 as usize,
        w: (x1 - x0) as usize,
        h: (y1 - y0) as usize,
    })
}

/// Per-cell ROI mask flags. The low bits hold the 2x2 sub-sample foreground
/// count; `PROTECTED` keeps saturated red/gold HUD accents from being
/// mistaken for a bright scene background, and `BACKGROUND` marks the broad
/// border-connected scene region excluded from glyph statistics.
const CELL_FG_MASK: u8 = 0x07;
const CELL_PROTECTED: u8 = 0x20;
const CELL_BACKGROUND: u8 = 0x80;

/// Foreground cells connected to an ROI border are scene background rather
/// than HUD glyphs. On a bright snowfield or sky the background itself exceeds
/// the absolute foreground luminance floor; excluding the border-connected
/// region prevents it from inflating `fg`/`solid` and masking thin glyphs
/// inside the dark kill-feed pill or banner box. Enclosed smoke banks do not
/// touch the ROI border and stay in the mask, so the solidity gate still
/// rejects them.
fn mask_boundary_background(mask: &mut [u8], width: usize, height: usize, bit: u8) {
    if width == 0 || height == 0 {
        return;
    }
    let visited = bit >> 1;
    let foreground = |value: u8| value & CELL_FG_MASK != 0;
    let mut stack = Vec::new();
    let mut component = Vec::new();
    let mut seeds = Vec::with_capacity((width + height) * 2);
    for x in 0..width {
        seeds.push((x, 0));
        seeds.push((x, height - 1));
    }
    for y in 1..height.saturating_sub(1) {
        seeds.push((0, y));
        seeds.push((width - 1, y));
    }
    for (sx, sy) in seeds {
        let start = sy * width + sx;
        if !foreground(mask[start]) || mask[start] & visited != 0 {
            continue;
        }
        stack.clear();
        component.clear();
        mask[start] |= visited;
        stack.push((sx, sy));
        let mut broad = false;
        while let Some((x, y)) = stack.pop() {
            let idx = y * width + x;
            component.push(idx);
            let left = x > 0 && foreground(mask[idx - 1]);
            let right = x + 1 < width && foreground(mask[idx + 1]);
            let up = y > 0 && foreground(mask[idx - width]);
            let down = y + 1 < height && foreground(mask[idx + width]);
            // Only a broad scene region is background. A one-cell glyph
            // stroke can have a four-neighbour junction, and a thin HUD
            // accent bar can reach the ROI border, but neither contains a
            // solid 3x3 block; those must remain part of the banner.
            if left
                && right
                && up
                && down
                && x > 0
                && x + 1 < width
                && y > 0
                && y + 1 < height
                && foreground(mask[idx - width - 1])
                && foreground(mask[idx - width + 1])
                && foreground(mask[idx + width - 1])
                && foreground(mask[idx + width + 1])
            {
                broad = true;
            }
            if left && mask[idx - 1] & visited == 0 {
                mask[idx - 1] |= visited;
                stack.push((x - 1, y));
            }
            if right && mask[idx + 1] & visited == 0 {
                mask[idx + 1] |= visited;
                stack.push((x + 1, y));
            }
            if up && mask[idx - width] & visited == 0 {
                mask[idx - width] |= visited;
                stack.push((x, y - 1));
            }
            if down && mask[idx + width] & visited == 0 {
                mask[idx + width] |= visited;
                stack.push((x, y + 1));
            }
        }
        if broad {
            let protected = component
                .iter()
                .filter(|&&idx| mask[idx] & CELL_PROTECTED != 0)
                .count();
            if protected * 2 >= component.len() {
                // A broad saturated sky/sunset is background as a whole.
                for idx in component.drain(..) {
                    mask[idx] |= bit;
                }
            } else {
                // A neutral bright scene can enclose a thin coloured HUD
                // glyph (for example red death text during snow-map
                // darkening). Drop the scene cells but keep that glyph.
                for idx in component.drain(..) {
                    if mask[idx] & CELL_PROTECTED == 0 {
                        mask[idx] |= bit;
                    }
                }
            }
        }
    }
    for value in mask.iter_mut() {
        *value &= !visited;
    }
}

/// Convert the buffer-oriented window fraction (see
/// `wayland_capture::buffer_fraction`) into the detector's canonical 320x180
/// frame. Keep the unclipped window geometry so ROI sampling follows the
/// client surface even when part of the window is outside the output.
fn canonical_content_rect(
    fraction: (f64, f64, f64, f64),
    rotation: u16,
    flipped: bool,
) -> Option<ContentMap> {
    let x0 = (fraction.0 * CANON_W as f64).round() as i32;
    let y0 = (fraction.1 * CANON_H as f64).round() as i32;
    let x1 = ((fraction.0 + fraction.2) * CANON_W as f64).round() as i32;
    let y1 = ((fraction.1 + fraction.3) * CANON_H as f64).round() as i32;
    let intersects =
        x1 > 0 && y1 > 0 && x0 < CANON_W as i32 && y0 < CANON_H as i32 && x1 > x0 && y1 > y0;
    intersects.then(|| ContentMap {
        x: x0,
        y: y0,
        w: x1.saturating_sub(x0),
        h: y1.saturating_sub(y0),
        rotation,
        flipped,
    })
}

/// Horizontal squeeze of a window's HUD axes in the 320x180 canonical grid.
///
/// PUBG scales its HUD with the window height (UE4 ShortestSide DPI), so a
/// 21:9 window keeps the 16:9 text height while its kill feed and centre
/// banners take up only ~75% of the horizontal room they get on 16:9. The
/// capture path squashes the window into the 640x360 detector frame, which
/// leaves those elements narrower in canonical cells; `feature` divides the
/// horizontal densities by this factor so the 16:9 thresholds still apply.
/// Windows narrower than 16:9 stay at 1.0 and very wide ones clamp to 32:9 so
/// a bogus geometry cannot inflate feature values without bound.
fn hud_squeeze_for_size(width: u32, height: u32) -> f32 {
    if width == 0 || height == 0 {
        return 1.0;
    }
    let aspect = width as f32 / height as f32;
    ((16.0 / 9.0) / aspect).clamp(0.5, 1.0)
}

/// Upright physical size of the game window from its fraction of a Wayland
/// output buffer. Rotation by 90/270 degrees swaps the buffer axes, matching
/// `ContentMap::point`.
fn window_size_from_fraction(
    fraction: (f64, f64, f64, f64),
    rotation: u16,
    output: (u32, u32),
) -> Option<(u32, u32)> {
    let w = (fraction.2 * output.0 as f64).round();
    let h = (fraction.3 * output.1 as f64).round();
    if !(w > 0.0 && h > 0.0) {
        return None;
    }
    let (w, h) = if rotation % 180 == 90 { (h, w) } else { (w, h) };
    let (w, h) = (w as u32, h as u32);
    (w > 0 && h > 0).then_some((w, h))
}

fn luma(r: u8, g: u8, b: u8) -> u8 {
    ((77u32 * r as u32 + 150u32 * g as u32 + 29u32 * b as u32) >> 8) as u8
}

fn classify(r: u8, g: u8, b: u8, fg_floor: u8) -> (bool, bool, bool, bool, bool) {
    let mx = r.max(g).max(b);
    let mn = r.min(g).min(b);
    let ch = mx.saturating_sub(mn);
    let y = luma(r, g, b);
    let fg = mx >= 145 || (y >= fg_floor && ch <= 55) || (y >= 95 && ch >= 65);
    let white = y >= 160 && ch <= 55;
    let gold = r >= 160 && g >= 105 && b <= 115 && r.saturating_sub(b) >= 45 && g.saturating_sub(b) >= 20;
    let red = r >= 130 && r.saturating_sub(g) >= 45 && r.saturating_sub(b) >= 45 && g <= 135;
    let cyan = b >= 125 && g >= 95 && b.saturating_sub(r) >= 35 && g.saturating_sub(r) >= 15;
    (fg, white, gold, red, cyan)
}

/// Hue (degrees 0..360), HSV saturation and value of an RGB sample.
fn hue_sat_val(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (rf, gf, bf) = (r as f32, g as f32, b as f32);
    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;
    let sat = if max > 0.0 { delta / max } else { 0.0 };
    if delta <= 0.0 {
        return (0.0, 0.0, max);
    }
    let hue = if max == rf {
        60.0 * (((gf - bf) / delta) % 6.0)
    } else if max == gf {
        60.0 * ((bf - rf) / delta + 2.0)
    } else {
        60.0 * ((rf - gf) / delta + 4.0)
    };
    (if hue < 0.0 { hue + 360.0 } else { hue }, sat, max)
}

/// HUD accent hues across the default and colour-blind palettes. PUBG's
/// Protanopia / Deuteranopia modes shift the gold headshot highlight and
/// chicken-dinner banner toward amber/orange and the cyan knock highlight
/// toward deeper blue or violet; Tritanopia replaces the blue/yellow pair
/// with pink/magenta (warm) and teal/green (cool). Classifying by hue family
/// instead of fixed RGB thresholds keeps a recoloured accent attached to the
/// right event kind. Returns `(warm_accent, cool_accent)`.
fn hud_accent(r: u8, g: u8, b: u8) -> (bool, bool) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    if max < 120 || max.saturating_sub(min) < 45 {
        return (false, false);
    }
    let (hue, sat, _) = hue_sat_val(r, g, b);
    if sat < 0.30 {
        return (false, false);
    }
    let headshot = (15.0..=75.0).contains(&hue) || (300.0..=345.0).contains(&hue);
    let knock = (115.0..=285.0).contains(&hue);
    (headshot, knock)
}

/// Compare two kill-feed text bands by their content, ignoring where each
/// band sits inside FEED_ROI. PUBG shifts older rows down when it inserts a
/// new row; an unchanged older row must therefore compare equal after the
/// vertical shift rather than looking like a brand-new row.
///
/// Returns the shape comparison measured over the taller band's rows, plus
/// the directional foreground-cell counts used to tell a fading row from a
/// genuinely new one under lossy compression. Pixel values may be either full
/// ROI mask cells or the binary `feed_prev_mask` cells.
#[derive(Clone, Copy, Debug, Default)]
struct BandShapeChange {
    shape: f32,
    previous_subset_current: bool,
    current_subset_previous: bool,
    only_current: usize,
    only_previous: usize,
    previous_cells: usize,
}

fn band_relative_shape_change(
    current: &[u8],
    current_band: (usize, usize),
    previous: &[u8],
    previous_band: (usize, usize),
    width: usize,
) -> BandShapeChange {
    let occupied = |value: u8| value & CELL_FG_MASK != 0 && value & CELL_BACKGROUND == 0;
    let cur_h = current_band.1.saturating_sub(current_band.0);
    let prev_h = previous_band.1.saturating_sub(previous_band.0);
    // A fading row loses its dimmest top glyph rows first, so the band's top
    // edge slides down while the surviving rows stay in place. Compare the
    // current band with the previous band's top aligned to each of its first
    // few rows (shift 0 is the plain top alignment that also absorbs a
    // whole-row shift when a new row pushes an older one down) and keep the
    // best fit. A genuinely different row disagrees under every alignment.
    let max_shift = prev_h.saturating_sub(cur_h).min(FEED_FADE_ALIGN_ROWS);
    let rows = cur_h.max(prev_h);
    let mut best: Option<BandShapeChange> = None;
    let mut best_changed = usize::MAX;
    for shift in 0..=max_shift {
        let mut changed = 0usize;
        let mut cells = 0usize;
        let mut only_current = 0usize;
        let mut only_previous = 0usize;
        let mut previous_cells = 0usize;
        for row in 0..rows {
            for x in 0..width {
                let cur = row < cur_h
                    && current
                        .get((current_band.0 + row) * width + x)
                        .is_some_and(|&value| occupied(value));
                // Previous row `row + shift` lines up with current row `row`.
                let prev_row = row + shift;
                let prev = prev_row < prev_h
                    && previous
                        .get((previous_band.0 + prev_row) * width + x)
                        .is_some_and(|&value| occupied(value));
                cells += 1;
                if cur != prev {
                    changed += 1;
                }
                if cur && !prev {
                    only_current += 1;
                }
                if prev {
                    previous_cells += 1;
                    if !cur {
                        only_previous += 1;
                    }
                }
            }
        }
        if best.is_none() || changed < best_changed {
            best_changed = changed;
            let shape = if cells > 0 {
                changed as f32 / cells as f32
            } else {
                0.0
            };
            best = Some(BandShapeChange {
                shape,
                previous_subset_current: only_previous == 0,
                current_subset_previous: only_current == 0,
                only_current,
                only_previous,
                previous_cells,
            });
        }
    }
    best.unwrap_or_default()
}

/// Embedded 2-head CNN weights (<= 5 MB) trained by
/// `/mnt/ssd240/pubg-ml/scripts/train_pubg_cnn.py` on the video-level split
/// manifest. `Vision::production` runs it through tract-onnx.
const ML_MODEL_BYTES: &[u8] = include_bytes!("../resources/pubg_vision_cnn.onnx");

// ─────────────── tract-onnx screen-state / event lens (PUBG CNN) ───────────────
//
// A lightweight 2-head CNN classifies every 3 Hz frame:
//   state : lobby_menu / loading / in_match_alive / in_match_dead
//   event : none / knock / kill / headshot / death / chicken_dinner
//
// The network only ever sees the RGB bytes of the OS screen capture the rule
// engine already reads. It never opens the game process, its memory, its
// network traffic, a graphics hook or an input injection path.
//
// The lens is fail-closed: an unloadable model, an inference error, an
// uncertain / non-gameplay state head, or an unconfirmed event emit nothing.
// An `in_match_alive` verdict additionally requires the bottom-centre survival
// health bar in the HUD anchor, so an out-of-domain lobby/menu screen that the
// tiny state head mistakes for gameplay cannot open the event gate.
mod ml {
    use super::{
        ContentMap, Detection, EventKind, Frame, Rect, ALIVE_ROI, CENTER_ROI, FEED_ROI, TOP_ROI,
    };
    use std::io::Cursor;
    use std::sync::Arc;
    use std::time::Instant;
    use tract_onnx::prelude::*;

    pub const FRAME_IN_W: usize = 160;
    pub const FRAME_IN_H: usize = 90;
    pub const HUD_IN_W: usize = 160;
    pub const HUD_IN_H: usize = 200;
    /// V3 hi-res event crops sampled from the same 640x360 capture frame at
    /// (near) native resolution: banner 1:1 px, centre 0.68x.
    pub const BANNER_IN_W: usize = 224;
    pub const BANNER_IN_H: usize = 56;
    pub const CENTER_IN_W: usize = 224;
    pub const CENTER_IN_H: usize = 72;
    /// Canonical 320x180 rects (mirror of `scripts/common_v3.py`
    /// `BANNER_ROI_V3` / `CENTER_ROI_V3`).
    const EV_BANNER_ROI: Rect = Rect { x: 106, y: 112, w: 112, h: 28 };
    const EV_CENTER_ROI: Rect = Rect { x: 78, y: 60, w: 164, h: 54 };
    const HUD_BANNER_H: usize = 44;
    const HUD_FEED_H: usize = 48;
    const HUD_TOP_H: usize = 44;
    const HUD_CENTER_H: usize = 48;
    const HUD_ALIVE_H: usize = 16;
    /// V2 banner band: a tighter bottom-centre banner ROI than the rule
    /// engine's `BANNER_ROI` (which keeps the wider colour-blind area).
    const ML_BANNER_ROI: Rect = Rect {
        x: 110,
        y: 114,
        w: 105,
        h: 24,
    };

    pub const STATE_CLASSES: [&str; 4] =
        ["lobby_menu", "loading", "in_match_alive", "in_match_dead"];
    pub const EVENT_CLASSES: [&str; 6] =
        ["none", "knock", "kill", "headshot", "death", "chicken_dinner"];
    pub const STATE_ALIVE: usize = 2;
    pub const STATE_DEAD: usize = 3;

    /// Minimum EMA state probability before the fail-closed gate opens.
    pub const STATE_MIN: f32 = 0.50;
    /// Minimum EMA / raw event probability for a confirmation.
    pub const EVENT_MIN: f32 = 0.52;
    /// Consecutive raw-argmax frames required before an event fires.
    pub const EVENT_CONFIRM: u8 = 2;
    /// EMA probability under which a fired event class re-arms.
    pub const REARM: f32 = 0.20;
    const STATE_ALPHA: f32 = 0.75;
    const EVENT_ALPHA: f32 = 0.60;
    const RAW_MIN: f32 = 0.45;
    /// A confident raw event on an `in_match_alive` state opens the gate on
    /// its own, so a brief occlusion or compression artefact of the survival
    /// health strip does not hide a real banner.
    const GATE_RAW_MIN: f32 = 0.80;
    /// Raw chicken-dinner probability that opens the gate on its own: the
    /// WINNER overlay replaces the survival health bar, so the chicken class
    /// itself is the health cue. Still requires an `in_match_alive` state.
    const CHICKEN_RAW_MIN: f32 = 0.55;

    /// Lens-local refractory periods (mirror of `scripts/v2_stream.py`
    /// `cooldown_ms`). Deliberately shorter than the rule engine's
    /// `EventKind::cooldown()`: a 3 Hz lens needs a 2..4 frame floor so that a
    /// burst of kills inside one result banner can still fire twice, while a
    /// single banner (its EMA stays above `REARM` for the whole glow) still
    /// emits exactly once because it never re-arms.
    fn ml_cooldown(kind: EventKind) -> std::time::Duration {
        match kind {
            EventKind::Headshot => std::time::Duration::from_millis(666),
            EventKind::Kill => std::time::Duration::from_millis(666),
            EventKind::Knock => std::time::Duration::from_millis(666),
            EventKind::Death => std::time::Duration::from_millis(4995),
            EventKind::ChickenDinner => std::time::Duration::from_millis(9990),
        }
    }

    /// Fail-closed survival-HUD gate for `in_match_alive`. PUBG draws the
    /// player's health bar as a bright, low-saturation horizontal strip in the
    /// bottom rows of ALIVE_ROI while a match is live; lobby and loading
    /// screens do not have that strip. A small ring buffer holds the cue for
    /// a few frames so a brief occlusion or compression artefact does not
    /// close the gate mid-fight.
    const ALIVE_HUD_ROWS: usize = 4;
    const ALIVE_HUD_MIN_SPAN: f32 = 0.20;
    const ALIVE_HUD_MIN_WHITE: f32 = 0.04;
    const ALIVE_HUD_HOLD_FRAMES: usize = 10;
    const ALIVE_HUD_MIN_HITS: usize = 2;

    pub const SOURCE: &str = "ml";

    type Plan = Arc<tract_onnx::tract_core::plan::SimplePlan<TypedFact, Box<dyn TypedOp>>>;

    struct Ready {
        plan: Plan,
        state_ema: [f32; 4],
        event_ema: [f32; 6],
        event_run: [u8; 6],
        armed: [bool; 6],
        last_emit: [Option<Instant>; 6],
        alive_hud: [bool; ALIVE_HUD_HOLD_FRAMES],
        alive_hud_pos: usize,
        frames: u64,
    }

    /// Result of one inference step. `None` from `step` means the model could
    /// not run, so the caller must fail closed (emit nothing).
    #[derive(Debug, Clone)]
    pub struct Step {
        pub state: usize,
        pub state_prob: f32,
        pub event: usize,
        pub event_prob: f32,
        pub health_hud: bool,
        pub gate_open: bool,
        pub emit: Option<Detection>,
    }

    pub struct MlLens {
        ready: Option<Ready>,
        frame_buf: Vec<f32>,
        hud_buf: Vec<f32>,
        banner_buf: Vec<f32>,
        center_buf: Vec<f32>,
        banner_prev: Vec<f32>,
        center_prev: Vec<f32>,
    }

    impl MlLens {
        /// Build the lens from the embedded ONNX model. Any load failure
        /// leaves the lens permanently faulted so every frame fails closed.
        pub fn from_bytes(bytes: &'static [u8]) -> Self {
            let ready = match Self::load(bytes) {
                Ok(plan) => Some(Ready {
                    plan,
                    state_ema: [0.0; 4],
                    event_ema: [0.0; 6],
                    event_run: [0; 6],
                    armed: [true; 6],
                    last_emit: [None; 6],
                    alive_hud: [false; ALIVE_HUD_HOLD_FRAMES],
                    alive_hud_pos: 0,
                    frames: 0,
                }),
                Err(e) => {
                    eprintln!("[clips] pubg vision CNN unavailable; fail-closed: {e:#}");
                    None
                }
            };
            Self {
                ready,
                frame_buf: vec![0.0; 3 * FRAME_IN_H * FRAME_IN_W],
                hud_buf: vec![0.0; 3 * HUD_IN_H * HUD_IN_W],
                banner_buf: vec![0.0; 3 * BANNER_IN_H * BANNER_IN_W],
                center_buf: vec![0.0; 3 * CENTER_IN_H * CENTER_IN_W],
                banner_prev: vec![0.0; 3 * BANNER_IN_H * BANNER_IN_W],
                center_prev: vec![0.0; 3 * CENTER_IN_H * CENTER_IN_W],
            }
        }

        fn load(bytes: &[u8]) -> TractResult<Plan> {
            let fact_f = InferenceFact::dt_shape(f32::datum_type(), tvec!(1, 3, 90, 160));
            let fact_h = InferenceFact::dt_shape(f32::datum_type(), tvec!(1, 3, 200, 160));
            let fact_b = InferenceFact::dt_shape(f32::datum_type(), tvec!(1, 3, 56, 224));
            let fact_c = InferenceFact::dt_shape(f32::datum_type(), tvec!(1, 3, 72, 224));
            let plan = tract_onnx::onnx()
                .model_for_read(&mut Cursor::new(bytes))?
                .with_input_fact(0, fact_f)?
                .with_input_fact(1, fact_h)?
                .with_input_fact(2, fact_b.clone())?
                .with_input_fact(3, fact_c.clone())?
                .with_input_fact(4, fact_b)?
                .with_input_fact(5, fact_c)?
                .into_optimized()?
                .into_runnable()?;
            Ok(plan)
        }

        pub fn is_ready(&self) -> bool {
            self.ready.is_some()
        }

        pub fn load_error_is_fail_closed(&self) -> bool {
            self.ready.is_none()
        }

        /// Run the CNN over one captured frame and advance the smoothing
        /// state. Returns `None` whenever the model cannot be evaluated —
        /// the caller must then emit nothing (fail-closed).
        pub fn step(
            &mut self,
            frame: &Frame<'_>,
            content: Option<ContentMap>,
            now: Instant,
        ) -> Option<Step> {
            let ready = self.ready.as_mut()?;
            preprocess(
                frame,
                content,
                &mut self.frame_buf,
                &mut self.hud_buf,
                &mut self.banner_buf,
                &mut self.center_buf,
            )?;
            // Fail closed on degenerate captures (black screen, minimised or
            // occluded window, capture fault). The LCN front end normalises
            // contrast per pixel, so a constant image carries no information
            // and the network biases alone must never be allowed to fire.
            if is_flat(&self.frame_buf) || is_flat(&self.hud_buf) {
                return None;
            }
            if ready.frames == 0 {
                // No previous frame yet: the temporal diff is zero, matching
                // the training tensors' `prev = max(i - 1, 0)` convention.
                self.banner_prev.copy_from_slice(&self.banner_buf);
                self.center_prev.copy_from_slice(&self.center_buf);
            }
            let tf = Tensor::from_shape(&[1, 3, 90, 160], &self.frame_buf).ok()?;
            let th = Tensor::from_shape(&[1, 3, 200, 160], &self.hud_buf).ok()?;
            let tb = Tensor::from_shape(&[1, 3, 56, 224], &self.banner_buf).ok()?;
            let tc = Tensor::from_shape(&[1, 3, 72, 224], &self.center_buf).ok()?;
            let tbp = Tensor::from_shape(&[1, 3, 56, 224], &self.banner_prev).ok()?;
            let tcp = Tensor::from_shape(&[1, 3, 72, 224], &self.center_prev).ok()?;
            self.banner_prev.copy_from_slice(&self.banner_buf);
            self.center_prev.copy_from_slice(&self.center_buf);
            let out = ready
                .plan
                .run(tvec!(tf.into(), th.into(), tb.into(), tc.into(), tbp.into(), tcp.into()))
                .ok()?;
            let state_logits = out.first()?.to_plain_array_view::<f32>().ok()?;
            let event_logits = out.get(1)?.to_plain_array_view::<f32>().ok()?;
            if state_logits.len() != 4 || event_logits.len() != 6 {
                return None;
            }
            let s = softmax4([
                state_logits[[0, 0]] as f32,
                state_logits[[0, 1]] as f32,
                state_logits[[0, 2]] as f32,
                state_logits[[0, 3]] as f32,
            ]);
            let e = softmax6([
                event_logits[[0, 0]] as f32,
                event_logits[[0, 1]] as f32,
                event_logits[[0, 2]] as f32,
                event_logits[[0, 3]] as f32,
                event_logits[[0, 4]] as f32,
                event_logits[[0, 5]] as f32,
            ]);
            if ready.frames == 0 {
                ready.state_ema = s;
                ready.event_ema = e;
            } else {
                for i in 0..4 {
                    ready.state_ema[i] = STATE_ALPHA * ready.state_ema[i] + (1.0 - STATE_ALPHA) * s[i];
                }
                for i in 0..6 {
                    ready.event_ema[i] = EVENT_ALPHA * ready.event_ema[i] + (1.0 - EVENT_ALPHA) * e[i];
                }
            }
            ready.frames += 1;

            let health_hud = alive_hud_present(&self.hud_buf);
            ready.alive_hud[ready.alive_hud_pos] = health_hud;
            ready.alive_hud_pos = (ready.alive_hud_pos + 1) % ALIVE_HUD_HOLD_FRAMES;
            let health_hud_recent = ready.alive_hud.iter().filter(|&&seen| seen).count()
                >= ALIVE_HUD_MIN_HITS;

            let state = argmax4(&ready.state_ema);
            let state_prob = ready.state_ema[state];
            let raw_event = argmax6(&e);
            // Fail closed: an `in_match_alive` verdict must be backed by the
            // survival health HUD. `in_match_dead` keeps its own class (the
            // health bar is gone on the death screen) but cannot emit kill
            // events, only the local player's own death. The WINNER overlay
            // removes the survival bar, so a confident chicken_dinner raw
            // verdict on an alive state opens the gate on its own.
            let chicken_gate = state == STATE_ALIVE
                && raw_event == 5
                && e[5] >= CHICKEN_RAW_MIN;
            let raw_gate = state == STATE_ALIVE && e[raw_event] >= GATE_RAW_MIN;
            let gate_open = state_prob >= STATE_MIN
                && (state == STATE_DEAD
                    || (state == STATE_ALIVE && health_hud_recent)
                    || chicken_gate
                    || raw_gate);
            // The in-match death state keeps attribution off other players'
            // banners: only the local player's own death can fire.
            let allowed_events = if state == STATE_ALIVE {
                [false, true, true, true, true, true]
            } else if state == STATE_DEAD {
                [false, false, false, false, true, false]
            } else {
                [false; 6]
            };

            for c in 0..6 {
                if gate_open && allowed_events[c] && raw_event == c && e[c] >= RAW_MIN {
                    ready.event_run[c] = ready.event_run[c].saturating_add(1);
                } else {
                    ready.event_run[c] = 0;
                }
                if !ready.armed[c] && ready.event_ema[c] < REARM {
                    ready.armed[c] = true;
                }
            }

            let event = argmax6(&ready.event_ema);
            let event_prob = ready.event_ema[event];
            let mut emit = None;
            if gate_open
                && event != 0
                && allowed_events[event]
                && event_prob >= EVENT_MIN
                && ready.event_run[event] >= EVENT_CONFIRM
            {
                let cooldown = match event_kind(event) {
                    Some(kind) => ml_cooldown(kind),
                    None => std::time::Duration::from_secs(1),
                };
                let cool_ok = ready.last_emit[event]
                    .map_or(true, |t| now.saturating_duration_since(t) >= cooldown);
                if ready.armed[event] && cool_ok {
                    if let Some(kind) = event_kind(event) {
                        emit = Some(Detection { kind, confidence: event_prob, roi: SOURCE });
                        ready.armed[event] = false;
                        ready.last_emit[event] = Some(now);
                        ready.event_run[event] = 0;
                    }
                }
            }

            Some(Step {
                state,
                state_prob,
                event,
                event_prob,
                health_hud,
                gate_open,
                emit,
            })
        }
    }

    /// True when the preprocessed HUD montage contains a bright, low
    /// saturation horizontal strip in the bottom rows of the survival HUD
    /// anchor (the in-match health bar). Values are in [-1, 1], so an 8-bit
    /// sample is `(v + 1) * 127.5`; the white test matches `classify()` in the
    /// rule engine (`luma >= 160`, channel spread <= 55).
    pub(super) fn alive_hud_present(hud: &[f32]) -> bool {
        if hud.len() != 3 * HUD_IN_H * HUD_IN_W {
            return false;
        }
        let plane = HUD_IN_H * HUD_IN_W;
        let first_row = HUD_BANNER_H + HUD_FEED_H + HUD_TOP_H + HUD_CENTER_H + HUD_ALIVE_H
            - ALIVE_HUD_ROWS;
        let mut white_cols = 0usize;
        let mut white_cells = 0usize;
        for x in 0..HUD_IN_W {
            let mut column_white = false;
            for y in first_row..HUD_IN_H {
                let idx = y * HUD_IN_W + x;
                let r = (hud[idx].clamp(-1.0, 1.0) + 1.0) * 127.5;
                let g = (hud[plane + idx].clamp(-1.0, 1.0) + 1.0) * 127.5;
                let b = (hud[2 * plane + idx].clamp(-1.0, 1.0) + 1.0) * 127.5;
                let mx = r.max(g).max(b);
                let mn = r.min(g).min(b);
                let y_luma = (77.0 * r + 150.0 * g + 29.0 * b) / 256.0;
                if y_luma >= 160.0 && mx - mn <= 55.0 {
                    white_cells += 1;
                    column_white = true;
                }
            }
            if column_white {
                white_cols += 1;
            }
        }
        let cells = (HUD_IN_W * ALIVE_HUD_ROWS) as f32;
        white_cols as f32 / HUD_IN_W as f32 >= ALIVE_HUD_MIN_SPAN
            && white_cells as f32 / cells >= ALIVE_HUD_MIN_WHITE
    }

    /// True when a preprocessed tensor has (almost) no contrast left, i.e.
    /// the capture is a flat colour / black screen.
    fn is_flat(buf: &[f32]) -> bool {
        let mut lo = f32::INFINITY;
        let mut hi = f32::NEG_INFINITY;
        for &v in buf {
            if v < lo {
                lo = v;
            }
            if v > hi {
                hi = v;
            }
        }
        !(hi - lo).is_finite() || (hi - lo) < 0.02
    }

    fn event_kind(class: usize) -> Option<EventKind> {
        match class {
            1 => Some(EventKind::Knock),
            2 => Some(EventKind::Kill),
            3 => Some(EventKind::Headshot),
            4 => Some(EventKind::Death),
            5 => Some(EventKind::ChickenDinner),
            _ => None,
        }
    }

    fn argmax4(v: &[f32; 4]) -> usize {
        let mut best = 0;
        for i in 1..4 {
            if v[i] > v[best] {
                best = i;
            }
        }
        best
    }

    fn argmax6(v: &[f32; 6]) -> usize {
        let mut best = 0;
        for i in 1..6 {
            if v[i] > v[best] {
                best = i;
            }
        }
        best
    }

    fn softmax4(v: [f32; 4]) -> [f32; 4] {
        let m = v.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let e = [v[0] - m, v[1] - m, v[2] - m, v[3] - m];
        let e = [e[0].exp(), e[1].exp(), e[2].exp(), e[3].exp()];
        let s = e[0] + e[1] + e[2] + e[3];
        [e[0] / s, e[1] / s, e[2] / s, e[3] / s]
    }

    fn softmax6(v: [f32; 6]) -> [f32; 6] {
        let m = v.iter().cloned().fold(f32::NEG_INFINITY, f32::max);
        let mut e = [0.0f32; 6];
        for i in 0..6 {
            e[i] = (v[i] - m).exp();
        }
        let s: f32 = e.iter().sum();
        let mut o = [0.0f32; 6];
        for i in 0..6 {
            o[i] = e[i] / s;
        }
        o
    }

    /// An exact rational pixel coordinate, shifted by -1/2 for pixel centres.
    /// Keeping weights integral avoids the old +/-1 byte discrepancy at a
    /// half-LSB tie (float32 coordinate rounding followed by NumPy rint).
    #[derive(Clone, Copy)]
    struct SampleAxis {
        lo: usize,
        hi: usize,
        weight: i128,
        den: i128,
    }

    #[allow(clippy::too_many_arguments)]
    fn sample_axis(
        start: usize, span: usize, count: usize, canon: usize,
        origin: i32, extent: i32, size: usize, dest_canon: usize, reverse: bool,
    ) -> Vec<SampleAxis> {
        (0..count).map(|i| {
            let d = (2 * count * canon) as i128;
            let mut n = (2 * start * count + (2 * i + 1) * span) as i128;
            if reverse { n = d - n; }
            let den = 2 * d * dest_canon as i128;
            let num = 2 * (origin as i128 * d + n * extent as i128) * size as i128
                - d * dest_canon as i128;
            let lo = num.div_euclid(den);
            let rem = num.rem_euclid(den);
            let (mut a, mut b) = (rem, den);
            while b != 0 { (a, b) = (b, a % b); }
            SampleAxis {
                lo: lo.clamp(0, size as i128 - 1) as usize,
                hi: (lo + 1).clamp(0, size as i128 - 1) as usize,
                weight: rem / a,
                den: den / a,
            }
        }).collect()
    }

    fn bilinear_u8(rgb: &[u8], w: usize, x: SampleAxis, y: SampleAxis, c: usize) -> u8 {
        let at = |xx, yy| rgb[(yy * w + xx) * 3 + c] as i128;
        let (wx, wy, dx, dy) = (x.weight, y.weight, x.den, y.den);
        let num = at(x.lo, y.lo) * (dx-wx) * (dy-wy)
            + at(x.hi, y.lo) * wx * (dy-wy)
            + at(x.lo, y.hi) * (dx-wx) * wy
            + at(x.hi, y.hi) * wx * wy;
        let den = dx * dy;
        let (q, rem) = (num / den, num % den);
        // IEEE round-to-nearest, ties-to-even, without floating point.
        (q + i128::from(2 * rem > den || (2 * rem == den && q % 2 != 0))) as u8
    }

    /// V3.1 training/runtime contract: exact rational pixel-centre bilinear,
    /// uint8 round-to-nearest ties-even, then f32 / 127.5 - 1. Same path for
    /// direct captures and rotated/flipped/partially off-screen ContentMaps.
    #[allow(clippy::too_many_arguments)]
    fn sample_rect_chw(
        rgb: &[u8], w: usize, h: usize, rect: (usize, usize, usize, usize),
        out_w: usize, out_h: usize, dst: &mut [f32], plane_stride: usize,
        row_off: usize, content: Option<ContentMap>,
    ) {
        let m = content.unwrap_or(ContentMap {
            x: 0, y: 0, w: 320, h: 180, rotation: 0, flipped: false,
        });
        let swap = matches!(m.rotation, 90 | 270);
        let rev_x = matches!(m.rotation, 90 | 180) ^ (m.flipped && !swap);
        let rev_y = matches!(m.rotation, 180 | 270) ^ (m.flipped && swap);
        let (rx, ry, rw, rh) = rect;
        let (xs, ys) = if swap {
            (sample_axis(ry, rh, out_h, 180, m.x, m.w, w, 320, rev_x),
             sample_axis(rx, rw, out_w, 320, m.y, m.h, h, 180, rev_y))
        } else {
            (sample_axis(rx, rw, out_w, 320, m.x, m.w, w, 320, rev_x),
             sample_axis(ry, rh, out_h, 180, m.y, m.h, h, 180, rev_y))
        };
        for j in 0..out_h {
            for i in 0..out_w {
                let (x, y) = if swap { (xs[j], ys[i]) } else { (xs[i], ys[j]) };
                for c in 0..3 {
                    dst[c * plane_stride + (row_off+j) * out_w + i] =
                        bilinear_u8(rgb, w, x, y, c) as f32 / 127.5 - 1.0;
                }
            }
        }
    }

    /// Reproduce `launcher/scripts/pubg_ml/preprocess.py::prepare`:
    /// canonical 320x180 sampling for the whole frame (160x90), the
    /// banner/feed/top/center/alive HUD montage (44+48+44+48+16 = 200 rows
    /// x 160) and the two V3 hi-res event crops (banner 224x56 at 1:1 px,
    /// centre 224x72 at 0.68x) used for the temporal event branch.
    pub fn preprocess(
        frame: &Frame<'_>,
        content: Option<ContentMap>,
        frame_buf: &mut [f32],
        hud_buf: &mut [f32],
        banner_buf: &mut [f32],
        center_buf: &mut [f32],
    ) -> Option<()> {
        let w = frame.width;
        let h = frame.height;
        frame.rows()?;
        if frame_buf.len() != 3 * FRAME_IN_H * FRAME_IN_W
            || hud_buf.len() != 3 * HUD_IN_H * HUD_IN_W
            || banner_buf.len() != 3 * BANNER_IN_H * BANNER_IN_W
            || center_buf.len() != 3 * CENTER_IN_H * CENTER_IN_W
        {
            return None;
        }
        let fp = FRAME_IN_H * FRAME_IN_W;
        sample_rect_chw(
            frame.rgb, w, h, (0, 0, 320, 180), FRAME_IN_W, FRAME_IN_H,
            frame_buf, fp, 0, content,
        );
        let hp = HUD_IN_H * HUD_IN_W;
        sample_rect_chw(
            frame.rgb, w, h,
            (ML_BANNER_ROI.x, ML_BANNER_ROI.y, ML_BANNER_ROI.w, ML_BANNER_ROI.h),
            HUD_IN_W, HUD_BANNER_H, hud_buf, hp, 0, content,
        );
        sample_rect_chw(
            frame.rgb, w, h,
            (FEED_ROI.x, FEED_ROI.y, FEED_ROI.w, FEED_ROI.h),
            HUD_IN_W, HUD_FEED_H, hud_buf, hp, HUD_BANNER_H, content,
        );
        sample_rect_chw(
            frame.rgb, w, h,
            (TOP_ROI.x, TOP_ROI.y, TOP_ROI.w, TOP_ROI.h),
            HUD_IN_W, HUD_TOP_H, hud_buf, hp, HUD_BANNER_H + HUD_FEED_H, content,
        );
        sample_rect_chw(
            frame.rgb, w, h,
            (CENTER_ROI.x, CENTER_ROI.y, CENTER_ROI.w, CENTER_ROI.h),
            HUD_IN_W, HUD_CENTER_H, hud_buf, hp,
            HUD_BANNER_H + HUD_FEED_H + HUD_TOP_H, content,
        );
        sample_rect_chw(
            frame.rgb, w, h,
            (ALIVE_ROI.x, ALIVE_ROI.y, ALIVE_ROI.w, ALIVE_ROI.h),
            HUD_IN_W, HUD_ALIVE_H, hud_buf, hp,
            HUD_BANNER_H + HUD_FEED_H + HUD_TOP_H + HUD_CENTER_H, content,
        );
        let bp = BANNER_IN_H * BANNER_IN_W;
        sample_rect_chw(
            frame.rgb, w, h,
            (EV_BANNER_ROI.x, EV_BANNER_ROI.y, EV_BANNER_ROI.w, EV_BANNER_ROI.h),
            BANNER_IN_W, BANNER_IN_H, banner_buf, bp, 0, content,
        );
        let cp = CENTER_IN_H * CENTER_IN_W;
        sample_rect_chw(
            frame.rgb, w, h,
            (EV_CENTER_ROI.x, EV_CENTER_ROI.y, EV_CENTER_ROI.w, EV_CENTER_ROI.h),
            CENTER_IN_W, CENTER_IN_H, center_buf, cp, 0, content,
        );
        Some(())
    }
}


impl Vision {
    pub fn new() -> Self {
        Self::with_content(None)
    }

    fn with_content(content: Option<ContentMap>) -> Self {
        Self {
            previous: vec![0; CANON_W * CANON_H],
            luma: vec![0; CANON_W * CANON_H],
            baseline: Baseline::default(),
            frames: 0,
            feed_active: false,
            feed_quiet: 0,
            feed_last_emit: None,
            feed_pending: VecDeque::new(),
            feed_prev_mask: vec![0; FEED_ROI.w * FEED_ROI.h],
            feed_prev_band: None,
            feed_prev_peak: None,
            feed_extra_new: Vec::new(),
            center_state: None,
            center_quiet: 0,
            dead_until: None,
            content,
            hud_squeeze: 1.0,
            window_size: None,
            reseat_warmup: 0,
            static_frames: 0,
            menu_frames: 0,
            cut_menu: false,
            bright_frames: 0,
            alive_frames: 0,
            non_gameplay: false,
            cut_pending: false,
            ml: None,
            ml_last: None,
        }
    }

    /// Production detector: the embedded tract-onnx CNN is the event source
    /// and the fail-closed screen-state gate (lobby_menu / loading / uncertain
    /// => no events). Model load failure leaves the lens faulted, so every
    /// frame fails closed instead of falling back to un-gated rules.
    pub fn production() -> Self {
        let mut vision = Self::with_content(None);
        vision.ml = Some(ml::MlLens::from_bytes(ML_MODEL_BYTES));
        vision
    }

    fn set_content(&mut self, content: Option<ContentMap>) -> bool {
        if self.content == content {
            return false;
        }
        self.content = content;
        true
    }

    /// Re-anchor the HUD ROI mapping after the game window moved, resized or
    /// went fullscreen mid-session. The same scene at a new scale has
    /// different pixel-level foreground/edge ratios, so the quiet background
    /// model is re-learned for the new geometry over a short warm-up instead
    /// of reporting an in-flight feed as a fresh event.
    fn reseat_content(&mut self, content: Option<ContentMap>) {
        if self.set_content(content) {
            self.reseat_warmup = RESEAT_WARMUP_FRAMES;
            self.static_frames = 0;
            self.menu_frames = 0;
            self.cut_menu = false;
            self.alive_frames = 0;
            self.bright_frames = 0;
        }
    }

    fn clear_feed_tracking(&mut self) {
        self.feed_prev_mask.fill(0);
        self.feed_prev_band = None;
        self.feed_prev_peak = None;
        self.feed_extra_new.clear();
    }

    /// Spans of kill-feed rows that arrived below the top row in the same
    /// sample interval. A multi-kill popup inserts two to four rows between
    /// two 3 Hz samples; only the topmost band changes shape relative to the
    /// previous frame, so the rows below it are recovered by anchoring last
    /// frame's top row: every band above the anchored row is new. Returns
    /// oldest-first (bottom row first) so the caller can queue them before
    /// the newest top row. A feed that merely appeared with several rows at
    /// once is left alone: those may be rows that predate the capture, and
    /// the existing top-row path already reports the newest one.
    fn extra_new_feed_bands(
        &self,
        mask: &[u8],
        band_spans: &[(usize, usize)],
        width: usize,
    ) -> Vec<(usize, usize)> {
        if band_spans.len() <= 1 {
            return Vec::new();
        }
        let Some(previous_band) = self.feed_prev_band else {
            return Vec::new();
        };
        let anchor = band_spans.iter().position(|&(start, end)| {
            if start + 2 < previous_band.0 {
                return false;
            }
            let change = band_relative_shape_change(
                mask,
                (start, end),
                &self.feed_prev_mask,
                previous_band,
                width,
            );
            let same_position = start.abs_diff(previous_band.0) <= 2;
            change.shape <= FEED_SHAPE_CHANGE_MIN
                || change.current_subset_previous
                || (change.previous_subset_current && same_position)
                || (change.only_previous > 0
                    && change.previous_cells > 0
                    && (change.only_current as f32)
                        <= (change.previous_cells as f32) * FEED_FADE_NEW_CELL_RATIO)
        });
        match anchor {
            Some(index) if index > 1 => band_spans[1..index].iter().rev().copied().collect(),
            _ => Vec::new(),
        }
    }

    /// Drop in-flight HUD state when a different screen takes over (menu,
    /// loading screen, map change). A geometric ROI re-seat deliberately
    /// keeps this state; a scene replacement must not.
    fn reset_hud_state(&mut self) {
        self.feed_active = false;
        self.feed_quiet = 0;
        self.feed_last_emit = None;
        self.feed_pending.clear();
        self.clear_feed_tracking();
        self.center_state = None;
        self.center_quiet = 0;
        self.static_frames = 0;
        self.menu_frames = 0;
        self.cut_menu = false;
        self.alive_frames = 0;
        self.bright_frames = 0;
    }

    fn enter_non_gameplay(&mut self) {
        self.non_gameplay = true;
        self.dead_until = None;
        self.reset_hud_state();
    }

    /// Whole-frame change statistics between the current and previous
    /// canonical luma grids over the visible game content:
    /// (fraction changed by >= 18, Pearson correlation, mean absolute
    /// difference, current luma variance).
    fn frame_delta(&self, content: Option<ContentMap>) -> Option<(f32, f32, f32, f32)> {
        let (mut n, mut changed) = (0usize, 0usize);
        let (mut sum_a, mut sum_b) = (0.0f64, 0.0f64);
        let (mut sum_a2, mut sum_b2, mut sum_ab) = (0.0f64, 0.0f64, 0.0f64);
        let mut abs_diff = 0.0f64;
        for y in (0..CANON_H).step_by(2) {
            for x in (0..CANON_W).step_by(2) {
                if let Some(content) = content {
                    if !content.covers_output_point(x as f64 + 0.5, y as f64 + 0.5) {
                        continue;
                    }
                }
                let i = y * CANON_W + x;
                let a = self.previous[i] as f64;
                let b = self.luma[i] as f64;
                let d = (a - b).abs();
                if d >= 18.0 {
                    changed += 1;
                }
                abs_diff += d;
                sum_a += a;
                sum_b += b;
                sum_a2 += a * a;
                sum_b2 += b * b;
                sum_ab += a * b;
                n += 1;
            }
        }
        if n == 0 {
            return None;
        }
        let nf = n as f64;
        let mean_a = sum_a / nf;
        let mean_b = sum_b / nf;
        let var_a = (sum_a2 / nf - mean_a * mean_a).max(0.0);
        let var_b = (sum_b2 / nf - mean_b * mean_b).max(0.0);
        let cov = sum_ab / nf - mean_a * mean_b;
        let corr = if var_a > 1.0 && var_b > 1.0 {
            (cov / (var_a.sqrt() * var_b.sqrt())) as f32
        } else if mean_b < mean_a * 0.85 {
            // A flat prior screen (solid background) darkened into an
            // overlay keeps its (trivial) structure; it is not a new scene.
            1.0
        } else {
            0.0
        };
        Some((
            changed as f32 / n as f32,
            corr,
            (abs_diff / nf) as f32,
            var_b as f32,
        ))
    }

    /// Pearson correlation of the non-bright background pixels between the
    /// previous and current canonical luma. A darkened death overlay keeps
    /// the same scene behind its bright centre text, so the background still
    /// tracks the previous frame even when bright colour-blind text (amber /
    /// pink / white) lifts the frame variance and drags the whole-frame
    /// correlation below the scene-cut threshold. Returns `None` when either
    /// background lacks enough variance to judge.
    fn dark_background_corr(&self) -> Option<f32> {
        let (mut n, mut sa, mut sb) = (0usize, 0.0f64, 0.0f64);
        let (mut sa2, mut sb2, mut sab) = (0.0f64, 0.0f64, 0.0f64);
        for y in (0..CANON_H).step_by(2) {
            for x in (0..CANON_W).step_by(2) {
                let i = y * CANON_W + x;
                let b = self.luma[i];
                if b >= SCENE_CUT_DARK_BG_MAX {
                    continue;
                }
                let a = self.previous[i] as f64;
                let bf = b as f64;
                n += 1;
                sa += a;
                sb += bf;
                sa2 += a * a;
                sb2 += bf * bf;
                sab += a * bf;
            }
        }
        if n == 0 {
            return None;
        }
        let nf = n as f64;
        let ma = sa / nf;
        let mb = sb / nf;
        let va = (sa2 / nf - ma * ma).max(0.0);
        let vb = (sb2 / nf - mb * mb).max(0.0);
        if va > 1.0 && vb > 1.0 {
            let cov = sab / nf - ma * mb;
            Some((cov / (va.sqrt() * vb.sqrt())) as f32)
        } else {
            None
        }
    }

    /// Record the physical size of the captured game window so ultrawide HUD
    /// geometry is normalised back to the 16:9 calibration. Changing the
    /// aspect changes the normalised feature scale, so re-learn the quiet
    /// model over the same short warm-up used for a content re-seat while
    /// keeping session state such as the death hold intact.
    fn set_window_size(&mut self, width: u32, height: u32) {
        let size = Some((width, height));
        let squeeze = hud_squeeze_for_size(width, height);
        if self.window_size == size && (self.hud_squeeze - squeeze).abs() <= f32::EPSILON {
            return;
        }
        self.window_size = size;
        self.hud_squeeze = squeeze;
        if self.frames > 0 {
            self.reseat_warmup = RESEAT_WARMUP_FRAMES;
            self.static_frames = 0;
            self.menu_frames = 0;
            self.cut_menu = false;
            self.alive_frames = 0;
            self.bright_frames = 0;
        }
    }

    fn sample_canonical(&mut self, frame: &Frame) -> Option<()> {
        if frame.rows().is_none() {
            return None;
        }
        for y in 0..CANON_H {
            let sy = y * frame.height / CANON_H;
            for x in 0..CANON_W {
                let sx = x * frame.width / CANON_W;
                let src = (sy * frame.width + sx) * 3;
                self.luma[y * CANON_W + x] =
                    luma(frame.rgb[src], frame.rgb[src + 1], frame.rgb[src + 2]);
            }
        }
        Some(())
    }

    /// Mean luma of the game window's visible content. When a Wayland output
    /// is captured, desktop pixels outside a partially offscreen window must
    /// not dilute the darkening signal used to recognise the death overlay.
    fn visible_luma(&self) -> f32 {
        let whole_frame =
            || self.luma.iter().map(|&v| v as u64).sum::<u64>() as f32 / (CANON_W * CANON_H) as f32;
        let Some(content) = self.content else {
            return whole_frame();
        };
        let mut sum = 0u64;
        let mut count = 0usize;
        for y in 0..CANON_H {
            for x in 0..CANON_W {
                if content.covers_output_point(x as f64 + 0.5, y as f64 + 0.5) {
                    sum += self.luma[y * CANON_W + x] as u64;
                    count += 1;
                }
            }
        }
        if count == 0 {
            whole_frame()
        } else {
            sum as f32 / count as f32
        }
    }

    /// Luma floor for kill-feed glyphs, relative to the ROI's dark background.
    /// The feed pill dominates the ROI while thin low-contrast glyphs sit above
    /// it, so the 20th percentile estimates that pill/background even when the
    /// surrounding night map is almost black. Other ROIs keep the bright-HUD
    /// floor so menu, smoke and centre-banner gates are not widened.
    fn feed_fg_floor(&self, roi: Rect, content: Option<ContentMap>) -> u8 {
        let mut hist = [0u32; 256];
        let mut count = 0usize;
        for yy in 0..roi.h {
            for xx in 0..roi.w {
                let u = (roi.x + xx) as f64 + 0.5;
                let v = (roi.y + yy) as f64 + 0.5;
                let (cx, cy) = match content {
                    Some(content) => {
                        let (x, y) = content.point(u, v);
                        if x < 0.0
                            || y < 0.0
                            || x >= CANON_W as f64
                            || y >= CANON_H as f64
                        {
                            continue;
                        }
                        (x.floor() as usize, y.floor() as usize)
                    }
                    None => (u.floor() as usize, v.floor() as usize),
                };
                hist[self.luma[cy * CANON_W + cx] as usize] += 1;
                count += 1;
            }
        }
        if count == 0 {
            return 145;
        }
        let target = count / 5;
        let mut seen = 0usize;
        let mut background = 0u8;
        for (value, &n) in hist.iter().enumerate() {
            seen += n as usize;
            if seen > target {
                background = value as u8;
                break;
            }
        }
        (u16::from(background) + HUD_DIM_FG_CONTRAST)
            .clamp(u16::from(HUD_DIM_FG_MIN), 145) as u8
    }

    fn feature(
        &mut self,
        frame: &Frame,
        roi: Rect,
        content: Option<ContentMap>,
        previous_same: bool,
    ) -> Features {
        if content.is_some_and(|content| map_roi(roi, content).is_none()) {
            if roi == FEED_ROI {
                self.clear_feed_tracking();
            }
            return Features::default();
        }
        let fg_floor = if roi == FEED_ROI {
            self.feed_fg_floor(roi, content)
        } else {
            145
        };
        // Every canonical cell is sampled on a 2x2 sub-grid. A single sample
        // per cell aliases thin HUD glyph strokes whenever the capture scale
        // is not an integer multiple of the canonical grid (21:9/32:9 windows
        // squashed into 640x360, fractional UI scales): a stroke narrower
        // than a cell is hit or missed depending on its phase.
        const SUB: usize = 2;
        const SUB_SQ: usize = SUB * SUB;
        const BACKGROUND: u8 = CELL_BACKGROUND;
        let mut sampled = 0usize;
        let mut min_col = roi.w;
        let mut max_col = 0usize;
        let mut fg = 0usize;
        let mut white = 0usize;
        let mut gold = 0usize;
        let mut red = 0usize;
        let mut cyan = 0usize;
        let mut warm = 0usize;
        let mut cool = 0usize;
        let mut edges = 0usize;
        let mut changed = 0usize;
        let mut min_x = roi.w;
        let mut max_x = 0usize;
        let mut rows = [0u16; CANON_H];
        let mut gold_rows = [0u16; CANON_H];
        let mut cyan_rows = [0u16; CANON_H];
        // `roi` is the canonical HUD anchor and every (xx, yy) below is a
        // canonical window pixel that `ContentMap::point` maps into the
        // captured frame, so mask/rows/span_x stay in the window's upright
        // canonical axes for 90/180/270-degree and flipped outputs.
        let mut mask = [0u8; CANON_W * CANON_H];

        let sample_pixel =
            |xx: usize, yy: usize, sub_x: usize, sub_y: usize| -> Option<(u8, u8, u8, usize)> {
                let u = (roi.x + xx) as f64 + (sub_x as f64 + 0.5) / SUB as f64;
                let v = (roi.y + yy) as f64 + (sub_y as f64 + 0.5) / SUB as f64;
                let (sx, sy, ci) = match content {
                    Some(content) => {
                        let (x, y) = content.point(u, v);
                        if x < 0.0
                            || y < 0.0
                            || x >= CANON_W as f64
                            || y >= CANON_H as f64
                        {
                            return None;
                        }
                        let sx = (x * frame.width as f64 / CANON_W as f64).floor() as usize;
                        let sy = (y * frame.height as f64 / CANON_H as f64).floor() as usize;
                        if sx >= frame.width || sy >= frame.height {
                            return None;
                        }
                        let cx = x.floor() as usize;
                        let cy = y.floor() as usize;
                        (sx, sy, cy * CANON_W + cx)
                    }
                    None => {
                        let sx = (u * frame.width as f64 / CANON_W as f64).floor() as usize;
                        let sy = (v * frame.height as f64 / CANON_H as f64).floor() as usize;
                        if sx >= frame.width || sy >= frame.height {
                            return None;
                        }
                        let cx = u.floor() as usize;
                        let cy = v.floor() as usize;
                        (sx, sy, cy * CANON_W + cx)
                    }
                };
                let src = (sy * frame.width + sx) * 3;
                Some((
                    frame.rgb[src],
                    frame.rgb[src + 1],
                    frame.rgb[src + 2],
                    ci,
                ))
            };

        // First pass: build the foreground cell mask. A qualifying bright
        // snow/sky region is hard to tell from glyph foreground from luma
        // alone, so connectivity to the ROI border is resolved before the
        // colour and stroke statistics are accumulated.
        for yy in 0..roi.h {
            for xx in 0..roi.w {
                let mut cell_samples = 0usize;
                let mut cell_fg = 0usize;
                let mut cell_protected = false;
                for sub_y in 0..SUB {
                    for sub_x in 0..SUB {
                        let Some((r, g, b, ci)) = sample_pixel(xx, yy, sub_x, sub_y) else {
                            continue;
                        };
                        cell_samples += 1;
                        let (is_fg, _, is_gold, is_red, _) = classify(r, g, b, fg_floor);
                        cell_fg += is_fg as usize;
                        cell_protected |= is_gold || is_red;
                        if previous_same && self.luma[ci].abs_diff(self.previous[ci]) >= 18 {
                            changed += 1;
                        }
                    }
                }
                if cell_samples == 0 {
                    continue;
                }
                sampled += cell_samples;
                min_col = min_col.min(xx);
                max_col = max_col.max(xx);
                let mut cell = cell_fg as u8;
                if cell_protected {
                    cell |= CELL_PROTECTED;
                }
                mask[yy * roi.w + xx] = cell;
            }
        }
        if sampled == 0 {
            if roi == FEED_ROI {
                self.clear_feed_tracking();
            }
            return Features::default();
        }
        mask_boundary_background(&mut mask[..roi.w * roi.h], roi.w, roi.h, BACKGROUND);

        // Second pass: accumulate glyph colour and extent only from
        // foreground not belonging to the border-connected scene background.
        // Pixel change stays scene-wide so a darkened death overlay or a
        // shifted feed row still registers even when its dark backing is not
        // foreground.
        let mut row_peak = [0u8; CANON_H];
        for yy in 0..roi.h {
            for xx in 0..roi.w {
                let idx = yy * roi.w + xx;
                let cell = mask[idx];
                let cell_fg = cell & CELL_FG_MASK;
                if cell_fg == 0 || cell & BACKGROUND != 0 {
                    continue;
                }
                let cell_fg = cell_fg as usize;
                fg += cell_fg;
                min_x = min_x.min(xx);
                max_x = max_x.max(xx);
                rows[yy] = rows[yy].saturating_add(cell_fg as u16);
                let mut cell_gold = 0u16;
                let mut cell_cyan = 0u16;
                let mut cell_warm = 0u16;
                let mut cell_cool = 0u16;
                let mut cell_peak = 0u8;
                let is_center = roi == CENTER_ROI;
                for sub_y in 0..SUB {
                    for sub_x in 0..SUB {
                        let Some((r, g, b, _)) = sample_pixel(xx, yy, sub_x, sub_y) else {
                            continue;
                        };
                        let (_, w, go, re, cya) = classify(r, g, b, fg_floor);
                        white += w as usize;
                        red += re as usize;
                        // The kill feed ORs the colour-blind-tolerant accent
                        // into its gold/cyan marker counts. Centre banners
                        // keep those fixed gates for the default palette and
                        // separately count the warm/cool accent hue families
                        // so recoloured chicken-dinner, death, kill and knock
                        // banners are not missed (or read as the wrong kind).
                        let (warm_accent, cool_accent) = if roi == FEED_ROI || is_center {
                            hud_accent(r, g, b)
                        } else {
                            (false, false)
                        };
                        if is_center {
                            cell_warm = cell_warm.saturating_add(warm_accent as u16);
                            cell_cool = cell_cool.saturating_add(cool_accent as u16);
                        }
                        cell_gold = cell_gold
                            .saturating_add((go || (roi == FEED_ROI && warm_accent)) as u16);
                        cell_cyan = cell_cyan
                            .saturating_add((cya || (roi == FEED_ROI && cool_accent)) as u16);
                        if roi == FEED_ROI {
                            cell_peak = cell_peak.max(luma(r, g, b));
                        }
                    }
                }
                gold += cell_gold as usize;
                cyan += cell_cyan as usize;
                warm += cell_warm as usize;
                cool += cell_cool as usize;
                gold_rows[yy] = gold_rows[yy].saturating_add(cell_gold);
                cyan_rows[yy] = cyan_rows[yy].saturating_add(cell_cyan);
                if roi == FEED_ROI {
                    row_peak[yy] = row_peak[yy].max(cell_peak);
                }
            }
        }

        // A window that spills past the output only exposes part of the ROI.
        // Normalise by the sampled (visible) pixels so the off-screen rest
        // does not dilute fg/edge/red or shrink the text span.
        let count = sampled as f32;
        let visible_w = max_col.saturating_sub(min_col) + 1;
        let retained = |nx: usize, ny: usize| -> u8 {
            let value = mask[ny * roi.w + nx];
            if value & BACKGROUND == 0 {
                value & CELL_FG_MASK
            } else {
                0
            }
        };
        let mut fg_cells = 0usize;
        let mut solid_cells = 0usize;
        for yy in 0..roi.h {
            for xx in 0..roi.w {
                let idx = yy * roi.w + xx;
                let cell = mask[idx] & CELL_FG_MASK;
                if cell == 0 || mask[idx] & BACKGROUND != 0 {
                    continue;
                }
                fg_cells += 1;
                let left = if xx > 0 { retained(xx - 1, yy) } else { 0 };
                let right = if xx + 1 < roi.w {
                    retained(xx + 1, yy)
                } else {
                    0
                };
                let up = if yy > 0 { retained(xx, yy - 1) } else { 0 };
                let down = if yy + 1 < roi.h {
                    retained(xx, yy + 1)
                } else {
                    0
                };
                if left > 0 && right > 0 && up > 0 && down > 0 {
                    solid_cells += 1;
                }
                if right > 0 {
                    edges += cell.min(right) as usize;
                }
                if down > 0 {
                    edges += cell.min(down) as usize;
                }
            }
        }
        let solid = if fg_cells == 0 {
            0.0
        } else {
            solid_cells as f32 / fg_cells as f32
        };
        // Text creates both bright pixels and transitions. Counting occupied
        // rows gives a cheap horizontal-band check without OCR.
        let row_min = ((visible_w / 32).max(2) * SUB_SQ) as u16;
        let mut bands = 0u8;
        let mut in_band = false;
        let mut band_len = 0u8;
        let mut tallest_band = 0u8;
        let mut band_start = 0usize;
        let mut top_band = None;
        let mut band_spans: Vec<(usize, usize)> = Vec::new();
        for yy in 0..roi.h {
            let on = rows[yy] >= row_min;
            if on {
                if !in_band {
                    band_start = yy;
                    bands = bands.saturating_add(1);
                }
                band_len = band_len.saturating_add(1);
            } else if in_band {
                tallest_band = tallest_band.max(band_len);
                if top_band.is_none() {
                    top_band = Some((band_start, yy));
                }
                if roi == FEED_ROI {
                    band_spans.push((band_start, yy));
                }
                band_len = 0;
            }
            in_band = on;
        }
        if in_band {
            tallest_band = tallest_band.max(band_len);
            if top_band.is_none() {
                top_band = Some((band_start, roi.h));
            }
            if roi == FEED_ROI {
                band_spans.push((band_start, roi.h));
            }
        }
        // PUBG's kill feed inserts each new row at the top and shifts older
        // rows down. The cyan knock / gold headshot marker of an older row
        // stays inside FEED_ROI after the shift, so counting these accents
        // over the whole ROI misattributes the old marker to the new finish
        // kill row. Use only the topmost text band for the feed's marker
        // classification; centre banners and other ROIs keep full-ROI counts.
        let (top_gold, top_cyan) = top_band.map_or((0usize, 0usize), |(start, end)| {
            (
                gold_rows[start..end]
                    .iter()
                    .map(|&value| value as usize)
                    .sum(),
                cyan_rows[start..end]
                    .iter()
                    .map(|&value| value as usize)
                    .sum(),
            )
        });
        let mut extra_feed_bands: Vec<(usize, usize)> = Vec::new();
        let (top_shape_changed, top_band_replaced, top_fading) = if roi == FEED_ROI {
            self.feed_extra_new.clear();
            if let Some((start, end)) = top_band {
                if previous_same {
                    extra_feed_bands = self.extra_new_feed_bands(
                        &mask[..roi.w * roi.h],
                        &band_spans,
                        roi.w,
                    );
                }
                let peak = row_peak[start..end].iter().copied().max().unwrap_or(0);
                let mut shape = 0.0f32;
                let mut same_band = false;
                let mut replaced = false;
                let mut change = BandShapeChange::default();
                if previous_same {
                    if let Some(previous_band) = self.feed_prev_band {
                        // A band that appeared well above the previous top
                        // band is a new row. Otherwise compare the band's
                        // content relative to its own top edge: a row that
                        // merely shifted down keeps the same glyph mask and
                        // must not look like a fresh event.
                        if start + 2 < previous_band.0 {
                            shape = 1.0;
                            replaced = true;
                        } else {
                            change = band_relative_shape_change(
                                &mask[..roi.w * roi.h],
                                (start, end),
                                &self.feed_prev_mask,
                                previous_band,
                                roi.w,
                            );
                            let same_position = start.abs_diff(previous_band.0) <= 2;
                            same_band = change.shape <= FEED_SHAPE_CHANGE_MIN
                                || change.current_subset_previous
                                || (change.previous_subset_current && same_position);
                            shape = if same_band { 0.0 } else { change.shape };
                            replaced = !same_band
                                && !change.previous_subset_current
                                && !change.current_subset_previous;
                        }
                    } else {
                        // No previous band (for example after feed tracking
                        // was cleared) keeps the original absolute comparison,
                        // where the cleared mask makes the current band look
                        // new.
                        let mut changed_cells = 0usize;
                        let mut cells = 0usize;
                        for yy in start..end {
                            for xx in 0..roi.w {
                                let idx = yy * roi.w + xx;
                                let current = (mask[idx] & CELL_FG_MASK) != 0
                                    && (mask[idx] & BACKGROUND) == 0;
                                let previous =
                                    self.feed_prev_mask.get(idx).copied().unwrap_or(0) != 0;
                                if current != previous {
                                    changed_cells += 1;
                                }
                                cells += 1;
                            }
                        }
                        shape = if cells > 0 {
                            changed_cells as f32 / cells as f32
                        } else {
                            0.0
                        };
                    }
                }
                let peak_fell = self.feed_prev_peak.is_some_and(|previous| {
                    previous > 0 && (peak as f32) < (previous as f32) * FEED_FADE_PEAK_RATIO
                });
                // Under lossy compression an alpha fade no longer keeps a
                // bit-exact glyph mask: quantisation drops some foreground
                // cells and invents a few noise cells, so the band no longer
                // looks "same" (or peaks can even stay clipped). Treat a
                // mostly-dropping mask with only sparse new foreground cells
                // as a fade of the same row instead of re-emitting it.
                let compressed_fade = !same_band
                    && change.only_previous > 0
                    && change.previous_cells > 0
                    && (change.only_current as f32)
                        <= (change.previous_cells as f32) * FEED_FADE_NEW_CELL_RATIO;
                let fading = previous_same && ((same_band && peak_fell) || compressed_fade);
                self.feed_prev_mask.fill(0);
                for yy in start..end {
                    for xx in 0..roi.w {
                        let idx = yy * roi.w + xx;
                        if (mask[idx] & CELL_FG_MASK) != 0 && (mask[idx] & BACKGROUND) == 0 {
                            self.feed_prev_mask[idx] = 1;
                        }
                    }
                }
                self.feed_prev_band = Some((start, end));
                self.feed_prev_peak = (peak > 0).then_some(peak);
                (shape, replaced, fading)
            } else {
                self.clear_feed_tracking();
                (0.0, false, false)
            }
        } else {
            (0.0, false, false)
        };
        let span_x = if fg > 0 {
            (max_x.saturating_sub(min_x) + 1) as f32 / visible_w as f32
        } else {
            0.0
        };
        // Ultrawide windows keep the 16:9 HUD height but squeeze the
        // horizontal extent; a smaller in-game HUD scale shrinks both axes.
        // The 16:9 thresholds assume the default 7-row text, so normalise
        // area-like fractions (foreground, colour, change and adjacent
        // foreground edge pairs) by qx*qy and the horizontal span by qx,
        // where qx is the aspect squeeze times the text scale estimated from
        // the tallest text band. Edge pairs count foreground pixels that have
        // a foreground neighbour, so they shrink with glyph area at small HUD
        // scales rather than with its linear extent; dividing them by qx left
        // 60% HUD banners under-normalised and dropped at 1440p, 4K and 21:9.
        // Quiet frames and 1-2 row decorative bars keep the 1.0 scale.
        let text_scale = if tallest_band < 3 {
            1.0
        } else {
            (tallest_band as f32 / HUD_TEXT_ROWS).clamp(0.6, 1.0)
        };
        let line_scale = self.hud_squeeze * text_scale;
        let area_scale = line_scale * text_scale;
        let normalise_area = |value: f32| (value / area_scale).min(1.0);
        let normalise_line = |value: f32| (value / line_scale).min(1.0);
        let (feature_gold, feature_cyan) = if roi == FEED_ROI {
            (top_gold, top_cyan)
        } else {
            (gold, cyan)
        };
        if roi == FEED_ROI && !extra_feed_bands.is_empty() {
            let band_energy = normalise_area(fg as f32 / count) * 2.0
                + normalise_area(edges as f32 / count) * 1.2;
            let background_energy =
                self.baseline.feed_fg * 2.0 + self.baseline.feed_edge * 1.2;
            self.feed_extra_new = extra_feed_bands
                .iter()
                .map(|&(start, end)| {
                    let band_gold: usize =
                        gold_rows[start..end].iter().map(|&value| value as usize).sum();
                    let band_cyan: usize =
                        cyan_rows[start..end].iter().map(|&value| value as usize).sum();
                    let band_gold = normalise_area(band_gold as f32 / count);
                    let band_cyan = normalise_area(band_cyan as f32 / count);
                    if band_gold > 0.0016 {
                        (
                            EventKind::Headshot,
                            (0.55 + band_gold * 80.0).min(0.98),
                        )
                    } else if band_cyan > 0.0016 {
                        (EventKind::Knock, (0.55 + band_cyan * 70.0).min(0.95))
                    } else {
                        (
                            EventKind::Kill,
                            (0.48 + (band_energy - background_energy) * 2.0).min(0.94),
                        )
                    }
                })
                .collect();
        }
        Features {
            fg: normalise_area(fg as f32 / count),
            white: normalise_area(white as f32 / count),
            gold: normalise_area(feature_gold as f32 / count),
            red: normalise_area(red as f32 / count),
            cyan: normalise_area(feature_cyan as f32 / count),
            warm: normalise_area(warm as f32 / count),
            cool: normalise_area(cool as f32 / count),
            edge: normalise_area(edges as f32 / count),
            solid,
            span_x: normalise_line(span_x),
            bands,
            changed: normalise_area(changed as f32 / count),
            top_shape_changed,
            top_band_replaced,
            top_fading,
            coverage: (sampled as f32 / SUB_SQ as f32) / (roi.w * roi.h) as f32,
        }
    }

    pub fn analyze(&mut self, frame: &Frame, now: Instant) -> Vec<Detection> {
        if self.ml.is_some() {
            return self.analyze_ml(frame, now);
        }
        self.analyze_rules(frame, now)
    }

    /// Fail-closed CNN path used in production. The screen-state head gates
    /// every event (lobby_menu / loading / low-confidence state => nothing is
    /// emitted) and the lens' EMA smoothing + consecutive-frame confirmation
    /// turns a multi-frame banner into a single emitted event.
    fn analyze_ml(&mut self, frame: &Frame, now: Instant) -> Vec<Detection> {
        let step = match self.ml.as_mut() {
            Some(lens) => lens.step(frame, self.content, now),
            None => None,
        };
        let Some(step) = step else {
            // No model verdict (load failure, inference error, malformed
            // frame): fail closed. `non_gameplay` stays latched so a
            // downstream death hold can never arm from a fault.
            self.non_gameplay = true;
            self.ml_last = None;
            return Vec::new();
        };
        self.ml_last = Some((
            step.state,
            step.state_prob,
            step.event,
            step.event_prob,
            step.health_hud,
            step.gate_open,
        ));
        self.non_gameplay = !step.gate_open;
        let mut out = Vec::new();
        if let Some(det) = step.emit {
            if det.kind == EventKind::Headshot {
                // A headshot kill is still a kill: mirror the rule engine's
                // same-instant headshot + kill pair.
                out.push(Detection {
                    kind: EventKind::Kill,
                    confidence: det.confidence * 0.95,
                    roi: ml::SOURCE,
                });
            }
            out.push(det);
        }
        out
    }

    /// Diagnostic view of the last CNN verdict: (state class, state prob,
    /// event class, event prob, health HUD present, gate open).
    pub fn ml_verdict(&self) -> Option<(&'static str, f32, &'static str, f32, bool, bool)> {
        self.ml_last.map(|(s, sp, e, ep, health, gate)| {
            (
                ml::STATE_CLASSES[s],
                sp,
                ml::EVENT_CLASSES[e],
                ep,
                health,
                gate,
            )
        })
    }

    fn analyze_rules(&mut self, frame: &Frame, now: Instant) -> Vec<Detection> {
        if self.sample_canonical(frame).is_none() {
            return Vec::new();
        }
        let first = self.frames == 0;
        let reseating = self.reseat_warmup > 0;
        let previous_same = !first && !reseating;
        let content = self.content;
        let feed = self.feature(frame, FEED_ROI, content, previous_same);
        let center = self.feature(frame, CENTER_ROI, content, previous_same);
        let alive = self.feature(frame, ALIVE_ROI, content, previous_same);
        let cur_luma = self.visible_luma();
        if first {
            // Seed the quiet model from the first real frame so a lobby or
            // loading screen already on screen at launch is its own baseline
            // instead of a fixed guess.
            self.baseline = Baseline {
                feed_fg: feed.fg,
                feed_edge: feed.edge,
                center_fg: center.fg,
                center_edge: center.edge,
                center_gold: center.gold,
                center_red: center.red,
                center_white: center.white,
                global_luma: cur_luma,
            };
            std::mem::swap(&mut self.previous, &mut self.luma);
            self.frames += 1;
            return Vec::new();
        }
        if reseating {
            // The ROI mapping just moved: the rendered frame can still trail
            // the new rect for a frame, and the HUD ratios differ from the old
            // geometry. Snapshot the quiet model from the new mapping and hold
            // detections until it settles, so an in-flight feed is not
            // reported a second time while a fresh row still trips `changed`.
            self.baseline = Baseline {
                feed_fg: feed.fg,
                feed_edge: feed.edge,
                center_fg: center.fg,
                center_edge: center.edge,
                center_gold: center.gold,
                center_red: center.red,
                center_white: center.white,
                global_luma: cur_luma,
            };
            self.reseat_warmup -= 1;
            std::mem::swap(&mut self.previous, &mut self.luma);
            self.frames += 1;
            return Vec::new();
        }
        let global_delta = cur_luma - self.baseline.global_luma;
        let baseline_ready = self.frames >= 2;
        let darkened =
            baseline_ready && cur_luma < self.baseline.global_luma * 0.76 && global_delta < -16.0;

        // ── screen context: scene cuts and non-gameplay screens ─────────
        // Survival HUD: the bottom-centre health bar only exists while a
        // player is alive in a match. Its presence says the sampled screen is
        // still in-match (the local player, or the spectated player); a lobby
        // or loading screen has none.
        let alive_hud = baseline_ready
            && !darkened
            && alive.bands >= 1
            && alive.bands <= 3
            && alive.fg >= ALIVE_HUD_MIN_FG
            && alive.white >= ALIVE_HUD_MIN_WHITE
            && alive.span_x >= ALIVE_HUD_MIN_SPAN;
        // Anchored white centre UI text without kill/knock/chicken accent
        // colours. A lobby or loading screen keeps this menu text on screen
        // far longer than an in-match banner, even while its background
        // animates and the whole-frame stillness latch never trips.
        let menu_text = baseline_ready
            && !darkened
            && center.bands >= 1
            && center.bands <= 4
            && (0.014..=0.55).contains(&center.fg)
            && center.edge >= 0.012
            && center.span_x >= 0.20
            && center.white > 0.010
            && center.red < 0.002
            && center.cyan < 0.0025
            && center.gold < 0.010
            && center.warm < 0.010
            && center.cool < 0.0025;
        // A menu frame has no survival HUD; during spectating the survival
        // HUD is still on screen (the spectated player's health bar), so a
        // white knockout banner can never read as a menu.
        let menu_frame = menu_text && !alive_hud;
        // Two or more anchored white text rows without a survival HUD is the
        // lobby menu (title + entries) or a loading title + tip, not a
        // single-line in-match kill/knock banner.
        let menu_headline = menu_frame && center.bands >= 2;
        if let Some((changed, corr, motion, cur_var)) = self.frame_delta(self.content) {
            // A darkened death overlay keeps the same scene behind its bright
            // centre text. Brighter colour-blind death text lifts the frame
            // variance enough to drag the whole-frame correlation below the
            // cut threshold, so also require that the dark background itself
            // no longer tracks the previous frame before calling a cut.
            let kept_scene = darkened
                && self
                    .dark_background_corr()
                    .is_some_and(|bg| bg >= SCENE_CUT_OVERLAY_CORR_MIN);
            if changed >= SCENE_CUT_CHANGE_MIN
                && corr < SCENE_CUT_CORR_MAX
                && cur_var >= SCENE_CUT_VAR_MIN
                && !kept_scene
            {
                // A lobby, loading screen or map change replaced the screen.
                // The old background model and in-flight HUD state describe a
                // different scene, so re-learn before attributing anything.
                // The death hold is kept: the killcam/spectator view begins
                // with the same kind of cut. A still replacement with centred
                // UI text and no survival HUD is classified immediately; an
                // animated lobby/loading screen is caught by the persistent
                // menu-text latch below.
                self.reset_hud_state();
                self.non_gameplay = false;
                self.cut_pending = true;
                self.reseat_warmup = RESEAT_WARMUP_FRAMES;
                std::mem::swap(&mut self.previous, &mut self.luma);
                self.frames += 1;
                return Vec::new();
            }
            let still = motion < STATIC_MOTION_MAX;
            // A kill-feed row in the top-right ROI is match HUD (the killer's
            // row lingers into the death cam), never a lobby/loading
            // signature. Only centred UI text marks a menu/loading screen; a
            // feed row alone must not latch non-gameplay and drop the death
            // hold.
            let centered_text = center.bands > 0;
            if self.cut_pending {
                self.cut_pending = false;
                if still && centered_text && !darkened && !alive_hud {
                    self.enter_non_gameplay();
                } else if menu_headline {
                    self.cut_menu = true;
                }
            }
            if !menu_frame {
                self.cut_menu = false;
            }
            if !self.non_gameplay {
                if !darkened && !alive_hud {
                    // Static lobby/loading screen: still for 6 frames with
                    // centred UI text. Never while the survival HUD says we
                    // are still in a match, and never from a lingering
                    // kill-feed row alone: a still spectated or death-cam
                    // frame must not latch the lobby state and drop the hold.
                    if still && centered_text {
                        self.static_frames = self.static_frames.saturating_add(1);
                        if self.static_frames >= STATIC_SCREEN_FRAMES {
                            self.enter_non_gameplay();
                        }
                    } else {
                        self.static_frames = 0;
                    }
                    // Animated lobby/loading screen: the background keeps
                    // moving, so stillness never trips. Persistent white menu
                    // text in the centre ROI without a survival HUD is the
                    // menu signature; in-match banners are transient and the
                    // survival HUD is on screen alongside them, and kill/
                    // chicken banners carry red/gold accents.
                    if menu_text {
                        self.menu_frames = self.menu_frames.saturating_add(1);
                        if self.menu_frames >= MENU_SCREEN_FRAMES {
                            self.enter_non_gameplay();
                        }
                    } else {
                        self.menu_frames = 0;
                    }
                } else {
                    self.static_frames = 0;
                    self.menu_frames = 0;
                }
            } else if still || menu_frame {
                // Still a menu/loading frame: an animated lobby is not the
                // survival HUD coming back.
                self.alive_frames = 0;
            } else {
                // Moving frames without menu text: the new match and its
                // survival HUD have returned after the lobby/loading screen.
                self.alive_frames = self.alive_frames.saturating_add(1);
                if self.alive_frames >= ALIVE_SCREEN_FRAMES {
                    self.non_gameplay = false;
                    self.alive_frames = 0;
                    self.static_frames = 0;
                    self.menu_frames = 0;
                    self.cut_menu = false;
                    self.dead_until = None;
                    self.bright_frames = 0;
                    self.reseat_warmup = RESEAT_WARMUP_FRAMES;
                    std::mem::swap(&mut self.previous, &mut self.luma);
                    self.frames += 1;
                    return Vec::new();
                }
            }
        }
        // Sustained menu text is already menu UI even before the full
        // non-gameplay latch: a fresh in-match banner is read on its first
        // frame (before this window), but rotating loading tips or lobby
        // items are not new Knock banners.
        let menu_ui_active = self.menu_frames >= MENU_CONFIRM_FRAMES || self.cut_menu;
        let mut detections = Vec::new();

        // ── centre banner: chicken / death / kill / knock ────────────────
        let center_energy = center.fg * 2.0 + center.edge;
        let center_bg = self.baseline.center_fg * 2.0 + self.baseline.center_edge;
        let center_present = baseline_ready
            && center.bands >= 1
            && center.bands <= 4
            && center.solid < HUD_SOLID_MAX
            && (0.014..=0.55).contains(&center.fg)
            && center.edge >= 0.012
            && center.span_x >= 0.20
            && ((center_energy - center_bg) > 0.024 || center.changed > 0.018);
        // A clipped center ROI can expose only a sliver of a death banner.
        // Keep the full-ROI thresholds for normal/X11 captures, but accept the
        // same darkening plus red/white text evidence at lower foreground and
        // edge fractions once part of the ROI is outside the output.
        let clipped_center = center.coverage < 0.98;
        let center_fg_min = if clipped_center { 0.003 } else { 0.012 };
        let center_edge_min = if clipped_center { 0.004 } else { 0.010 };
        let death_visual = baseline_ready
            && !self.non_gameplay
            && darkened
            && center.bands >= 1
            && center.edge >= center_edge_min
            && center.fg >= center_fg_min
            && (center.white > 0.003 || center.red > 0.003 || center.warm > 0.003)
            && center.changed > 0.055;
        if death_visual {
            // The player is dead. Hold kill attribution across the killcam and
            // spectator flow even after the dark overlay itself fades out.
            self.dead_until = Some(now + DEATH_KILL_HOLD);
        } else if self.dead_until.is_some() && !self.non_gameplay {
            // Extend the hold while in-match killcam/spectator frames keep
            // arriving. A menu frame (persistent white centre text with no
            // survival HUD) is not in-match evidence and does not renew it,
            // so an animated lobby that never goes still cannot hold
            // attribution into the next match. A recognised lobby/loading
            // screen (above) drops the hold outright so the next match is
            // attributed again.
            if !menu_frame {
                self.dead_until = Some(now + DEATH_KILL_HOLD);
            }
        }
        let dead_hold = self.dead_until.is_some_and(|until| now < until);
        let center_kind = if self.non_gameplay || menu_ui_active {
            None
        } else if death_visual {
            Some((EventKind::Death, (0.62 + (-global_delta / 100.0)).min(0.97), "visibility"))
        } else if center_present
            && (center.gold > 0.010 || center.warm > 0.010)
            && center.fg > 0.045
            && center.span_x > 0.42
        {
            Some((
                EventKind::ChickenDinner,
                (0.62 + center.gold.max(center.warm) * 10.0).min(0.99),
                "banner",
            ))
        } else if center_present
            && (center.red > 0.0025 || center.warm > 0.0025)
            && center.span_x >= 0.24
            && !darkened
            && !dead_hold
        {
            // A held death overlay keeps red centre text on a darkened frame;
            // only the darkening transition may report Death, so the red
            // banner gate stays off while the frame still reads as darkened.
            // Colour-blind modes recolour the red kill banner toward amber
            // or yellow; those hues keep the red gate below threshold but
            // still land in the warm accent family. The amber chicken-dinner
            // banner has already matched the larger chicken geometry above.
            Some((
                EventKind::Kill,
                (0.56 + center.red.max(center.warm) * 18.0).min(0.96),
                "banner",
            ))
        } else if center_present
            && (center.white > 0.010 || center.cyan > 0.0025 || center.cool > 0.0025)
            && center.red < 0.002
            && !dead_hold
        {
            // Colour-blind modes recolour the cyan knock highlight toward
            // teal, blue, violet or green; the fixed white/cyan gates miss
            // those, so accept the cool accent hue family as well.
            Some((
                EventKind::Knock,
                (0.54 + (center.white + center.cyan.max(center.cool)) * 8.0).min(0.94),
                "banner",
            ))
        } else {
            None
        };
        if let Some((kind, confidence, roi)) = center_kind {
            if self.center_state != Some(kind) {
                detections.push(Detection {
                    kind,
                    confidence,
                    roi,
                });
                self.center_state = Some(kind);
            }
            self.center_quiet = 0;
        } else {
            self.center_quiet = self.center_quiet.saturating_add(1);
            if self.center_quiet >= 3 {
                self.center_state = None;
            }
        }

        // ── kill feed (top-right) ────────────────────────────────────────
        let feed_energy = feed.fg * 2.0 + feed.edge * 1.2;
        let feed_bg_energy = self.baseline.feed_fg * 2.0 + self.baseline.feed_edge * 1.2;
        let feed_candidate = baseline_ready
            && feed.bands >= 1
            && feed.bands <= 6
            && feed.solid < HUD_SOLID_MAX
            && (0.020..=0.55).contains(&feed.fg)
            && feed.edge >= 0.020
            && feed.span_x >= 0.24
            && ((feed_energy - feed_bg_energy) > 0.028 || feed.changed > 0.018);
        if feed_candidate {
            let quiet = self.feed_quiet;
            // A row fading through partial transparency changes most glyph
            // pixels, so raw `changed` alone looks like a new row. Require a
            // real change in the top band's glyph mask and reject a frame
            // whose peak foreground brightness is falling.
            let new_row = !self.feed_active
                || (feed.top_shape_changed > FEED_SHAPE_CHANGE_MIN
                    && !feed.top_fading
                    && (feed.changed > 0.075 || feed.top_band_replaced));
            let spacing_ok = self
                .feed_last_emit
                .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(650));
            // Rows shown while dead belong to the killer / spectated player.
            let eligible = !dead_hold && !self.non_gameplay && !menu_ui_active;
            if !eligible {
                self.feed_pending.clear();
            }
            if eligible && new_row {
                // A simultaneous multi-kill popup inserts several rows in
                // one sample interval. They are older than the top row and
                // already ordered oldest-first, so queue them ahead of it.
                let extras = self.feed_extra_new.clone();
                for (kind, confidence) in extras {
                    if self.feed_pending.len() >= FEED_PENDING_MAX {
                        self.feed_pending.pop_front();
                    }
                    self.feed_pending.push_back((kind, confidence));
                }
                // Classify the row when it first lands at the top of the
                // feed, then queue it behind the 650 ms spacing guard. Keep
                // the queue in arrival order: a squad wipe can scroll the
                // next row in before the guard opens, and the held row must
                // still be emitted instead of being forgotten.
                let (kind, confidence) = if feed.gold > 0.0016 {
                    (EventKind::Headshot, (0.55 + feed.gold * 80.0).min(0.98))
                } else if feed.cyan > 0.0016 {
                    (EventKind::Knock, (0.55 + feed.cyan * 70.0).min(0.95))
                } else {
                    (EventKind::Kill, (0.48 + (feed_energy - feed_bg_energy) * 2.0).min(0.94))
                };
                if self.feed_pending.len() >= FEED_PENDING_MAX {
                    self.feed_pending.pop_front();
                }
                self.feed_pending.push_back((kind, confidence));
            }
            if eligible && spacing_ok {
                if let Some((kind, confidence)) = self.feed_pending.pop_front() {
                    detections.push(Detection {
                        kind,
                        confidence,
                        roi: "killfeed",
                    });
                    if kind == EventKind::Headshot {
                        detections.push(Detection {
                            kind: EventKind::Kill,
                            confidence: (confidence * 0.9).min(0.9),
                            roi: "killfeed",
                        });
                    }
                    self.feed_last_emit = Some(now);
                }
            }
            self.feed_active = true;
            self.feed_quiet = 0;
            let _ = quiet;
        } else {
            self.feed_quiet = self.feed_quiet.saturating_add(1);
            if self.feed_quiet >= 3 {
                self.feed_active = false;
                self.feed_pending.clear();
            }
        }

        // Update the moving background model only while a ROI is quiet.
        if self.frames >= 2 {
            if !feed_candidate {
                self.baseline.feed_fg = self.baseline.feed_fg * 0.95 + feed.fg * 0.05;
                self.baseline.feed_edge = self.baseline.feed_edge * 0.95 + feed.edge * 0.05;
            }
            if !center_present && !death_visual {
                self.baseline.center_fg = self.baseline.center_fg * 0.95 + center.fg * 0.05;
                self.baseline.center_edge = self.baseline.center_edge * 0.95 + center.edge * 0.05;
                self.baseline.center_gold = self.baseline.center_gold * 0.95 + center.gold * 0.05;
                self.baseline.center_red = self.baseline.center_red * 0.95 + center.red * 0.05;
                self.baseline.center_white = self.baseline.center_white * 0.95 + center.white * 0.05;
            }
            // A centre banner on screen (notably the held death overlay) must
            // not let the global luma baseline drift down to the darkened
            // frame, or `darkened` would clear while the overlay is still
            // shown and its red text could be read as a kill banner.
            if !death_visual && !center_present {
                let spike = cur_luma
                    > self.baseline.global_luma * BRIGHT_SPIKE_SCALE + BRIGHT_SPIKE_OFFSET;
                if spike && self.bright_frames < BRIGHT_SPIKE_COMMIT_FRAMES {
                    // Flashbang whiteout / explosion: keep the quiet model at
                    // the scene brightness in play before the flash so the
                    // return to normal does not read as a darkened death
                    // overlay.
                    self.bright_frames = self.bright_frames.saturating_add(1);
                } else {
                    if self.bright_frames >= BRIGHT_SPIKE_COMMIT_FRAMES {
                        // Sustained new brightness: re-anchor once and follow
                        // the scene from there.
                        self.baseline.global_luma = cur_luma;
                    } else {
                        self.baseline.global_luma =
                            self.baseline.global_luma * 0.97 + cur_luma * 0.03;
                    }
                    self.bright_frames = 0;
                }
            }
        }
        // The current luma becomes the reference for the next frame.
        std::mem::swap(&mut self.previous, &mut self.luma);
        self.frames += 1;
        detections
    }
}

// ── timeline / post-roll / coalescing ─────────────────────────────

#[derive(Debug, Clone, PartialEq)]
struct TimedEvent {
    at: Instant,
    kind: EventKind,
}

#[derive(Debug, Clone, Copy)]
struct LastDetection {
    at: Instant,
    source: &'static str,
}

#[derive(Default)]
pub struct Tracker {
    events: VecDeque<TimedEvent>,
    last_kind: HashMap<EventKind, LastDetection>,
    due: Option<Instant>,
    first_due: Option<Instant>,
    last_save: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Push {
    Added,
    Duplicate,
}

impl Tracker {
    /// Compatibility wrapper for callers/tests that only know the event kind.
    /// Production passes the detection ROI through `push_from` so rows from
    /// the same kill feed keep their 650 ms cadence while a banner and its
    /// matching feed row still collapse into one event.
    pub fn push(&mut self, now: Instant, kind: EventKind) -> Push {
        self.push_from(now, kind, "")
    }

    pub fn push_from(&mut self, now: Instant, kind: EventKind, source: &'static str) -> Push {
        let same_source_cooldown = if source == KILLFEED_SOURCE
            && matches!(kind, EventKind::Kill | EventKind::Knock | EventKind::Headshot)
        {
            KILLFEED_EVENT_COOLDOWN
        } else {
            kind.cooldown()
        };
        if let Some(last) = self.last_kind.get_mut(&kind) {
            let elapsed = now.duration_since(last.at);
            if last.source != source {
                // The centre banner and its kill-feed row can classify the
                // same kill from two ROIs one sample apart. Keep the longer
                // cross-source duplicate guard, but only ever promote the
                // feed as the active observer: a feed row classified before
                // its matching banner must not be demoted back to the banner,
                // or the next genuinely distinct feed row one 3 Hz sample
                // later would hit the longer cross-source cooldown and be
                // merged away.
                if elapsed < kind.cooldown() {
                    if source == KILLFEED_SOURCE {
                        last.source = source;
                    }
                    return Push::Duplicate;
                }
            } else if elapsed < same_source_cooldown {
                return Push::Duplicate;
            }
        }
        self.last_kind
            .insert(kind, LastDetection { at: now, source });
        if self.events.len() >= 100 {
            self.events.pop_front();
        }
        self.events.push_back(TimedEvent { at: now, kind });

        // A consecutive highlight can arrive while the 10 s auto-save
        // cooldown is still open. Keep its post-roll pending until the
        // cooldown boundary instead of recording the marker with no due time
        // and losing the clip forever. When the event lands late in the
        // cooldown, its full post-roll still wins over the cooldown floor.
        let cooldown_due = self
            .last_save
            .and_then(|saved| saved.checked_add(AUTO_SAVE_COOLDOWN))
            .filter(|due| *due > now);
        let mut candidate = now + POST_ROLL;
        if let Some(cooldown_due) = cooldown_due {
            candidate = candidate.max(cooldown_due);
        }
        let first = self.first_due.get_or_insert(candidate);
        // Extend a coalesced burst up to six seconds past its first
        // post-roll deadline, so a chicken banner following a kill shares
        // the same clip instead of starting another save immediately.
        let latest = *first + Duration::from_secs(6);
        let next = candidate.min(latest);
        self.due = Some(self.due.map_or(candidate, |old| old.max(next)));
        Push::Added
    }

    pub fn pending_due(&self) -> Option<Instant> {
        self.due
    }

    #[cfg(test)]
    pub fn take_due(&mut self, now: Instant) -> bool {
        if self.due.is_some_and(|due| now >= due) {
            self.due = None;
            self.first_due = None;
            self.last_save = Some(now);
            true
        } else {
            false
        }
    }

    pub fn dismiss_due(&mut self) {
        self.due = None;
        self.first_due = None;
    }

    pub fn saved(&mut self, now: Instant) {
        self.due = None;
        self.first_due = None;
        self.last_save = Some(now);
    }

    pub fn markers(&self, end: Instant, duration: f64) -> Vec<crate::model::Marker> {
        if duration <= 0.0 {
            return Vec::new();
        }
        // `events` is oldest-first, so walk it backwards: when a clip holds
        // more than 50 events the cap must keep the newest ones (the burst
        // nearest the clip end), not the first ones of the window.
        let mut out: Vec<_> = self
            .events
            .iter()
            .rev()
            .filter_map(|event| {
                let age = end.checked_duration_since(event.at)?.as_secs_f64();
                (age <= duration).then(|| crate::model::Marker {
                    kind: event.kind.as_str().to_owned(),
                    offset_s: (duration - age).clamp(0.0, duration),
                })
            })
            .take(50)
            .collect();
        out.sort_by(|a, b| a.offset_s.total_cmp(&b.offset_s));
        out
    }

    pub fn reset_session(&mut self) {
        self.events.clear();
        self.last_kind.clear();
        self.due = None;
        self.first_due = None;
        self.last_save = None;
    }
}

static TRACK: LazyLock<Mutex<Tracker>> = LazyLock::new(|| Mutex::new(Tracker::default()));
#[cfg(test)]
static X11_READER_RESTARTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(all(test, target_os = "linux"))]
static WAYLAND_READER_RESTARTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(all(test, target_os = "linux"))]
static X11_WINDOW_REPLACEMENTS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(all(test, target_os = "linux"))]
static X11_LAST_WINDOW_ID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static APP: LazyLock<Mutex<Option<AppHandle>>> = LazyLock::new(|| Mutex::new(None));

pub fn set_app(app: AppHandle) {
    *APP.lock().unwrap() = Some(app);
}

fn emit_event(kind: &str, confidence: f32) {
    if let Some(app) = APP.lock().unwrap().clone() {
        let _ = app.emit(
            "clips://pubg-event",
            serde_json::json!({
                "kind": kind,
                "confidence": confidence,
            }),
        );
    }
}

pub fn push_detection(now: Instant, detection: &Detection) -> Push {
    let outcome = TRACK
        .lock()
        .unwrap()
        .push_from(now, detection.kind, detection.roi);
    if outcome == Push::Added {
        emit_event(detection.kind.as_str(), detection.confidence);
    }
    outcome
}

pub fn markers(end: Instant, duration: f64) -> Vec<crate::model::Marker> {
    TRACK.lock().unwrap().markers(end, duration)
}

pub fn reset_session() {
    TRACK.lock().unwrap().reset_session();
}

// ── OS-level capture loop ─────────────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureTarget {
    X11 {
        display: String,
        window_id: u32,
    },
    #[cfg(not(target_os = "linux"))]
    Gdi {
        title: Option<String>,
    },
    #[cfg(target_os = "linux")]
    Wayland {
        width: u32,
        height: u32,
        format: crate::wayland_capture::PixelFormat,
    },
}

impl CaptureTarget {
    pub fn label(&self) -> &'static str {
        match self {
            Self::X11 { .. } => "x11grab",
            #[cfg(not(target_os = "linux"))]
            Self::Gdi { .. } => "gdigrab",
            #[cfg(target_os = "linux")]
            Self::Wayland { .. } => "wlr-screencopy",
        }
    }
}

/// ffmpeg is used strictly as a screen-frame reader. For PUBG we never use a
/// game-capture hook or an API-injection path; Linux uses X11 screen capture
/// and Windows uses GDI desktop/window capture.
pub fn capture_args(target: &CaptureTarget) -> Vec<String> {
    let mut args = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
        "-nostdin".into(),
        "-threads".into(),
        "1".into(),
        "-filter_threads".into(),
        "1".into(),
        "-f".into(),
    ];
    match target {
        CaptureTarget::X11 { display, window_id } => {
            args.extend([
                "x11grab".into(),
                "-framerate".into(),
                SAMPLE_HZ.to_string(),
                "-draw_mouse".into(),
                "0".into(),
                "-window_id".into(),
                window_id.to_string(),
                "-i".into(),
                display.clone(),
            ]);
        }
        #[cfg(not(target_os = "linux"))]
        CaptureTarget::Gdi { title } => {
            args.extend([
                "gdigrab".into(),
                "-framerate".into(),
                SAMPLE_HZ.to_string(),
                "-draw_mouse".into(),
                "0".into(),
                "-i".into(),
                title
                    .as_ref()
                    .map(|t| format!("title={t}"))
                    .unwrap_or_else(|| "desktop".into()),
            ]);
        }
        #[cfg(target_os = "linux")]
        CaptureTarget::Wayland { width, height, format } => {
            args.extend([
                "rawvideo".into(),
                "-pix_fmt".into(),
                format.ffmpeg_name().into(),
                "-s".into(),
                format!("{width}x{height}"),
                "-framerate".into(),
                SAMPLE_HZ.to_string(),
                "-i".into(),
                "pipe:0".into(),
            ]);
        }
    }
    args.extend([
        "-an".into(),
        "-vf".into(),
        format!("scale={FRAME_W}:{FRAME_H}"),
        "-f".into(),
        "rawvideo".into(),
        "-pix_fmt".into(),
        "rgb24".into(),
        "pipe:1".into(),
    ]);
    args
}

#[cfg(target_os = "linux")]
async fn select_linux_target(
    pid: u32,
    kind: GameKind,
) -> Result<(
    CaptureTarget,
    Option<(
        crate::wayland_capture::WaylandCapture,
        crate::wayland_capture::OwnedFrame,
    )>,
)> {
    let display = std::env::var("DISPLAY").ok();
    let wayland_env = std::env::var_os("WAYLAND_DISPLAY").is_some();
    if display.is_none() && !wayland_env {
        return Err(Error::Invalid(
            "no supported Linux screen capture backend".into(),
        ));
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut next_wayland_probe = Instant::now();
    loop {
        if let Some(display) = &display {
            if let Some(window_id) = crate::recorder::xreplay_window(pid, kind) {
                return Ok((
                    CaptureTarget::X11 {
                        display: display.clone(),
                        window_id,
                    },
                    None,
                ));
            }
        }
        if wayland_env && Instant::now() >= next_wayland_probe {
            let view =
                tokio::task::spawn_blocking(move || crate::wayland_capture::sway_view_for_pid(pid))
                    .await
                    .unwrap_or(crate::wayland_capture::SwayView::Unavailable);
            if let crate::wayland_capture::SwayView::Found {
                native: false,
                title,
                class,
                instance,
                ..
            } = &view
            {
                if let Some(window_id) = crate::recorder::xreplay_sway_window(pid).await {
                    if let Some(display) = &display {
                        return Ok((
                            CaptureTarget::X11 {
                                display: display.clone(),
                                window_id,
                            },
                            None,
                        ));
                    }
                }
                if let (Some(display), Some(title)) = (&display, title) {
                    if let Some(window_id) = crate::recorder::xreplay_window_by_match(
                        title,
                        class.as_deref(),
                        instance.as_deref(),
                    ) {
                        return Ok((
                            CaptureTarget::X11 {
                                display: display.clone(),
                                window_id,
                            },
                            None,
                        ));
                    }
                }
            }
            if view.capture_ready(display.is_some())
                && crate::wayland_capture::WaylandCapture::available()
            {
                if let Ok(mut capture) =
                    crate::wayland_capture::WaylandCapture::connect_for_pid(pid)
                {
                    if let Ok(first) = capture.capture_owned() {
                        let info = first.info;
                        return Ok((
                            CaptureTarget::Wayland {
                                width: info.width,
                                height: info.height,
                                format: info.format,
                            },
                            Some((capture, first)),
                        ));
                    }
                }
            }
            next_wayland_probe = Instant::now() + Duration::from_millis(500);
        }
        if Instant::now() >= deadline {
            if wayland_env {
                if let Ok(mut capture) =
                    crate::wayland_capture::WaylandCapture::connect_for_pid(pid)
                {
                    if let Ok(first) = capture.capture_owned() {
                        let info = first.info;
                        return Ok((
                            CaptureTarget::Wayland {
                                width: info.width,
                                height: info.height,
                                format: info.format,
                            },
                            Some((capture, first)),
                        ));
                    }
                }
            }
            return Err(Error::Invalid(
                "no supported Linux screen capture backend".into(),
            ));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

pub async fn run(pid: u32, kind: GameKind) -> Result<()> {
    if kind != GameKind::Pubg {
        return Ok(());
    }
    #[cfg(target_os = "linux")]
    let initial_wayland;
    let target = loop {
        if !crate::recorder::playing() || crate::recorder::game_kind() != Some(GameKind::Pubg) {
            return Ok(());
        }
        if crate::recorder::state() == 2 {
            #[cfg(target_os = "linux")]
            {
                let (target, first) = select_linux_target(pid, kind).await?;
                initial_wayland = first;
                break target;
            }
            #[cfg(not(target_os = "linux"))]
            {
                let title = crate::game::detect(kind).and_then(|game| game.title);
                break CaptureTarget::Gdi { title };
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    };

    let settings = clips::load_settings().await;
    let ffmpeg = clips::tool_for(&settings, "ffmpeg");
    eprintln!("[clips] pubg detector: {}", target.label());
    #[cfg(target_os = "linux")]
    {
        run_target(&ffmpeg, &target, pid, initial_wayland).await
    }
    #[cfg(not(target_os = "linux"))]
    {
        run_target(&ffmpeg, &target, pid).await
    }
}

#[cfg(target_os = "linux")]
async fn run_target(
    exe: &Path,
    target: &CaptureTarget,
    pid: u32,
    initial_wayland: Option<(
        crate::wayland_capture::WaylandCapture,
        crate::wayland_capture::OwnedFrame,
    )>,
) -> Result<()> {
    if matches!(target, CaptureTarget::Wayland { .. }) {
        return run_wayland_target(exe, target, pid, initial_wayland).await;
    }
    run_screen_target(exe, target, pid).await
}

#[cfg(not(target_os = "linux"))]
async fn run_target(exe: &Path, target: &CaptureTarget, pid: u32) -> Result<()> {
    run_screen_target(exe, target, pid).await
}

/// Window geometry shared between the capture reader and the analyser: how
/// the game window sits inside a Wayland output capture, plus the upright
/// physical size of the window in source pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct CaptureGeometry {
    content: Option<ContentMap>,
    window: Option<(u32, u32)>,
}

async fn analyse_stream(
    stdout: &mut tokio::process::ChildStdout,
    geometry: Option<Arc<Mutex<CaptureGeometry>>>,
    vision: &mut Vision,
) {
    let mut frame = vec![0u8; FRAME_BYTES];
    loop {
        let read = tokio::time::timeout(
            Duration::from_secs(5),
            stdout.read_exact(&mut frame),
        )
        .await;
        if !matches!(read, Ok(Ok(_))) {
            break;
        }
        if !crate::recorder::playing() || crate::recorder::state() != 2 {
            break;
        }
        if let Some(shared) = &geometry {
            let geometry = *shared.lock().unwrap();
            vision.reseat_content(geometry.content);
            if let Some((width, height)) = geometry.window {
                vision.set_window_size(width, height);
            }
        }
        let now = Instant::now();
        let frame_ref = Frame {
            width: FRAME_W,
            height: FRAME_H,
            rgb: &frame,
        };
        for detection in vision.analyze(&frame_ref, now) {
            let _ = push_detection(now, &detection);
        }
        let settings = clips::load_settings().await;
        let due = TRACK.lock().unwrap().pending_due();
        if let Some(due) = due {
            if due <= now {
                if settings.automatic && settings.enabled {
                    let saved_at = Instant::now();
                    let result = clips::save_clip().await;
                    match result {
                        Ok(clip) => {
                            TRACK.lock().unwrap().saved(saved_at);
                            if let Some(app) = APP.lock().unwrap().clone() {
                                let _ = app.emit("clips://saved", clip);
                            }
                        }
                        Err(e) => {
                            eprintln!("[clips] pubg auto save: {e}");
                            // A manual save or export is using the save
                            // slot; try again on the next frame instead of
                            // losing the burst.
                            if !e.to_string().contains("busy") {
                                TRACK.lock().unwrap().dismiss_due();
                            }
                        }
                    }
                } else {
                    TRACK.lock().unwrap().dismiss_due();
                }
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn x11_window_id(target: &CaptureTarget) -> Option<u32> {
    match target {
        CaptureTarget::X11 { window_id, .. } => Some(*window_id),
        _ => None,
    }
}

#[cfg(not(target_os = "linux"))]
fn x11_window_id(_target: &CaptureTarget) -> Option<u32> {
    None
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct X11WindowState {
    size: (u16, u16),
    viewable: bool,
}

#[cfg(target_os = "linux")]
async fn x11_window_state(window: u32) -> Option<X11WindowState> {
    tokio::task::spawn_blocking(move || crate::recorder::xreplay_window_state(window))
        .await
        .ok()
        .flatten()
        .map(|(width, height, viewable)| X11WindowState {
            size: (width, height),
            viewable,
        })
}

/// ffmpeg's x11grab window capture keeps the geometry and XGetImage connection
/// from startup. Reopen the frame reader when the window is resized, unmapped
/// (minimised/hidden) or remapped so event detection continues without
/// burning the failure budget.
#[cfg(target_os = "linux")]
async fn wait_x11_window_change(window: u32, initial: X11WindowState) -> Option<X11WindowState> {
    loop {
        tokio::time::sleep(Duration::from_millis(250)).await;
        let current = x11_window_state(window).await;
        if current != Some(initial) {
            return current;
        }
    }
}

async fn run_screen_target(exe: &Path, target: &CaptureTarget, pid: u32) -> Result<()> {
    let mut target = target.clone();
    let mut window = x11_window_id(&target);
    let mut failures = 0u32;
    // The detector model belongs to the game session. A capture-reader
    // restart after a resize, unmap or window replacement must not forget a
    // death hold and start attributing the spectated player's kills.
    let mut vision = Vision::production();
    loop {
        // Wait for the replay buffer to be recording before reading screen
        // frames; a paused capture must not keep a screen reader alive.
        while crate::recorder::playing()
            && crate::recorder::game_kind() == Some(GameKind::Pubg)
            && crate::recorder::state() != 2
        {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        if !crate::recorder::playing() || crate::recorder::game_kind() != Some(GameKind::Pubg) {
            return Ok(());
        }
        let spawned_at = Instant::now();
        #[cfg(target_os = "linux")]
        let mut initial: Option<X11WindowState> = None;
        #[cfg(target_os = "linux")]
        loop {
            if !crate::recorder::playing() || crate::recorder::game_kind() != Some(GameKind::Pubg) {
                return Ok(());
            }
            let Some(current) = window else {
                break;
            };
            if let Some(state) = x11_window_state(current).await {
                if state.viewable {
                    initial = Some(state);
                    break;
                }
                eprintln!("[clips] X11 window is not viewable; waiting for event detector");
                wait_x11_window_change(current, state).await;
                continue;
            }
            eprintln!("[clips] X11 window disappeared; waiting for event detector replacement");
            match crate::recorder::xreplay_resolve_window(pid, GameKind::Pubg).await {
                Some(replacement) => {
                    eprintln!("[clips] X11 window replacement: {replacement:#x}");
                    #[cfg(test)]
                    {
                        X11_WINDOW_REPLACEMENTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        X11_LAST_WINDOW_ID.store(replacement, std::sync::atomic::Ordering::Relaxed);
                    }
                    if let CaptureTarget::X11 { window_id, .. } = &mut target {
                        *window_id = replacement;
                    }
                    window = Some(replacement);
                }
                None => tokio::time::sleep(Duration::from_millis(250)).await,
            }
        }
        #[cfg(not(target_os = "linux"))]
        let initial: Option<(u16, u16)> = None;
        let mut command = performance::background(exe);
        command
            .args(capture_args(&target))
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|e| Error::Invalid(format!("screen capture could not start: {e}")))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::Invalid("capture pipe".into()))?;
        #[cfg(target_os = "linux")]
        let screen_geometry = initial.map(|state| {
            Arc::new(Mutex::new(CaptureGeometry {
                content: None,
                window: Some((state.size.0 as u32, state.size.1 as u32)),
            }))
        });
        #[cfg(not(target_os = "linux"))]
        let screen_geometry: Option<Arc<Mutex<CaptureGeometry>>> = None;
        #[cfg(target_os = "linux")]
        let changed = match (window, initial) {
            (Some(window), Some(state)) => tokio::select! {
                _ = analyse_stream(&mut stdout, screen_geometry.clone(), &mut vision) => false,
                _ = wait_x11_window_change(window, state) => true,
            },
            _ => {
                analyse_stream(&mut stdout, screen_geometry, &mut vision).await;
                false
            }
        };
        #[cfg(not(target_os = "linux"))]
        let changed = {
            let _ = initial;
            analyse_stream(&mut stdout, screen_geometry, &mut vision).await;
            false
        };
        let _ = child.kill().await;
        let _ = child.wait().await;
        if !crate::recorder::playing() || crate::recorder::game_kind() != Some(GameKind::Pubg) {
            return Ok(());
        }
        // Losing the capture state (a manual pause) is not a failure.
        if crate::recorder::state() != 2 {
            continue;
        }
        #[cfg(target_os = "linux")]
        let after = match window {
            Some(window) => x11_window_state(window).await,
            None => None,
        };
        #[cfg(target_os = "linux")]
        let window_changed = changed
            || match (window, initial) {
                (Some(_), Some(before)) => after != Some(before),
                _ => false,
            };
        #[cfg(not(target_os = "linux"))]
        let window_changed = changed;
        if window_changed {
            #[cfg(test)]
            X11_READER_RESTARTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            #[cfg(target_os = "linux")]
            if after.is_some_and(|state| !state.viewable) {
                eprintln!("[clips] X11 window is not viewable; waiting for detector to resume");
                continue;
            }
            #[cfg(target_os = "linux")]
            if after.is_none() {
                eprintln!("[clips] X11 window disappeared; reopening the detector");
            } else {
                eprintln!("[clips] X11 window changed size; reopening the detector");
            }
            #[cfg(not(target_os = "linux"))]
            eprintln!("[clips] X11 window changed size; reopening the detector");
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        }
        failures = if spawned_at.elapsed() > Duration::from_secs(20) {
            1
        } else {
            failures.saturating_add(1)
        };
        if failures >= 5 {
            return Err(Error::Invalid("screen event detector stopped".into()));
        }
        tokio::time::sleep(Duration::from_millis(600)).await;
    }
}

#[cfg(target_os = "linux")]
enum WaylandReaderExit {
    Changed,
    OutputChanged,
    Unavailable(String),
}

#[cfg(target_os = "linux")]
async fn run_wayland_target(
    exe: &Path,
    target: &CaptureTarget,
    pid: u32,
    mut initial_wayland: Option<(
        crate::wayland_capture::WaylandCapture,
        crate::wayland_capture::OwnedFrame,
    )>,
) -> Result<()> {
    if !matches!(target, CaptureTarget::Wayland { .. }) {
        return Err(Error::Invalid("Wayland capture target expected".into()));
    }
    let mut failures = 0u32;
    // Keep one detector across output-mode/connection rebuilds so a resize or
    // output change cannot silently release the PUBG death hold.
    let mut vision = Vision::production();
    loop {
        while crate::recorder::playing()
            && crate::recorder::game_kind() == Some(GameKind::Pubg)
            && crate::recorder::state() != 2
        {
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        if !crate::recorder::playing() || crate::recorder::game_kind() != Some(GameKind::Pubg) {
            return Ok(());
        }
        let (mut capture, first) = match initial_wayland.take() {
            Some(pair) => pair,
            None => {
                let connected = tokio::task::spawn_blocking(move || {
                    crate::wayland_capture::WaylandCapture::connect_and_capture(pid)
                })
                .await;
                match connected {
                    Ok(Ok(pair)) => {
                        #[cfg(test)]
                        WAYLAND_READER_RESTARTS
                            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        pair
                    }
                    Ok(Err(e)) => {
                        eprintln!(
                            "[clips] Wayland output unavailable; waiting for event detector: {e}"
                        );
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        continue;
                    }
                    Err(e) => {
                        return Err(Error::Invalid(format!("Wayland reconnect worker: {e}")));
                    }
                }
            }
        };
        if !crate::recorder::playing() || crate::recorder::game_kind() != Some(GameKind::Pubg) {
            return Ok(());
        }
        if crate::recorder::state() != 2 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            continue;
        }
        // Follow output mode changes, output moves, and output disable/enable:
        // rebuild the frame reader when the geometry or selected output changes
        // or a fresh screencopy connection becomes available instead of ending
        // event detection.
        let info = first.info;
        let current = CaptureTarget::Wayland {
            width: info.width,
            height: info.height,
            format: info.format,
        };
        let output_name = capture.output_name().map(str::to_owned);
        let initial_fraction = match output_name.clone() {
            Some(name) => tokio::task::spawn_blocking(move || {
                crate::wayland_capture::sway_content_fraction_for_pid(pid, &name)
            })
            .await
            .ok()
            .flatten(),
            None => None,
        };
        let initial_geometry = CaptureGeometry {
            content: initial_fraction.and_then(|(fraction, rotation, flipped)| {
                canonical_content_rect(fraction, rotation, flipped)
            }),
            window: initial_fraction.and_then(|(fraction, rotation, _)| {
                window_size_from_fraction(fraction, rotation, (info.width, info.height))
            }),
        };
        let geometry = Arc::new(Mutex::new(initial_geometry));
        let spawned_at = Instant::now();
        let mut command = performance::background(exe);
        command
            .args(capture_args(&current))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command
            .spawn()
            .map_err(|e| Error::Invalid(format!("screen capture could not start: {e}")))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| Error::Invalid("Wayland capture pipe".into()))?;
        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| Error::Invalid("capture pipe".into()))?;
        let handle = tokio::runtime::Handle::current();
        let stop = Arc::new(AtomicBool::new(false));
        let stop_worker = stop.clone();
        let geometry_worker = geometry.clone();
        let output_worker = output_name.clone();
        let pump =
            tokio::task::spawn_blocking(move || -> Result<Option<WaylandReaderExit>> {
                let mut sink = stdin;
                handle
                    .block_on(crate::wayland_capture::write_packed_async(
                        &mut sink,
                        info,
                        &first.data,
                    ))
                    .map_err(|e| Error::Invalid(format!("Wayland capture pipe: {e}")))?;
                let interval = Duration::from_millis(1000 / SAMPLE_HZ as u64);
                let mut next = Instant::now() + interval;
                let mut next_output_check = Instant::now() + Duration::from_secs(1);
                loop {
                    let now = Instant::now();
                    if next > now {
                        std::thread::sleep(next - now);
                    }
                    if stop_worker.load(Ordering::Relaxed)
                        || !crate::recorder::playing()
                        || crate::recorder::state() != 2
                    {
                        break;
                    }
                    if Instant::now() >= next_output_check {
                        next_output_check = Instant::now() + Duration::from_secs(1);
                        if !capture.output_matches_pid(pid) {
                            return Ok(Some(WaylandReaderExit::OutputChanged));
                        }
                    }
                    let frame = match capture.capture() {
                        Ok(frame) => frame,
                        Err(e) => {
                            if stop_worker.load(Ordering::Relaxed)
                                || !crate::recorder::playing()
                                || crate::recorder::state() != 2
                            {
                                break;
                            }
                            return Ok(Some(WaylandReaderExit::Unavailable(e.to_string())));
                        }
                    };
                    if frame.info != info {
                        return Ok(Some(WaylandReaderExit::Changed));
                    }
                    // Refresh the ROI mapping for the frame we just captured,
                    // not once per second. A stale mapping can still overlap a
                    // freshly moved HUD on rotated/flipped outputs and report
                    // the in-flight feed as a new row before the re-seat warm-up
                    // starts. Querying after capture keeps the mapping at least
                    // as fresh as the frame; a one-frame transition is absorbed
                    // by the re-seat warm-up instead of being mistaken for an
                    // event. Keep the last known placement when sway IPC is
                    // transiently unavailable instead of re-seeding against the
                    // whole output.
                    let fraction = output_worker.as_deref().and_then(|name| {
                        crate::wayland_capture::sway_content_fraction_for_pid(pid, name)
                    });
                    if let Some((fraction, rotation, flipped)) = fraction {
                        let mut shared = geometry_worker.lock().unwrap();
                        if let Some(content) =
                            canonical_content_rect(fraction, rotation, flipped)
                        {
                            shared.content = Some(content);
                        }
                        if let Some(size) = window_size_from_fraction(
                            fraction,
                            rotation,
                            (info.width, info.height),
                        ) {
                            shared.window = Some(size);
                        }
                    }
                    handle
                        .block_on(crate::wayland_capture::write_packed_async(
                            &mut sink,
                            frame.info,
                            frame.data(),
                        ))
                        .map_err(|e| Error::Invalid(format!("Wayland capture pipe: {e}")))?;
                    next += interval;
                    if next < Instant::now() {
                        next = Instant::now();
                    }
                }
                Ok(None)
            });
        analyse_stream(&mut stdout, Some(geometry.clone()), &mut vision).await;
        stop.store(true, Ordering::Relaxed);
        let _ = child.kill().await;
        let _ = child.wait().await;
        let pump_result = pump.await;
        if !crate::recorder::playing() || crate::recorder::game_kind() != Some(GameKind::Pubg) {
            return Ok(());
        }
        if crate::recorder::state() != 2 {
            continue;
        }
        let outcome = match pump_result {
            Ok(Ok(outcome)) => outcome,
            Ok(Err(e)) => {
                eprintln!("[clips] pubg wayland capture: {e}");
                None
            }
            Err(e) => {
                eprintln!("[clips] pubg wayland frame pump: {e}");
                None
            }
        };
        match outcome {
            Some(WaylandReaderExit::Changed) => {
                eprintln!("[clips] Wayland output changed; reopening the event detector");
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
            Some(WaylandReaderExit::OutputChanged) => {
                eprintln!(
                    "[clips] Wayland game view moved to another output; reopening the event detector"
                );
                tokio::time::sleep(Duration::from_millis(200)).await;
                continue;
            }
            Some(WaylandReaderExit::Unavailable(reason)) => {
                eprintln!(
                    "[clips] Wayland output unavailable; waiting for event detector to resume: {reason}"
                );
                tokio::time::sleep(Duration::from_millis(250)).await;
                continue;
            }
            None => {}
        }
        failures = if spawned_at.elapsed() > Duration::from_secs(20) {
            1
        } else {
            failures.saturating_add(1)
        };
        if failures >= 5 {
            return Err(Error::Invalid("screen event detector stopped".into()));
        }
        tokio::time::sleep(Duration::from_millis(600)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_sway_x11_entries_for_pid(pid: u32) -> Option<Vec<(u32, u64)>> {
        fn collect(node: &serde_json::Value, pid: u32, out: &mut Vec<(u32, u64)>) {
            if node.get("pid").and_then(serde_json::Value::as_u64) == Some(pid as u64) {
                let window = node
                    .get("window")
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|value| u32::try_from(value).ok());
                let id = node.get("id").and_then(serde_json::Value::as_u64);
                if let (Some(window), Some(id)) = (window, id) {
                    if window != 0 && !out.iter().any(|(known, _)| *known == window) {
                        out.push((window, id));
                    }
                }
            }
            for key in ["nodes", "floating_nodes"] {
                if let Some(children) = node.get(key).and_then(serde_json::Value::as_array) {
                    for child in children {
                        collect(child, pid, out);
                    }
                }
            }
        }
        let output = std::process::Command::new("swaymsg")
            .args(["-t", "get_tree", "-r"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let tree = serde_json::from_slice::<serde_json::Value>(&output.stdout).ok()?;
        let mut entries = Vec::new();
        collect(&tree, pid, &mut entries);
        Some(entries)
    }

    fn test_move_sway_window(con_id: u64, x: i32, y: i32) -> bool {
        for command in [
            format!("[con_id={con_id}] floating enable"),
            format!("[con_id={con_id}] move position {x} {y}"),
        ] {
            let ok = std::process::Command::new("swaymsg")
                .arg(&command)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|status| status.success())
                .unwrap_or(false);
            if !ok {
                return false;
            }
        }
        true
    }

    fn fill(frame: &mut [u8], w: usize, x: usize, y: usize, rw: usize, rh: usize, c: [u8; 3]) {
        for yy in y..(y + rh).min(frame.len() / w / 3) {
            for xx in x..(x + rw).min(w) {
                let i = (yy * w + xx) * 3;
                frame[i..i + 3].copy_from_slice(&c);
            }
        }
    }

    // Minimal 5×7 font for synthetic ROI fixtures. Only the tests use it.
    fn glyph(ch: char) -> [[u8; 5]; 7] {
        let s: &[u8] = match ch.to_ascii_uppercase() {
            'A' => &[0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
            'B' => &[0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
            'C' => &[0b01111, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b01111],
            'D' => &[0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
            'E' => &[0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
            'F' => &[0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
            'G' => &[0b01111, 0b10000, 0b10000, 0b10111, 0b10001, 0b10001, 0b01111],
            'H' => &[0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
            'I' => &[0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b11111],
            'J' => &[0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
            'K' => &[0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
            'L' => &[0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
            'M' => &[0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
            'N' => &[0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
            'O' => &[0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
            'P' => &[0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
            'Q' => &[0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
            'R' => &[0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
            'S' => &[0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
            'T' => &[0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
            'U' => &[0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
            'V' => &[0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
            'W' => &[0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b10101, 0b01010],
            'X' => &[0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
            'Y' => &[0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
            'Z' => &[0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
            '0' => &[0b01110, 0b10001, 0b10011, 0b10101, 0b11001, 0b10001, 0b01110],
            '1' => &[0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
            '!' => &[0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
            '-' => &[0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
            '.' => &[0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00110, 0b00110],
            _ => &[0; 7],
        };
        let mut out = [[0u8; 5]; 7];
        for (y, row) in s.iter().enumerate() {
            for x in 0..5 {
                out[y][x] = (row >> (4 - x)) & 1;
            }
        }
        out
    }

    fn text(frame: &mut [u8], w: usize, x: usize, y: usize, px: usize, text: &str, c: [u8; 3]) {
        let mut cx = x;
        for ch in text.chars() {
            for (gy, row) in glyph(ch).iter().enumerate() {
                for gx in 0..5 {
                    if row[gx] != 0 {
                        fill(frame, w, cx + gx * px, y + gy * px, px, px, c);
                    }
                }
            }
            cx += 6 * px;
        }
    }

    fn scene(w: usize, h: usize) -> Vec<u8> {
        // Moving-ish gradient world behind the HUD; deterministic per size.
        let mut out = vec![0u8; w * h * 3];
        let sx = w / CANON_W;
        let sy = h / CANON_H;
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let gx = (x / sx) as u32;
                let gy = (y / sy) as u32;
                out[i] = 18u8.saturating_add(((gx / 3) % 45) as u8);
                out[i + 1] = 24u8.saturating_add(((gy / 2) % 55) as u8);
                out[i + 2] = 34u8.saturating_add((((gx + gy) / 4) % 45) as u8);
            }
        }
        out
    }

    fn with_killfeed(w: usize, h: usize, headshot: bool, knock: bool) -> Vec<u8> {
        let mut f = scene(w, h);
        let s = w / CANON_W;
        // dark pill + two kill-feed lines at top-right
        fill(&mut f, w, 208 * s, 4 * s, 108 * s, 42 * s, [8, 12, 18]);
        text(&mut f, w, 216 * s, 9 * s, s, "ALPHA", [245, 245, 245]);
        text(&mut f, w, 268 * s, 9 * s, s, "BETA", [245, 245, 245]);
        if headshot {
            fill(&mut f, w, 252 * s, 8 * s, 5 * s, 8 * s, [255, 190, 55]);
        } else if knock {
            fill(&mut f, w, 252 * s, 8 * s, 5 * s, 8 * s, [75, 195, 255]);
        }
        text(&mut f, w, 222 * s, 23 * s, s, "GAMMA", [245, 245, 245]);
        text(&mut f, w, 276 * s, 23 * s, s, "DELTA", [245, 245, 245]);
        f
    }

    fn with_banner(w: usize, h: usize, text_value: &str, color: [u8; 3], box_w: usize) -> Vec<u8> {
        let mut f = scene(w, h);
        let s = w / CANON_W;
        let px = s.max(1);
        let chars = text_value.chars().count();
        let tw = chars * 6 * px;
        let x = ((CANON_W * s).saturating_sub(tw)) / 2;
        let y = 72 * s;
        let bw = box_w * s;
        fill(&mut f, w, (CANON_W * s - bw) / 2, 66 * s, bw, 34 * s, [7, 10, 14]);
        text(&mut f, w, x, y, px, text_value, color);
        f
    }

    fn chicken(w: usize, h: usize) -> Vec<u8> {
        let mut f = scene(w, h);
        let s = w / CANON_W;
        let px = s.max(1);
        let msg = "WINNER WINNER CHICKEN DINNER!";
        let tw = msg.chars().count() * 6 * px;
        let x = (w.saturating_sub(tw)) / 2;
        fill(&mut f, w, w / 5, 62 * s, w * 3 / 5, 40 * s, [20, 16, 8]);
        fill(&mut f, w, w / 5, 62 * s, w * 3 / 5, 2 * s, [255, 196, 62]);
        fill(&mut f, w, w / 5, 100 * s, w * 3 / 5, 2 * s, [255, 196, 62]);
        text(&mut f, w, x, 77 * s, px, msg, [255, 205, 72]);
        f
    }

    fn death(w: usize, h: usize) -> Vec<u8> {
        let mut f = scene(w, h);
        let s = w / CANON_W;
        for i in (0..f.len()).step_by(3) {
            f[i] /= 4;
            f[i + 1] /= 4;
            f[i + 2] /= 4;
        }
        let msg = "YOU ARE DEAD";
        let tw = msg.chars().count() * 6 * s;
        text(&mut f, w, (w - tw) / 2, 76 * s, s, msg, [235, 70, 62]);
        f
    }

    fn neutral(w: usize, h: usize, seed: u8) -> Vec<u8> {
        let mut f = vec![0u8; w * h * 3];
        let mut state = seed.wrapping_mul(37).wrapping_add(11);
        for (i, chunk) in f.chunks_exact_mut(3).enumerate() {
            state = state.wrapping_mul(109).wrapping_add(37);
            let v = 24 + (state >> 2) % 46 + ((i / w) % 17) as u8;
            chunk[0] = v / 2;
            chunk[1] = v * 2 / 3;
            chunk[2] = v;
        }
        f
    }

    /// Panning 3D-world stand-in without any HUD: `phase` shifts the
    /// gradient so consecutive captured frames keep moving like a live
    /// camera instead of freezing like a lobby/loading screen.
    fn backdrop(w: usize, h: usize, phase: u32) -> Vec<u8> {
        let mut out = vec![0u8; w * h * 3];
        let sx = (w / CANON_W).max(1);
        let sy = (h / CANON_H).max(1);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let gx = (x / sx) as u32 + phase;
                let gy = (y / sy) as u32 + phase / 2;
                out[i] = 18u8.saturating_add(((gx / 3) % 45) as u8);
                out[i + 1] = 24u8.saturating_add(((gy / 2) % 55) as u8);
                out[i + 2] = 34u8.saturating_add((((gx + gy) / 4) % 45) as u8);
            }
        }
        out
    }

    /// PUBG's survival HUD: the bottom-centre health bar drawn while a player
    /// is alive in a match (the local player, or the spectated player).
    fn draw_alive_hud(f: &mut [u8], w: usize) {
        let s = w / CANON_W;
        fill(f, w, 128 * s, 166 * s, 64 * s, 5 * s, [12, 16, 20]);
        fill(f, w, 130 * s, 168 * s, 60 * s, 2 * s, [228, 232, 236]);
    }

    /// Panning in-match frame with the survival HUD.
    fn world(w: usize, h: usize, phase: u32) -> Vec<u8> {
        let mut out = backdrop(w, h, phase);
        draw_alive_hud(&mut out, w);
        out
    }

    fn world_feed(
        w: usize,
        h: usize,
        phase: u32,
        names: &str,
        headshot: bool,
        knock: bool,
    ) -> Vec<u8> {
        let mut f = world(w, h, phase);
        let s = w / CANON_W;
        let part: Vec<&str> = names.split('/').collect();
        fill(&mut f, w, 208 * s, 4 * s, 108 * s, 42 * s, [8, 12, 18]);
        text(&mut f, w, 216 * s, 9 * s, s, part[0], [245, 245, 245]);
        text(&mut f, w, 268 * s, 9 * s, s, part[1], [245, 245, 245]);
        if headshot {
            fill(&mut f, w, 252 * s, 8 * s, 5 * s, 8 * s, [255, 190, 55]);
        } else if knock {
            fill(&mut f, w, 252 * s, 8 * s, 5 * s, 8 * s, [75, 195, 255]);
        }
        text(&mut f, w, 222 * s, 23 * s, s, part[2], [245, 245, 245]);
        text(&mut f, w, 276 * s, 23 * s, s, part[3], [245, 245, 245]);
        f
    }

    /// A fresh kill-feed row pushed in at the top while the older rows shift
    /// down (PUBG's feed layout). Unlike a name swap in place, this changes
    /// most of the feed pill, which is what a new row looks like on screen.
    fn world_feed_shifted(
        w: usize,
        h: usize,
        phase: u32,
        names: &str,
        headshot: bool,
        knock: bool,
    ) -> Vec<u8> {
        let mut f = world(w, h, phase);
        let s = w / CANON_W;
        let part: Vec<&str> = names.split('/').collect();
        fill(&mut f, w, 208 * s, 2 * s, 108 * s, 44 * s, [8, 12, 18]);
        text(&mut f, w, 216 * s, 5 * s, s, part[0], [245, 245, 245]);
        text(&mut f, w, 268 * s, 5 * s, s, part[1], [245, 245, 245]);
        if headshot {
            fill(&mut f, w, 252 * s, 4 * s, 5 * s, 8 * s, [255, 190, 55]);
        } else if knock {
            fill(&mut f, w, 252 * s, 4 * s, 5 * s, 8 * s, [75, 195, 255]);
        }
        text(&mut f, w, 222 * s, 19 * s, s, part[2], [245, 245, 245]);
        text(&mut f, w, 276 * s, 19 * s, s, part[3], [245, 245, 245]);
        text(&mut f, w, 222 * s, 33 * s, s, part[4], [245, 245, 245]);
        text(&mut f, w, 276 * s, 33 * s, s, part[5], [245, 245, 245]);
        f
    }

    /// Blend an opaque synthetic HUD frame over the bare scene to model a
    /// row fading through partial transparency.
    fn fade_frame(base: &[u8], overlay: &[u8], alpha: f32) -> Vec<u8> {
        base.iter()
            .zip(overlay.iter())
            .map(|(&bare, &hud)| {
                (bare as f32 * (1.0 - alpha) + hud as f32 * alpha)
                    .round()
                    .clamp(0.0, 255.0) as u8
            })
            .collect()
    }

    /// Three-row kill feed where the newest row is at the top and older
    /// rows have shifted down, matching PUBG's top-right feed layout. A marker
    /// is drawn on the row that carried it; the newer row normally has none
    /// unless the new entry itself is a headshot/knock.
    fn world_feed_stack(
        w: usize,
        h: usize,
        phase: u32,
        top: (&str, &str),
        beneath: (&str, &str),
        third: (&str, &str),
        top_marker: Option<[u8; 3]>,
        beneath_marker: Option<[u8; 3]>,
    ) -> Vec<u8> {
        let mut f = world(w, h, phase);
        let s = w / CANON_W;
        fill(&mut f, w, 208 * s, 2 * s, 108 * s, 44 * s, [8, 12, 18]);
        text(&mut f, w, 216 * s, 5 * s, s, top.0, [245, 245, 245]);
        text(&mut f, w, 268 * s, 5 * s, s, top.1, [245, 245, 245]);
        if let Some(color) = top_marker {
            fill(&mut f, w, 252 * s, 4 * s, 5 * s, 8 * s, color);
        }
        text(&mut f, w, 216 * s, 19 * s, s, beneath.0, [245, 245, 245]);
        text(&mut f, w, 268 * s, 19 * s, s, beneath.1, [245, 245, 245]);
        if let Some(color) = beneath_marker {
            fill(&mut f, w, 252 * s, 18 * s, 5 * s, 8 * s, color);
        }
        text(&mut f, w, 216 * s, 33 * s, s, third.0, [245, 245, 245]);
        text(&mut f, w, 268 * s, 33 * s, s, third.1, [245, 245, 245]);
        f
    }

    /// Bright sunlit snowfield / sky in-match frame. The white-blue background
    /// exceeds the absolute HUD foreground floor, just like a Vikendi snow
    /// field or bright sky, while the survival HUD keeps it in-match.
    fn bright_world(w: usize, h: usize, phase: u32) -> Vec<u8> {
        let mut f = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let wave = (((x / 24 + y / 30 + phase as usize) % 7) as u8) * 2;
                f[i] = 178 + wave;
                f[i + 1] = 190 + wave;
                f[i + 2] = 204 + wave;
            }
        }
        draw_alive_hud(&mut f, w);
        f
    }

    /// One top-right kill-feed row. PUBG draws the dark pill only around the
    /// rows that are present, so a single row leaves most of the canonical
    /// FEED_ROI showing the bright world behind it.
    fn bright_single_feed(w: usize, h: usize, phase: u32, headshot: bool) -> Vec<u8> {
        let mut f = bright_world(w, h, phase);
        let s = w / CANON_W;
        fill(&mut f, w, 208 * s, 4 * s, 108 * s, 18 * s, [8, 12, 18]);
        text(&mut f, w, 216 * s, 9 * s, s, "ALPHA", [245, 245, 245]);
        text(&mut f, w, 268 * s, 9 * s, s, "BETA", [245, 245, 245]);
        if headshot {
            fill(&mut f, w, 252 * s, 8 * s, 5 * s, 8 * s, [255, 190, 55]);
        }
        f
    }

    /// Centred red kill banner over the same bright background.
    fn bright_kill_banner(w: usize, h: usize, phase: u32) -> Vec<u8> {
        let mut f = bright_world(w, h, phase);
        let s = w / CANON_W;
        let msg = "YOU KILLED ENEMY";
        let tw = msg.chars().count() * 6 * s;
        fill(&mut f, w, (w - 150 * s) / 2, 66 * s, 150 * s, 34 * s, [7, 10, 14]);
        text(&mut f, w, (w - tw) / 2, 72 * s, s, msg, [240, 72, 62]);
        f
    }

    /// Dark night-map in-match frame with the survival HUD. The world is
    /// scaled down to night luminance while the health bar stays rendered.
    fn night_world(w: usize, h: usize, phase: u32) -> Vec<u8> {
        let mut f = backdrop(w, h, phase);
        for i in (0..f.len()).step_by(3) {
            f[i] /= 4;
            f[i + 1] /= 4;
            f[i + 2] /= 4;
        }
        draw_alive_hud(&mut f, w);
        f
    }

    /// Night-map kill-feed row whose neutral glyphs are only luma ~140
    /// (a fading/low-contrast HUD row), with an optional bright headshot icon.
    fn night_feed(w: usize, h: usize, phase: u32, glyph: [u8; 3], headshot: bool) -> Vec<u8> {
        let mut f = night_world(w, h, phase);
        let s = w / CANON_W;
        fill(&mut f, w, 208 * s, 4 * s, 108 * s, 42 * s, [8, 12, 18]);
        text(&mut f, w, 216 * s, 9 * s, s, "ALPHA", glyph);
        text(&mut f, w, 268 * s, 9 * s, s, "BETA", glyph);
        if headshot {
            fill(&mut f, w, 252 * s, 8 * s, 5 * s, 8 * s, [255, 190, 55]);
        }
        text(&mut f, w, 222 * s, 23 * s, s, "GAMMA", glyph);
        text(&mut f, w, 276 * s, 23 * s, s, "DELTA", glyph);
        f
    }

    fn world_banner(
        w: usize,
        h: usize,
        phase: u32,
        value: &str,
        color: [u8; 3],
        box_w: usize,
    ) -> Vec<u8> {
        let mut f = world(w, h, phase);
        let s = w / CANON_W;
        let tw = value.chars().count() * 6 * s;
        let x = w.saturating_sub(tw) / 2;
        fill(
            &mut f,
            w,
            (w - box_w * s) / 2,
            66 * s,
            box_w * s,
            34 * s,
            [7, 10, 14],
        );
        text(&mut f, w, x, 72 * s, s, value, color);
        f
    }

    fn world_death(w: usize, h: usize, phase: u32) -> Vec<u8> {
        world_death_colored(w, h, phase, [235, 70, 62])
    }

    /// Match-end victory banner over an in-match backdrop, with the accent
    /// recoloured to the colour-blind palette under test.
    fn world_chicken_colored(w: usize, h: usize, phase: u32, accent: [u8; 3]) -> Vec<u8> {
        let mut f = backdrop(w, h, phase);
        let s = w / CANON_W;
        let px = s.max(1);
        let msg = "WINNER WINNER CHICKEN DINNER!";
        let tw = msg.chars().count() * 6 * px;
        let x = w.saturating_sub(tw) / 2;
        fill(&mut f, w, w / 5, 62 * s, w * 3 / 5, 40 * s, [20, 16, 8]);
        fill(&mut f, w, w / 5, 62 * s, w * 3 / 5, 2 * s, accent);
        fill(&mut f, w, w / 5, 100 * s, w * 3 / 5, 2 * s, accent);
        text(&mut f, w, x, 77 * s, px, msg, accent);
        f
    }

    fn world_death_colored(w: usize, h: usize, phase: u32, color: [u8; 3]) -> Vec<u8> {
        // The death overlay hides the survival HUD and darkens the same
        // scene; scale every channel so the frame keeps its structure (a high
        // frame-delta correlation) and is not mistaken for a scene cut.
        let mut f = backdrop(w, h, phase);
        for i in (0..f.len()).step_by(3) {
            f[i] = (u16::from(f[i]) * 3 / 5) as u8;
            f[i + 1] = (u16::from(f[i + 1]) * 3 / 5) as u8;
            f[i + 2] = (u16::from(f[i + 2]) * 3 / 5) as u8;
        }
        let s = w / CANON_W;
        text(
            &mut f,
            w,
            ((CANON_W - 12 * 6) / 2) * s,
            76 * s,
            s,
            "YOU ARE DEAD",
            color,
        );
        f
    }

    /// Static PUBG lobby screen: opaque menu panels, a centre menu title and
    /// a top-right friends/clan list that would otherwise read as a centre
    /// Knock banner and kill-feed rows.
    fn lobby(w: usize, h: usize, pulse: bool) -> Vec<u8> {
        let mut f = vec![0u8; w * h * 3];
        let s = w / CANON_W;
        fill(&mut f, w, 0, 0, w, h, [70, 76, 92]);
        fill(&mut f, w, 82 * s, 62 * s, 156 * s, 40 * s, [52, 58, 74]);
        text(&mut f, w, 96 * s, 69 * s, s, "START MATCH", [242, 242, 242]);
        text(&mut f, w, 102 * s, 80 * s, s, "PUBG LOBBY", [238, 238, 238]);
        fill(&mut f, w, 206 * s, 2 * s, 112 * s, 46 * s, [56, 62, 78]);
        text(&mut f, w, 214 * s, 7 * s, s, "FRIENDS", [238, 238, 238]);
        text(&mut f, w, 214 * s, 17 * s, s, "MISSIONS", [238, 238, 238]);
        text(&mut f, w, 214 * s, 27 * s, s, "CLAN LIST", [238, 238, 238]);
        if pulse {
            fill(&mut f, w, 278 * s, 14 * s, 12 * s, 12 * s, [224, 70, 64]);
        }
        f
    }

    /// Static dark loading screen with a white map title and tip: the shape
    /// that used to read as a darkened Death overlay and a white Knock banner.
    fn loading(w: usize, h: usize, tip: &str) -> Vec<u8> {
        let mut f = vec![0u8; w * h * 3];
        let s = w / CANON_W;
        fill(&mut f, w, 0, 0, w, h, [8, 10, 14]);
        text(&mut f, w, 122 * s, 70 * s, s, "ERANGEL", [242, 242, 242]);
        text(&mut f, w, 98 * s, 82 * s, s, tip, [238, 238, 238]);
        f
    }

    /// Animated PUBG lobby: the opaque menu panels and their white text stay
    /// anchored while the menu background pans (a live character / scene
    /// loop), so the whole-frame "still for 6 frames" latch never trips.
    /// Background colours stay below the HUD foreground thresholds and each
    /// step changes luma by less than the 18-level "changed" threshold while
    /// the frame as a whole keeps moving.
    fn animated_lobby(w: usize, h: usize, phase: u32) -> Vec<u8> {
        let mut f = vec![0u8; w * h * 3];
        let sx = (w / CANON_W).max(1);
        let sy = (h / CANON_H).max(1);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let gx = (x / sx) as u32;
                let gy = (y / sy) as u32;
                let wave = ((gx / 2 + gy / 4 + phase) % 12) as u8;
                f[i] = 70 + wave;
                f[i + 1] = 76 + wave;
                f[i + 2] = 92 + wave;
            }
        }
        let s = w / CANON_W;
        fill(&mut f, w, 82 * s, 62 * s, 156 * s, 40 * s, [52, 58, 74]);
        text(&mut f, w, 96 * s, 69 * s, s, "START MATCH", [242, 242, 242]);
        text(&mut f, w, 102 * s, 80 * s, s, "PUBG LOBBY", [238, 238, 238]);
        fill(&mut f, w, 206 * s, 2 * s, 112 * s, 46 * s, [56, 62, 78]);
        text(&mut f, w, 214 * s, 7 * s, s, "FRIENDS", [238, 238, 238]);
        text(&mut f, w, 214 * s, 17 * s, s, "MISSIONS", [238, 238, 238]);
        text(&mut f, w, 214 * s, 27 * s, s, "CLAN LIST", [238, 238, 238]);
        // Animated badge / live marker, kept outside the sampled HUD ROIs.
        let by = 132 + (phase % 16) as usize;
        fill(&mut f, w, 24 * s, by * s, 12 * s, 12 * s, [224, 70, 64]);
        f
    }

    /// Animated dark loading screen: the panning backdrop moves behind the
    /// anchored map title and rotating tip text.
    fn animated_loading(w: usize, h: usize, tip: &str, phase: u32) -> Vec<u8> {
        let mut f = vec![0u8; w * h * 3];
        let sx = (w / CANON_W).max(1);
        let sy = (h / CANON_H).max(1);
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) * 3;
                let gx = (x / sx) as u32;
                let gy = (y / sy) as u32;
                let wave = ((gx / 2 + gy / 4 + phase) % 12) as u8;
                f[i] = 8 + wave;
                f[i + 1] = 10 + wave;
                f[i + 2] = 14 + wave;
            }
        }
        let s = w / CANON_W;
        text(&mut f, w, 122 * s, 70 * s, s, "ERANGEL", [242, 242, 242]);
        text(&mut f, w, 98 * s, 82 * s, s, tip, [238, 238, 238]);
        f
    }

    fn analyze_once(w: usize, h: usize, warm: &[Vec<u8>], event: Option<&[u8]>) -> Vec<EventKind> {
        let mut vision = Vision::new();
        let now = Instant::now();
        for f in warm {
            let _ = vision.analyze(&Frame { width: w, height: h, rgb: f }, now);
        }
        let Some(bytes) = event else {
            let f = scene(w, h);
            return vision
                .analyze(&Frame { width: w, height: h, rgb: &f }, now)
                .into_iter()
                .map(|d| d.kind)
                .collect();
        };
        let mut found = Vec::new();
        for _ in 0..3 {
            let next = vision.analyze(&Frame { width: w, height: h, rgb: bytes }, now);
            for d in next {
                if !found.contains(&d.kind) {
                    found.push(d.kind);
                }
            }
        }
        found
    }

    #[test]
    fn all_five_pubg_events_are_detected_at_1080p_and_1440p() {
        for (w, h) in [(1920, 1080), (2560, 1440)] {
            let warm: Vec<Vec<u8>> = (0..4).map(|_| scene(w, h)).collect();
            let kill = with_banner(w, h, "YOU KILLED ENEMY", [240, 72, 62], 150);
            assert!(analyze_once(w, h, &warm, Some(&kill)).contains(&EventKind::Kill), "{w}x{h} kill");
            let knock = with_banner(w, h, "ENEMY KNOCKED OUT", [238, 242, 246], 160);
            assert!(analyze_once(w, h, &warm, Some(&knock)).contains(&EventKind::Knock), "{w}x{h} knock");
            let hs = with_killfeed(w, h, true, false);
            let got = analyze_once(w, h, &warm, Some(&hs));
            assert!(got.contains(&EventKind::Headshot) && got.contains(&EventKind::Kill), "{w}x{h} headshot {got:?}");
            let kf = with_killfeed(w, h, false, false);
            assert!(analyze_once(w, h, &warm, Some(&kf)).contains(&EventKind::Kill), "{w}x{h} killfeed");
            let kf_knock = with_killfeed(w, h, false, true);
            assert!(analyze_once(w, h, &warm, Some(&kf_knock)).contains(&EventKind::Knock), "{w}x{h} knockfeed");
            let win = chicken(w, h);
            assert!(analyze_once(w, h, &warm, Some(&win)).contains(&EventKind::ChickenDinner), "{w}x{h} chicken");
            let dead = death(w, h);
            assert!(analyze_once(w, h, &warm, Some(&dead)).contains(&EventKind::Death), "{w}x{h} death");
            let quiet = scene(w, h);
            assert!(analyze_once(w, h, &warm, Some(&quiet)).is_empty(), "{w}x{h} neutral scene must stay quiet");
        }
    }

    fn fill_scaled(
        frame: &mut [u8],
        w: usize,
        content: ContentMap,
        x: usize,
        y: usize,
        rw: usize,
        rh: usize,
        c: [u8; 3],
    ) {
        if let Some(roi) = map_roi(
            Rect {
                x,
                y,
                w: rw,
                h: rh,
            },
            content,
        ) {
            fill(frame, w, roi.x, roi.y, roi.w, roi.h, c);
        }
    }

    fn text_scaled(
        frame: &mut [u8],
        w: usize,
        content: ContentMap,
        x: usize,
        y: usize,
        value: &str,
        c: [u8; 3],
    ) {
        let mut cx = x;
        for ch in value.chars() {
            for (gy, row) in glyph(ch).iter().enumerate() {
                for gx in 0..5 {
                    if row[gx] != 0 {
                        fill_scaled(frame, w, content, cx + gx, y + gy, 1, 1, c);
                    }
                }
            }
            cx += 6;
        }
    }

    fn with_window_background(w: usize, h: usize, content: ContentMap) -> Vec<u8> {
        let mut f = neutral(w, h, 3);
        if let Some(roi) = map_roi(
            Rect {
                x: 0,
                y: 0,
                w: CANON_W,
                h: CANON_H,
            },
            content,
        ) {
            fill(&mut f, w, roi.x, roi.y, roi.w, roi.h, [18, 24, 34]);
        }
        f
    }

    fn with_window_killfeed(w: usize, h: usize, content: ContentMap, headshot: bool) -> Vec<u8> {
        let mut f = with_window_background(w, h, content);
        fill_scaled(&mut f, w, content, 208, 4, 108, 42, [8, 12, 18]);
        let white = [245, 245, 245];
        text_scaled(&mut f, w, content, 216, 9, "ALPHA", white);
        text_scaled(&mut f, w, content, 268, 9, "BETA", white);
        if headshot {
            fill_scaled(&mut f, w, content, 252, 8, 5, 8, [255, 190, 55]);
        }
        text_scaled(&mut f, w, content, 222, 23, "GAMMA", white);
        text_scaled(&mut f, w, content, 276, 23, "DELTA", white);
        f
    }

    fn with_window_banner(
        w: usize,
        h: usize,
        content: ContentMap,
        value: &str,
        color: [u8; 3],
        box_w: usize,
    ) -> Vec<u8> {
        let mut f = with_window_background(w, h, content);
        fill_scaled(
            &mut f,
            w,
            content,
            (CANON_W - box_w) / 2,
            66,
            box_w,
            34,
            [7, 10, 14],
        );
        let chars = value.chars().count();
        let x = (CANON_W - chars * 6) / 2;
        text_scaled(&mut f, w, content, x, 72, value, color);
        f
    }

    fn with_window_death(w: usize, h: usize, content: ContentMap) -> Vec<u8> {
        let mut f = with_window_background(w, h, content);
        if let Some(roi) = map_roi(
            Rect {
                x: 0,
                y: 0,
                w: CANON_W,
                h: CANON_H,
            },
            content,
        ) {
            fill(&mut f, w, roi.x, roi.y, roi.w, roi.h, [0, 0, 0]);
        }
        let value = "YOU DIED";
        let mut cx = (CANON_W - value.chars().count() * 12) / 2;
        for ch in value.chars() {
            for (gy, row) in glyph(ch).iter().enumerate() {
                for gx in 0..5 {
                    if row[gx] != 0 {
                        fill_scaled(
                            &mut f,
                            w,
                            content,
                            cx + gx * 2,
                            72 + gy * 2,
                            2,
                            2,
                            [240, 72, 62],
                        );
                    }
                }
            }
            cx += 12;
        }
        fill_scaled(&mut f, w, content, 112, 92, 96, 2, [180, 50, 45]);
        f
    }

    fn plain_content(x: i32, y: i32, w: i32, h: i32) -> ContentMap {
        ContentMap {
            x,
            y,
            w,
            h,
            rotation: 0,
            flipped: false,
        }
    }

    #[test]
    fn canonical_content_rect_tracks_output_offset_and_scale() {
        // Sway HEADLESS-2: 1280x720 at scale 2 => 640x360 logical at (1600, 0).
        // A native Wayland 480x270 window at global (1760, 90) covers the
        // right-bottom three quarters of that output.
        let fraction = crate::wayland_capture::view_fraction_in_output(
            (1760, 90, 480, 270),
            "HEADLESS-2",
            "HEADLESS-2",
            (1600, 0, 640, 360),
        )
        .expect("view fraction");
        assert_eq!(
            canonical_content_rect(fraction, 0, false),
            Some(plain_content(80, 45, 240, 135))
        );
        // A view on another output has no mapping for the captured one.
        assert!(crate::wayland_capture::view_fraction_in_output(
            (1760, 90, 480, 270),
            "HEADLESS-2",
            "HEADLESS-1",
            (0, 0, 1600, 900),
        )
        .is_none());
        // Partly off-screen content keeps its full unclipped geometry so
        // HUD anchors stay aligned with the client surface.
        let clipped = canonical_content_rect((-0.125, 0.5, 0.5, 0.75), 0, false).unwrap();
        assert_eq!(clipped, plain_content(-40, 90, 160, 135));
        assert_eq!(
            map_roi(FEED_ROI, clipped),
            Some(Rect { x: 66, y: 92, w: 53, h: 37 })
        );
        assert!(canonical_content_rect((-2.0, 0.0, 1.0, 1.0), 0, false).is_none());
        // 1280x720 output rotated 90 => 720x1280 logical. A 480x270 view at
        // logical (161, 91) lands at buffer (920, 160) with swapped axes.
        let logical = crate::wayland_capture::view_fraction_in_output(
            (1760, 90, 480, 270),
            "HEADLESS-2",
            "HEADLESS-2",
            (1600, 0, 720, 1280),
        )
        .expect("rotated view fraction");
        let buffer = crate::wayland_capture::buffer_fraction(logical, "90").expect("90");
        assert_eq!(
            canonical_content_rect(buffer, 90, false),
            Some(ContentMap {
                x: 230,
                y: 40,
                w: 68,
                h: 120,
                rotation: 90,
                flipped: false,
            })
        );
    }

    #[test]
    fn hud_squeeze_tracks_ultrawide_window_geometry() {
        // 16:9 resolutions keep the 1:1 calibration; 21:9 windows squeeze the
        // HUD to ~75% horizontally and 32:9 to 50%.
        assert_eq!(hud_squeeze_for_size(1920, 1080), 1.0);
        assert_eq!(hud_squeeze_for_size(2560, 1440), 1.0);
        assert_eq!(hud_squeeze_for_size(3840, 2160), 1.0);
        assert_eq!(hud_squeeze_for_size(1280, 1024), 1.0);
        assert!((hud_squeeze_for_size(2560, 1080) - 0.75).abs() < 0.01);
        assert!((hud_squeeze_for_size(3440, 1440) - 0.75).abs() < 0.01);
        assert!((hud_squeeze_for_size(5120, 1440) - 0.5).abs() < 0.01);
        // Unknown or absurd geometry must not inflate detection features.
        assert_eq!(hud_squeeze_for_size(0, 1080), 1.0);
        assert_eq!(hud_squeeze_for_size(1080, 0), 1.0);
        assert_eq!(hud_squeeze_for_size(10000, 100), 0.5);
    }

    #[test]
    fn window_size_from_fraction_tracks_wayland_window_and_rotation() {
        // Fullscreen 21:9 window on a 21:9 output.
        assert_eq!(
            window_size_from_fraction((0.0, 0.0, 1.0, 1.0), 0, (2560, 1080)),
            Some((2560, 1080))
        );
        // Half-width window on a 3440x1440 output.
        assert_eq!(
            window_size_from_fraction((0.0, 0.0, 0.5, 1.0), 0, (3440, 1440)),
            Some((1720, 1440))
        );
        // A 90-degree rotated output swaps the buffer axes back to the
        // window's upright size.
        assert_eq!(
            window_size_from_fraction((0.0, 0.0, 0.75, 0.5), 90, (1920, 1080)),
            Some((540, 1440))
        );
        // Empty or off-screen fractions carry no usable geometry.
        assert_eq!(
            window_size_from_fraction((0.0, 0.0, 0.0, 1.0), 0, (1920, 1080)),
            None
        );
        assert_eq!(
            window_size_from_fraction((2.0, 0.0, 1.0, 1.0), 0, (0, 0)),
            None
        );
    }

    #[test]
    fn map_roi_maps_hud_anchors_inside_window_content() {
        let content = plain_content(80, 45, 240, 135);
        let feed = map_roi(FEED_ROI, content).unwrap();
        assert_eq!(feed, Rect { x: 239, y: 47, w: 80, h: 37 });
        let center = map_roi(CENTER_ROI, content).unwrap();
        assert_eq!(center, Rect { x: 139, y: 90, w: 123, h: 41 });
        // A window too small to contain the HUD anchor collapses and is skipped.
        assert!(map_roi(FEED_ROI, plain_content(80, 45, 1, 1)).is_none());
        // 90-degree rotated window: the HUD anchor turns with the window.
        let rotated = ContentMap {
            x: 230,
            y: 40,
            w: 68,
            h: 120,
            rotation: 90,
            flipped: false,
        };
        assert_eq!(
            map_roi(FEED_ROI, rotated).unwrap(),
            Rect { x: 278, y: 120, w: 19, h: 39 }
        );
        // 180-degree rotation mirrors both axes inside a full-frame window.
        let flipped = ContentMap {
            x: 0,
            y: 0,
            w: 320,
            h: 180,
            rotation: 180,
            flipped: false,
        };
        assert_eq!(
            map_roi(FEED_ROI, flipped).unwrap(),
            Rect { x: 2, y: 128, w: 106, h: 50 }
        );
    }

    #[test]
    fn content_local_point_inverts_all_orientations() {
        let bases = [
            plain_content(80, 45, 240, 135),
            plain_content(-60, 140, 120, 68),
            plain_content(260, -20, 120, 68),
        ];
        for base in bases {
            for rotation in [0u16, 90, 180, 270] {
                for flipped in [false, true] {
                    let content = ContentMap {
                        rotation,
                        flipped,
                        ..base
                    };
                    for (u, v) in [(0.0, 0.0), (78.0, 60.0), (242.0, 114.0), (319.0, 179.0)] {
                        let (x, y) = content.point(u, v);
                        let (got_u, got_v) = content.local_point(x, y).expect("inverse point");
                        assert!((got_u - u).abs() < 1e-9, "{content:?}: u {got_u} != {u}");
                        assert!((got_v - v).abs() < 1e-9, "{content:?}: v {got_v} != {v}");
                    }
                }
            }
        }
        let full = plain_content(0, 0, 320, 180);
        assert!(full.covers_output_point(160.0, 90.0));
        assert!(!full.covers_output_point(320.0, 180.0));
        let cropped = plain_content(260, 140, 120, 68);
        assert!(cropped.covers_output_point(300.0, 170.0));
        assert!(!cropped.covers_output_point(250.0, 130.0));
    }

    #[test]
    fn vision_maps_feed_roi_into_window_content_rect() {
        let content = plain_content(80, 45, 240, 135);
        let base = neutral(320, 180, 3);
        let warm = [base.clone(), base.clone()];
        let event = with_window_killfeed(320, 180, content, true);
        fn frame_size(bytes: &[u8]) -> Frame<'_> {
            Frame {
                width: 320,
                height: 180,
                rgb: bytes,
            }
        }
        let now = Instant::now();
        // Whole-output ROIs (the pre-fix behaviour) miss the window feed.
        let mut plain = Vision::new();
        for f in &warm {
            let _ = plain.analyze(&frame_size(f), now);
        }
        let unmapped: Vec<EventKind> = plain
            .analyze(&frame_size(&event), now)
            .into_iter()
            .map(|d| d.kind)
            .collect();
        assert!(
            unmapped.is_empty(),
            "whole-output ROIs must not fire from the shifted window: {unmapped:?}"
        );
        // Window-relative ROIs detect the headshot + kill in the same frame.
        let mut mapped = Vision::with_content(Some(content));
        for f in &warm {
            let _ = mapped.analyze(&frame_size(f), now);
        }
        let mut kinds = Vec::new();
        for _ in 0..3 {
            for d in mapped.analyze(&frame_size(&event), now) {
                if !kinds.contains(&d.kind) {
                    kinds.push(d.kind);
                }
            }
        }
        assert!(
            kinds.contains(&EventKind::Headshot) && kinds.contains(&EventKind::Kill),
            "mapped window ROIs did not detect the headshot kill feed: {kinds:?}"
        );
    }

    #[test]
    fn vision_maps_feed_roi_into_rotated_window_content() {
        // Measured 480x270 windows in a 1280x720 wlr-screencopy buffer map to
        // these 320x180 canonical rects for 90/180/270-degree output transforms.
        let cases = [
            ContentMap {
                x: 230,
                y: 40,
                w: 68,
                h: 120,
                rotation: 90,
                flipped: false,
            },
            ContentMap {
                x: 160,
                y: 90,
                w: 120,
                h: 68,
                rotation: 180,
                flipped: false,
            },
            ContentMap {
                x: 90,
                y: 40,
                w: 68,
                h: 120,
                rotation: 270,
                flipped: false,
            },
        ];
        let base = neutral(320, 180, 3);
        let warm = [base.clone(), base.clone()];
        fn frame_size(bytes: &[u8]) -> Frame<'_> {
            Frame {
                width: 320,
                height: 180,
                rgb: bytes,
            }
        }
        let now = Instant::now();
        for content in cases {
            let event = with_window_killfeed(320, 180, content, true);
            // Treating the rotated window as unrotated (pre-fix) misses the feed.
            let mut wrong = Vision::with_content(Some(plain_content(
                content.x, content.y, content.w, content.h,
            )));
            for f in &warm {
                let _ = wrong.analyze(&frame_size(f), now);
            }
            let missed: Vec<EventKind> = wrong
                .analyze(&frame_size(&event), now)
                .into_iter()
                .map(|d| d.kind)
                .collect();
            assert!(
                missed.is_empty(),
                "unrotated ROIs must not fire from a rotated window: {missed:?}"
            );
            for _ in 0..3 {
                let mut mapped = Vision::with_content(Some(content));
                for f in &warm {
                    let _ = mapped.analyze(&frame_size(f), now);
                }
                let mut kinds = Vec::new();
                for _ in 0..3 {
                    for d in mapped.analyze(&frame_size(&event), now) {
                        if !kinds.contains(&d.kind) {
                            kinds.push(d.kind);
                        }
                    }
                }
                assert!(
                    kinds.contains(&EventKind::Headshot) && kinds.contains(&EventKind::Kill),
                    "rotated window ROIs did not detect the headshot kill feed for {content:?}: {kinds:?}"
                );
            }
        }
    }

    #[test]
    fn vision_maps_feed_roi_into_flipped_window_content() {
        // Measured 480x270 windows in a 1280x720 wlr-screencopy buffer map to
        // these 320x180 canonical rects for flipped output transforms.
        let cases = [
            ContentMap {
                x: 160,
                y: 23,
                w: 120,
                h: 67,
                rotation: 0,
                flipped: true,
            },
            ContentMap {
                x: 230,
                y: 20,
                w: 68,
                h: 120,
                rotation: 90,
                flipped: true,
            },
            ContentMap {
                x: 40,
                y: 90,
                w: 120,
                h: 68,
                rotation: 180,
                flipped: true,
            },
            ContentMap {
                x: 23,
                y: 40,
                w: 67,
                h: 120,
                rotation: 270,
                flipped: true,
            },
        ];
        let base = neutral(320, 180, 3);
        let warm = [base.clone(), base.clone()];
        fn frame_size(bytes: &[u8]) -> Frame<'_> {
            Frame {
                width: 320,
                height: 180,
                rgb: bytes,
            }
        }
        let now = Instant::now();
        for content in cases {
            let event = with_window_killfeed(320, 180, content, true);
            // Treating the flipped window as upright (pre-fix) misses the feed.
            let mut wrong = Vision::with_content(Some(ContentMap {
                flipped: false,
                ..content
            }));
            for f in &warm {
                let _ = wrong.analyze(&frame_size(f), now);
            }
            let missed: Vec<EventKind> = wrong
                .analyze(&frame_size(&event), now)
                .into_iter()
                .map(|d| d.kind)
                .collect();
            assert!(
                missed.is_empty(),
                "upright ROIs must not fire from a flipped window: {missed:?}"
            );
            for _ in 0..3 {
                let mut mapped = Vision::with_content(Some(content));
                for f in &warm {
                    let _ = mapped.analyze(&frame_size(f), now);
                }
                let mut kinds = Vec::new();
                for _ in 0..3 {
                    for d in mapped.analyze(&frame_size(&event), now) {
                        if !kinds.contains(&d.kind) {
                            kinds.push(d.kind);
                        }
                    }
                }
                assert!(
                    kinds.contains(&EventKind::Headshot) && kinds.contains(&EventKind::Kill),
                    "flipped window ROIs did not detect the headshot kill feed for {content:?}: {kinds:?}"
                );
            }
        }
    }

    #[test]
    fn vision_maps_roi_for_partially_offscreen_window() {
        // A 480x270 window at logical (-240, 90) on a 1280x720 output leaves
        // only its right half visible. Its unclipped canonical rect starts at
        // x=-60, so the headshot marker remains inside FEED_ROI.
        let content = plain_content(-60, 23, 120, 67);
        assert_eq!(
            map_roi(FEED_ROI, content),
            Some(Rect { x: 20, y: 24, w: 39, h: 18 })
        );
        let base = neutral(320, 180, 3);
        let warm = [base.clone(), base.clone()];
        let event = with_window_killfeed(320, 180, content, true);
        fn frame_size(bytes: &[u8]) -> Frame<'_> {
            Frame {
                width: 320,
                height: 180,
                rgb: bytes,
            }
        }
        let now = Instant::now();
        // The previous clipped content rect (x=0..60) drops the gold marker
        // and misclassifies the headshot as a kill.
        let clipped = plain_content(0, 23, 60, 67);
        let mut wrong = Vision::with_content(Some(clipped));
        for f in &warm {
            let _ = wrong.analyze(&frame_size(f), now);
        }
        let wrong_kinds: Vec<EventKind> = wrong
            .analyze(&frame_size(&event), now)
            .into_iter()
            .map(|d| d.kind)
            .collect();
        assert!(
            !wrong_kinds.contains(&EventKind::Headshot),
            "clipped content must not see the offscreen headshot marker: {wrong_kinds:?}"
        );
        let mut mapped = Vision::with_content(Some(content));
        for f in &warm {
            let _ = mapped.analyze(&frame_size(f), now);
        }
        let mut kinds = Vec::new();
        for _ in 0..3 {
            for d in mapped.analyze(&frame_size(&event), now) {
                if !kinds.contains(&d.kind) {
                    kinds.push(d.kind);
                }
            }
        }
        assert!(
            kinds.contains(&EventKind::Headshot) && kinds.contains(&EventKind::Kill),
            "offscreen window ROIs did not detect the headshot kill feed: {kinds:?}"
        );
    }

    fn analyze_with_content(
        content: ContentMap,
        background: &[u8],
        event: &[u8],
    ) -> Vec<EventKind> {
        fn frame_size(bytes: &[u8]) -> Frame<'_> {
            Frame {
                width: 320,
                height: 180,
                rgb: bytes,
            }
        }
        let now = Instant::now();
        let mut vision = Vision::with_content(Some(content));
        for _ in 0..2 {
            let _ = vision.analyze(&frame_size(background), now);
        }
        let mut kinds = Vec::new();
        for _ in 0..3 {
            for d in vision.analyze(&frame_size(event), now) {
                if !kinds.contains(&d.kind) {
                    kinds.push(d.kind);
                }
            }
        }
        kinds
    }

    #[test]
    fn vision_analyzes_each_visible_roi_when_other_roi_is_offscreen() {
        // A 480x270 window at logical (160,640) on a 1280x720 output leaves
        // only its top strip visible. FEED_ROI still intersects the frame,
        // while CENTER_ROI is entirely below it; the visible feed must not be
        // discarded just because the other HUD anchor is off-screen.
        let bottom = plain_content(40, 160, 120, 68);
        assert_eq!(
            map_roi(FEED_ROI, bottom),
            Some(Rect { x: 120, y: 161, w: 39, h: 19 })
        );
        assert_eq!(map_roi(CENTER_ROI, bottom), None);
        let bottom_bg = with_window_background(320, 180, bottom);
        let bottom_event = with_window_killfeed(320, 180, bottom, true);
        let feed_kinds = analyze_with_content(bottom, &bottom_bg, &bottom_event);
        assert!(
            feed_kinds.contains(&EventKind::Headshot)
                && feed_kinds.contains(&EventKind::Kill),
            "bottom-offscreen window did not detect the visible headshot feed: {feed_kinds:?}"
        );

        // The inverse crop (window shifted above the output) hides FEED_ROI
        // while CENTER_ROI remains visible; the center banner must still work.
        let top = plain_content(40, -20, 120, 68);
        assert_eq!(map_roi(FEED_ROI, top), None);
        assert!(map_roi(CENTER_ROI, top).is_some());
        let top_bg = with_window_background(320, 180, top);
        let top_event = with_window_banner(
            320,
            180,
            top,
            "YOU KILLED ENEMY",
            [240, 72, 62],
            150,
        );
        let banner_kinds = analyze_with_content(top, &top_bg, &top_event);
        assert!(
            banner_kinds.contains(&EventKind::Kill),
            "top-offscreen window did not detect the visible center banner: {banner_kinds:?}"
        );
    }

    /// Build a 1280x720 output frame containing the 480x270 Wayland ROI
    /// helper window at `(win_x, 90)`. The helper renders a 320x180 HUD
    /// template scaled by 1.5 px per canonical pixel (see helper/roi_window.c).
    fn right_edge_banner_frame(win_x: usize, banner: bool) -> Vec<u8> {
        let (ow, oh) = (1280usize, 720usize);
        let (ww, wh) = (480usize, 270usize);
        let mut out = neutral(ow, oh, 5);
        let mut win = vec![0u8; ww * wh * 3];
        fill(&mut win, ww, 0, 0, ww, wh, [18, 24, 34]);
        if banner {
            fill(&mut win, ww, 90, 93, 300, 63, [7, 10, 14]);
            text(&mut win, ww, 96, 108, 3, "YOU KILLED ENEMY", [240, 72, 62]);
        }
        let visible = ow - win_x;
        for y in 0..wh {
            let dst = ((90 + y) * ow + win_x) * 3;
            let src = y * ww * 3;
            out[dst..dst + visible * 3].copy_from_slice(&win[src..src + visible * 3]);
        }
        out
    }

    #[test]
    fn vision_detects_banner_in_partially_visible_right_edge_roi() {
        // A 480x270 window at logical (1120, 90) on a 1280x720 output leaves
        // only its left 160 px (33%) visible. FEED_ROI is completely
        // off-screen and CENTER_ROI keeps only its first 29 columns of the
        // window's HUD template; the visible red banner must still emit Kill.
        let content = plain_content(280, 23, 120, 67);
        assert_eq!(map_roi(FEED_ROI, content), None);
        assert_eq!(
            map_roi(CENTER_ROI, content),
            Some(Rect {
                x: 309,
                y: 45,
                w: 11,
                h: 20
            })
        );
        let warm = right_edge_banner_frame(1120, false);
        let event = right_edge_banner_frame(1120, true);
        fn frame(bytes: &[u8]) -> Frame<'_> {
            Frame {
                width: 1280,
                height: 720,
                rgb: bytes,
            }
        }
        let now = Instant::now();
        let mut vision = Vision::with_content(Some(content));
        for _ in 0..2 {
            let _ = vision.analyze(&frame(&warm), now);
        }
        let mut kinds = Vec::new();
        for _ in 0..3 {
            for d in vision.analyze(&frame(&event), now) {
                if !kinds.contains(&d.kind) {
                    kinds.push(d.kind);
                }
            }
        }
        assert!(
            kinds.contains(&EventKind::Kill),
            "partially visible right-edge banner was not detected: {kinds:?}"
        );
    }

    #[test]
    fn vision_detects_death_overlay_in_right_bottom_cropped_window() {
        // A 480x270 window at logical (1040, 560) on a 1280x720 output leaves
        // only its top-left 240x160 px visible. The desktop outside the window
        // stays bright, so whole-output luminance barely moves when the death
        // overlay darkens the game; the visible window content still must.
        let content = plain_content(260, 140, 120, 67);
        let warm = with_window_background(320, 180, content);
        let event = with_window_death(320, 180, content);
        let kinds = analyze_with_content(content, &warm, &event);
        assert!(
            kinds.contains(&EventKind::Death),
            "right/bottom cropped death overlay was not classified as Death: {kinds:?}"
        );
    }

    #[test]
    fn vision_detects_death_overlay_in_flipped_cropped_window() {
        // Measured 480x270 windows in a 1280x720 wlr-screencopy buffer on
        // flipped outputs, moved so the window is cropped by the output edge
        // while the death banner stays visible. The bright desktop outside the
        // window must not dilute the darkening, and the flipped HUD axes must
        // still map the visible banner into the centre ROI.
        let cases = [
            // 480x270 at logical (1040, 560) on a flipped 1280x720 output:
            // buffer fraction (-0.1875, 0.7778, 0.375, 0.375) keeps the
            // top-right 60x40 canonical pixels inside the output.
            ContentMap {
                x: -60,
                y: 140,
                w: 120,
                h: 68,
                rotation: 0,
                flipped: true,
            },
            ContentMap {
                x: 220,
                y: 23,
                w: 120,
                h: 67,
                rotation: 0,
                flipped: true,
            },
            ContentMap {
                x: 270,
                y: 20,
                w: 68,
                h: 120,
                rotation: 90,
                flipped: true,
            },
            ContentMap {
                x: -20,
                y: 90,
                w: 120,
                h: 68,
                rotation: 180,
                flipped: true,
            },
            ContentMap {
                x: 23,
                y: 100,
                w: 67,
                h: 120,
                rotation: 270,
                flipped: true,
            },
        ];
        for content in cases {
            let warm = with_window_background(320, 180, content);
            let event = with_window_death(320, 180, content);
            let kinds = analyze_with_content(content, &warm, &event);
            assert!(
                kinds.contains(&EventKind::Death),
                "flipped/cropped death overlay was not classified as Death for {content:?}: {kinds:?}"
            );
        }
    }

    #[test]
    fn vision_detects_death_overlay_in_right_top_bottom_cropped_window() {
        // A 1600x900 window at logical (700, -45) on a 1280x720 output leaves
        // only its left 580x720 strip visible; the canonical content rect is
        // {x:175, y:-11, w:400, h:225}. The centred death announcement is
        // almost entirely off the right edge, so only a narrow red fragment
        // remains in CENTER_ROI while the visible window content darkens.
        let content = plain_content(175, -11, 400, 225);
        let warm = with_window_background(320, 180, content);
        let event = with_window_death(320, 180, content);
        let kinds = analyze_with_content(content, &warm, &event);
        assert!(
            kinds.contains(&EventKind::Death),
            "right/top/bottom cropped death overlay was not classified as Death: {kinds:?}"
        );
    }

    #[test]
    fn vision_detects_center_banners_in_rotated_window_content() {
        // A 480x270 window in a 1280x720 buffer maps to a 120x68 canonical
        // rect, so 90/270-degree outputs are 68x120. The banner stays upright
        // inside the game window while the captured frame shows it rotated;
        // `Vision::feature` iterates the canonical ROI and maps every sample
        // through `ContentMap::point`, so mask/span_x/bands stay in canonical
        // axes for all rotations and flips and Kill/Knock/Chicken must fire.
        let cases = [
            ContentMap {
                x: 230,
                y: 40,
                w: 68,
                h: 120,
                rotation: 90,
                flipped: false,
            },
            ContentMap {
                x: 90,
                y: 40,
                w: 68,
                h: 120,
                rotation: 270,
                flipped: false,
            },
            ContentMap {
                x: 230,
                y: 20,
                w: 68,
                h: 120,
                rotation: 90,
                flipped: true,
            },
            ContentMap {
                x: 230,
                y: 20,
                w: 68,
                h: 120,
                rotation: 270,
                flipped: true,
            },
            ContentMap {
                x: 160,
                y: 90,
                w: 120,
                h: 68,
                rotation: 180,
                flipped: false,
            },
            ContentMap {
                x: 40,
                y: 90,
                w: 120,
                h: 68,
                rotation: 180,
                flipped: true,
            },
        ];
        let banners = [
            ("YOU KILLED ENEMY", [240u8, 72, 62], 150usize, EventKind::Kill),
            ("ENEMY KNOCKED OUT", [238, 242, 246], 160, EventKind::Knock),
            (
                "WINNER WINNER CHICKEN DINNER",
                [255, 190, 55],
                260,
                EventKind::ChickenDinner,
            ),
        ];
        for content in cases {
            let warm = with_window_background(320, 180, content);
            for (text, color, box_w, expected) in banners {
                let event = with_window_banner(320, 180, content, text, color, box_w);
                let kinds = analyze_with_content(content, &warm, &event);
                assert!(
                    kinds.contains(&expected),
                    "rotated banner {text:?} was not detected as {expected:?} for {content:?}: {kinds:?}"
                );
            }
        }
    }

    #[test]
    fn vision_death_overlay_does_not_emit_kill_banner_on_held_frames() {
        // A held death overlay keeps the window dark and its red "YOU DIED"
        // text on every frame. Only the darkening transition is Death; the
        // following static frames must not be reclassified as a red kill
        // banner from CENTER_ROI (the Wayland content-mapped path used to
        // emit Death then Kill for the same overlay).
        let cases = [
            plain_content(0, 0, 320, 180),
            plain_content(80, 45, 240, 135),
            ContentMap {
                x: 175,
                y: -11,
                w: 225,
                h: 400,
                rotation: 90,
                flipped: false,
            },
        ];
        for content in cases {
            let warm = with_window_background(320, 180, content);
            let event = with_window_death(320, 180, content);
            let kinds = analyze_with_content(content, &warm, &event);
            assert!(
                kinds.contains(&EventKind::Death),
                "death overlay was not detected for {content:?}: {kinds:?}"
            );
            assert!(
                !kinds.contains(&EventKind::Kill),
                "held death overlay was reclassified as Kill for {content:?}: {kinds:?}"
            );
        }
    }

    #[test]
    fn vision_long_held_death_overlay_stays_death_and_never_kills() {
        // The moving luma baseline used to drift toward the darkened death
        // frame; after ~12 sampled frames `darkened` cleared and the red
        // "YOU DIED" text on the still-held overlay was reclassified as a
        // Kill banner. A centre banner on screen must keep the baseline from
        // adapting so the overlay keeps reading as darkened while shown.
        let content = plain_content(0, 0, 320, 180);
        let warm = with_window_background(320, 180, content);
        let event = with_window_death(320, 180, content);
        fn frame(bytes: &[u8]) -> Frame<'_> {
            Frame {
                width: 320,
                height: 180,
                rgb: bytes,
            }
        }
        let now = Instant::now();
        let mut vision = Vision::with_content(Some(content));
        for _ in 0..2 {
            let _ = vision.analyze(&frame(&warm), now);
        }
        let mut kinds = Vec::new();
        for _ in 0..30 {
            for d in vision.analyze(&frame(&event), now) {
                if !kinds.contains(&d.kind) {
                    kinds.push(d.kind);
                }
            }
        }
        assert!(
            kinds.contains(&EventKind::Death),
            "held death overlay was not detected: {kinds:?}"
        );
        assert!(
            !kinds.contains(&EventKind::Kill),
            "long held death overlay was reclassified as Kill: {kinds:?}"
        );
    }

    #[test]
    fn vision_detects_scaled_hud_and_4_3_events() {
        // PUBG's HUD scale setting shrinks both glyph axes; the window aspect
        // independently widens (4:3) or squeezes (ultrawide) the canonical
        // horizontal extent. Widgets stay anchored (centre banners at the
        // centre, the kill feed at the top-right), so a smaller HUD scale
        // shrinks text and its ROI densities instead of moving it off-ROI.
        // At 70% the default 16:9 thresholds miss the kill/knock/death cues.
        let cases: [(&str, (u32, u32), f32); 5] = [
            ("16:9 hud1.0", (1920, 1080), 1.0),
            ("16:9 hud0.8", (1920, 1080), 0.8),
            ("16:9 hud0.7", (1920, 1080), 0.7),
            ("21:9 hud0.8", (2560, 1080), 0.8),
            ("4:3 hud1.0", (1024, 768), 1.0),
        ];
        for (label, (ww, wh), hud) in cases {
            let (fw, fh) = (640usize, 360usize);
            // 16:9 is the 1:1 calibration; narrower/wider windows scale the
            // horizontal HUD axis in the captured 320x180 canonical grid.
            let qy = hud;
            let qx = ((16.0 / 9.0) / (ww as f32 / wh as f32)) * hud;
            let warm: Vec<Vec<u8>> = (0..4).map(|_| scene(fw, fh)).collect();
            let tag = format!("{label} {ww}x{wh}@{fw}x{fh} qx={qx:.3} qy={qy:.3}");
            let kill = ui_banner(fw, fh, qx, qy, "YOU KILLED ENEMY", [240, 72, 62], 150.0);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&kill))
                    .contains(&EventKind::Kill),
                "{tag} kill banner missed"
            );
            let knock =
                ui_banner(fw, fh, qx, qy, "ENEMY KNOCKED OUT", [238, 242, 246], 160.0);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&knock))
                    .contains(&EventKind::Knock),
                "{tag} knock banner missed"
            );
            let hs = ui_feed(fw, fh, qx, qy, true, false);
            let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&hs));
            assert!(
                got.contains(&EventKind::Headshot) && got.contains(&EventKind::Kill),
                "{tag} headshot feed missed: {got:?}"
            );
            let kn = ui_feed(fw, fh, qx, qy, false, true);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&kn))
                    .contains(&EventKind::Knock),
                "{tag} knock feed missed"
            );
            let win = ui_chicken(fw, fh, qx, qy);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&win))
                    .contains(&EventKind::ChickenDinner),
                "{tag} chicken dinner missed"
            );
            let dead = ui_death(fw, fh, qx, qy);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&dead))
                    .contains(&EventKind::Death),
                "{tag} death overlay missed"
            );
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, None).is_empty(),
                "{tag} quiet scene must stay quiet"
            );
        }
    }

    #[test]
    fn min_hud_scale_1440p_4k_ultrawide_banners_are_detected() {
        // PUBG's HUD scale slider reaches 60%. At 1440p, 4K and 21:9 the
        // captured centre banner shrinks on both axes; its foreground and
        // adjacent-foreground edge pairs shrink with the glyph area, so the
        // ROI scaling contract must normalise edge by the same area scale as
        // foreground or the 60% kill/knock/death banners are dropped.
        let cases: [(&str, (u32, u32), f32); 4] = [
            ("1440p", (2560, 1440), 0.6),
            ("4K", (3840, 2160), 0.6),
            ("21:9 1440p", (3440, 1440), 0.6),
            ("21:9 1080p", (2560, 1080), 0.6),
        ];
        let (fw, fh) = (640usize, 360usize);
        let mut failures: Vec<String> = Vec::new();
        for (label, (ww, wh), hud) in cases {
            let qy = hud;
            let qx = ((16.0 / 9.0) / (ww as f32 / wh as f32)) * hud;
            let warm: Vec<Vec<u8>> = (0..4).map(|_| scene(fw, fh)).collect();
            let probes: [(&str, Vec<u8>, EventKind); 3] = [
                (
                    "kill-banner",
                    ui_banner(fw, fh, qx, qy, "YOU KILLED ENEMY", [240, 72, 62], 150.0),
                    EventKind::Kill,
                ),
                (
                    "knock-banner",
                    ui_banner(fw, fh, qx, qy, "ENEMY KNOCKED OUT", [238, 242, 246], 160.0),
                    EventKind::Knock,
                ),
                (
                    "death-overlay",
                    ui_death(fw, fh, qx, qy),
                    EventKind::Death,
                ),
            ];
            for (probe, frame, expected) in probes {
                let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&frame));
                if !got.contains(&expected) {
                    failures.push(format!(
                        "{label} {ww}x{wh} {probe}: expected {expected:?}, got {got:?}"
                    ));
                }
            }
            let quiet = analyze_window_frame((ww, wh), fw, fh, &warm, None);
            if !quiet.is_empty() {
                failures.push(format!(
                    "{label} {ww}x{wh} quiet: expected no events, got {quiet:?}"
                ));
            }
        }
        assert!(
            failures.is_empty(),
            "HUD 0.60 ROI scaling missed events: {}",
            failures.join("; ")
        );
    }

    #[test]
    fn vision_detects_32_9_hud_events_with_subcell_sampling() {
        // A 32:9 window halves the horizontal HUD extent. Squashed into the
        // 640x360 capture frame its glyph strokes are 1px wide, so a single
        // sample per canonical cell either hits or misses a whole stroke and
        // the knock and chicken-dinner banners were dropped.
        let (ww, wh, fw, fh) = (5120u32, 1440u32, 640usize, 360usize);
        let q = hud_squeeze_for_size(ww, wh);
        let warm: Vec<Vec<u8>> = (0..4).map(|_| scene(fw, fh)).collect();
        let kill = ui_banner(fw, fh, q, 1.0, "YOU KILLED ENEMY", [240, 72, 62], 150.0);
        assert!(
            analyze_window_frame((ww, wh), fw, fh, &warm, Some(&kill)).contains(&EventKind::Kill),
            "32:9 kill banner missed"
        );
        let knock = ui_banner(fw, fh, q, 1.0, "ENEMY KNOCKED OUT", [238, 242, 246], 160.0);
        assert!(
            analyze_window_frame((ww, wh), fw, fh, &warm, Some(&knock)).contains(&EventKind::Knock),
            "32:9 knock banner missed"
        );
        let hs = ui_feed(fw, fh, q, 1.0, true, false);
        let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&hs));
        assert!(
            got.contains(&EventKind::Headshot) && got.contains(&EventKind::Kill),
            "32:9 headshot feed missed: {got:?}"
        );
        let kn = ui_feed(fw, fh, q, 1.0, false, true);
        assert!(
            analyze_window_frame((ww, wh), fw, fh, &warm, Some(&kn)).contains(&EventKind::Knock),
            "32:9 knock feed missed"
        );
        let win = ui_chicken(fw, fh, q, 1.0);
        assert!(
            analyze_window_frame((ww, wh), fw, fh, &warm, Some(&win))
                .contains(&EventKind::ChickenDinner),
            "32:9 chicken dinner missed"
        );
        let dead = ui_death(fw, fh, q, 1.0);
        assert!(
            analyze_window_frame((ww, wh), fw, fh, &warm, Some(&dead)).contains(&EventKind::Death),
            "32:9 death overlay missed"
        );
        assert!(
            analyze_window_frame((ww, wh), fw, fh, &warm, None).is_empty(),
            "32:9 quiet scene must stay quiet"
        );
    }

    #[test]
    fn vision_holds_kill_attribution_through_long_spectating_until_a_menu() {
        // After death the player can spectate for minutes. Other players'
        // kill-feed rows and centre banners keep arriving while the in-match
        // camera keeps panning, so the hold must last well past the old 30 s
        // window. A lobby/loading screen ends it so the next match counts.
        let (w, h) = (2560, 1440);
        let start = Instant::now();
        let mut vision = Vision::new();
        let at_ms = std::cell::Cell::new(0u64);
        // Two prebuilt panning world frames cycled in order stand in for a
        // live camera: consecutive frames keep moving without paying for a
        // fresh 2560x1440 fixture on every 333 ms tick of a 180 s spectate.
        let phases = [20u32, 40u32];
        let worlds: Vec<Vec<u8>> = phases.iter().map(|&p| world(w, h, p)).collect();
        let mut tick = 0usize;
        let step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
            let now = at_ms.get() + 333;
            at_ms.set(now);
            vision
                .analyze(
                    &Frame {
                        width: w,
                        height: h,
                        rgb: bytes,
                    },
                    start + Duration::from_millis(now),
                )
                .into_iter()
                .map(|d| d.kind)
                .collect()
        };
        let advance = |vision: &mut Vision, tick: &mut usize| -> Vec<EventKind> {
            let frame = &worlds[*tick % worlds.len()];
            *tick += 1;
            step(vision, frame)
        };
        for _ in 0..6 {
            assert!(advance(&mut vision, &mut tick).is_empty());
        }
        let dead = world_death(w, h, phases[1]);
        let mut death_seen = Vec::new();
        for _ in 0..3 {
            death_seen.extend(step(&mut vision, &dead));
        }
        assert!(
            death_seen.contains(&EventKind::Death),
            "death overlay was not detected: {death_seen:?}"
        );

        // Killcam + spectator: the camera keeps moving while other players'
        // kills arrive at 5 s, 35 s, 65 s, 120 s and 180 s.
        let mut suppressed = Vec::new();
        for offset_s in [5u64, 35, 65, 120, 180] {
            while at_ms.get() < offset_s * 1000 {
                suppressed.extend(advance(&mut vision, &mut tick));
            }
            let feed_phase = phases[tick % phases.len()];
            tick += 1;
            suppressed.extend(step(
                &mut vision,
                &world_feed(w, h, feed_phase, "ALPHA/BETA/GAMMA/DELTA", true, false),
            ));
            let banner_phase = phases[tick % phases.len()];
            tick += 1;
            suppressed.extend(step(
                &mut vision,
                &world_banner(w, h, banner_phase, "ENEMY KNOCKED OUT", [238, 242, 246], 160),
            ));
        }
        assert!(
            !suppressed.iter().any(|k| matches!(
                k,
                EventKind::Kill | EventKind::Knock | EventKind::Headshot
            )),
            "killcam/spectator feed and banners were attributed as player kills: {suppressed:?}"
        );

        // Returning to the lobby ends the hold; the next match is attributed.
        let menu = lobby(w, h, false);
        for _ in 0..4 {
            let _ = step(&mut vision, &menu);
        }
        let mut live = Vec::new();
        for _ in 0..8 {
            live.extend(advance(&mut vision, &mut tick));
        }
        assert!(
            live.is_empty(),
            "quiet match start after the lobby must stay quiet: {live:?}"
        );
        let feed = world_feed(
            w,
            h,
            phases[tick % phases.len()],
            "ALPHA/BETA/GAMMA/DELTA",
            false,
            true,
        );
        let mut recovered = Vec::new();
        for _ in 0..3 {
            recovered.extend(step(&mut vision, &feed));
        }
        assert!(
            recovered.contains(&EventKind::Knock),
            "kill feed stayed suppressed after the lobby and a new match: {recovered:?}"
        );
    }

    #[test]
    fn vision_animated_lobby_releases_the_death_hold_for_the_next_match() {
        // Regression: the real PUBG lobby keeps animating (background scene,
        // character loop), so the "still for 6 frames" lobby latch never
        // fired. The post-death kill attribution hold was then renewed on
        // every lobby frame and survived into the next match, silencing its
        // first kill feed. An animated lobby must be recognised as
        // non-gameplay (no survival HUD), which clears the hold, and the next
        // match must be attributed again once its survival HUD is back.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let mut vision = Vision::new();
        let at_ms = std::cell::Cell::new(0u64);
        let step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
            let now = at_ms.get() + 333;
            at_ms.set(now);
            vision
                .analyze(
                    &Frame {
                        width: w,
                        height: h,
                        rgb: bytes,
                    },
                    start + Duration::from_millis(now),
                )
                .into_iter()
                .map(|d| d.kind)
                .collect()
        };

        // Guard that the fixture really animates: the whole-frame stillness
        // condition must never be what recognised the lobby.
        let mut probe = Vision::new();
        let _ = probe.analyze(
            &Frame {
                width: w,
                height: h,
                rgb: &animated_lobby(w, h, 0),
            },
            start,
        );
        let _ = probe.analyze(
            &Frame {
                width: w,
                height: h,
                rgb: &animated_lobby(w, h, 4),
            },
            start,
        );
        let (_, _, lobby_motion, _) = probe.frame_delta(None).expect("frame delta");
        assert!(
            lobby_motion >= STATIC_MOTION_MAX,
            "animated lobby fixture must keep moving: motion={lobby_motion}"
        );

        let mut phase = 0u32;
        for _ in 0..6 {
            phase += 20;
            assert!(step(&mut vision, &world(w, h, phase)).is_empty());
        }
        let dead = world_death(w, h, phase);
        let mut death_seen = Vec::new();
        for _ in 0..3 {
            death_seen.extend(step(&mut vision, &dead));
        }
        assert!(
            death_seen.contains(&EventKind::Death),
            "death overlay was not detected: {death_seen:?}"
        );
        assert!(
            vision.dead_until.is_some(),
            "death overlay did not arm the kill attribution hold"
        );

        // Killcam / spectating: the survival HUD stays up (the spectated
        // player's health bar) while other players' feeds and banners arrive.
        let mut suppressed = Vec::new();
        for i in 0..12u32 {
            phase += 20;
            if i % 3 == 0 {
                suppressed.extend(step(&mut vision, &world(w, h, phase)));
            }
            suppressed.extend(step(
                &mut vision,
                &world_feed(w, h, phase, "ALPHA/BETA/GAMMA/DELTA", true, false),
            ));
            suppressed.extend(step(
                &mut vision,
                &world_banner(w, h, phase, "ENEMY KNOCKED OUT", [238, 242, 246], 160),
            ));
        }
        assert!(
            !suppressed.iter().any(|k| matches!(
                k,
                EventKind::Kill | EventKind::Knock | EventKind::Headshot
            )),
            "spectator feed and banners were attributed as player kills: {suppressed:?}"
        );

        // Animated lobby: panning background, anchored white menu text, no
        // survival HUD.
        let phases = [0u32, 4, 8];
        let lobbies: Vec<Vec<u8>> = phases.iter().map(|&p| animated_lobby(w, h, p)).collect();
        let mut stray = Vec::new();
        for i in 0..18 {
            stray.extend(step(&mut vision, &lobbies[i % lobbies.len()]));
        }
        assert!(
            stray.is_empty(),
            "animated lobby UI was attributed as a match event: {stray:?}"
        );
        assert!(
            vision.non_gameplay,
            "animated lobby was not recognised as a non-gameplay screen"
        );
        assert!(
            vision.dead_until.is_none(),
            "kill attribution hold survived the animated lobby"
        );

        // Loading screen (animated tips), then the new match: the survival
        // HUD (health bar) returns and the camera starts panning again.
        for i in 0..16u32 {
            let tip = if i % 8 < 4 {
                "ERANGEL LOADING TIP"
            } else {
                "PUBG LOADING TIP"
            };
            stray.extend(step(&mut vision, &animated_loading(w, h, tip, (i * 4) % 12)));
        }
        assert!(
            stray.is_empty(),
            "loading screen text was attributed as a match event: {stray:?}"
        );
        assert!(
            vision.dead_until.is_none(),
            "loading screen re-armed the kill attribution hold"
        );
        let mut live = Vec::new();
        for _ in 0..10 {
            phase += 20;
            live.extend(step(&mut vision, &world(w, h, phase)));
        }
        assert!(
            live.is_empty(),
            "quiet match start after the animated lobby must stay quiet: {live:?}"
        );
        assert!(
            !vision.non_gameplay,
            "non-gameplay state survived the survival HUD returning"
        );

        // First kill feed of the next match must be attributed again.
        let feed = world_feed(
            w,
            h,
            phase,
            "ALPHA/BETA/GAMMA/DELTA",
            false,
            true,
        );
        let mut recovered = Vec::new();
        for _ in 0..3 {
            recovered.extend(step(&mut vision, &feed));
        }
        assert!(
            recovered.contains(&EventKind::Knock),
            "kill attribution stayed held into the next match: {recovered:?}"
        );
    }

    #[test]
    fn vision_spectating_with_survival_hud_and_a_still_feed_row_never_latches_a_lobby() {
        // Safety for the animated-lobby release: while dead, the survival HUD
        // is still on screen (the spectated player's health bar) and a
        // spectated camera can stand still with a lingering kill-feed row.
        // That must never read as a lobby: latching one would drop the death
        // hold and attribute the spectated player's kills to the local user.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let mut vision = Vision::new();
        let at_ms = std::cell::Cell::new(0u64);
        let step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
            let now = at_ms.get() + 333;
            at_ms.set(now);
            vision
                .analyze(
                    &Frame {
                        width: w,
                        height: h,
                        rgb: bytes,
                    },
                    start + Duration::from_millis(now),
                )
                .into_iter()
                .map(|d| d.kind)
                .collect()
        };
        let mut phase = 0u32;
        for _ in 0..6 {
            phase += 20;
            assert!(step(&mut vision, &world(w, h, phase)).is_empty());
        }
        let dead = world_death(w, h, phase);
        let mut death_seen = Vec::new();
        for _ in 0..3 {
            death_seen.extend(step(&mut vision, &dead));
        }
        assert!(
            death_seen.contains(&EventKind::Death),
            "death overlay was not detected: {death_seen:?}"
        );

        // A still spectated camera with a lingering feed row (well past
        // STATIC_SCREEN_FRAMES) and the survival HUD on screen.
        let still_row = world_feed(w, h, 0, "ALPHA/BETA/GAMMA/DELTA", false, true);
        let mut suppressed = Vec::new();
        for _ in 0..12 {
            suppressed.extend(step(&mut vision, &still_row));
        }
        assert!(
            !vision.non_gameplay,
            "a still spectated frame with the survival HUD latched the lobby state"
        );
        assert!(
            vision.dead_until.is_some(),
            "the death hold was dropped during a still spectated frame"
        );
        // A white knockout banner held for ~1.7 s while the camera pans.
        let banner = world_banner(w, h, 20, "ENEMY KNOCKED OUT", [238, 242, 246], 160);
        for _ in 0..5 {
            suppressed.extend(step(&mut vision, &banner));
        }
        assert!(
            !vision.non_gameplay,
            "a white knockout banner during spectating latched the lobby state"
        );
        assert!(
            vision.dead_until.is_some(),
            "the death hold was dropped by a knockout banner during spectating"
        );
        assert!(
            !suppressed.iter().any(|k| matches!(
                k,
                EventKind::Kill | EventKind::Knock | EventKind::Headshot
            )),
            "spectator feed and banner were attributed as player kills: {suppressed:?}"
        );
    }

    #[test]
    fn vision_starts_quiet_when_launched_on_an_animated_lobby() {
        // Launching the detector while PUBG is already sitting in an animated
        // lobby must not read the moving-with-menu-text screen as an event and
        // must still attribute the first kill feed of the match.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let mut vision = Vision::new();
        let at_ms = std::cell::Cell::new(0u64);
        let step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
            let now = at_ms.get() + 333;
            at_ms.set(now);
            vision
                .analyze(
                    &Frame {
                        width: w,
                        height: h,
                        rgb: bytes,
                    },
                    start + Duration::from_millis(now),
                )
                .into_iter()
                .map(|d| d.kind)
                .collect()
        };
        let phases = [0u32, 4, 8];
        let lobbies: Vec<Vec<u8>> = phases.iter().map(|&p| animated_lobby(w, h, p)).collect();
        let mut stray = Vec::new();
        for i in 0..16 {
            stray.extend(step(&mut vision, &lobbies[i % lobbies.len()]));
        }
        assert!(
            stray.is_empty(),
            "animated lobby at launch was attributed as a match event: {stray:?}"
        );
        assert!(
            vision.non_gameplay,
            "animated lobby at launch was not recognised as non-gameplay"
        );
        let mut phase = 0u32;
        let mut live = Vec::new();
        for _ in 0..10 {
            phase += 20;
            live.extend(step(&mut vision, &world(w, h, phase)));
        }
        assert!(
            live.is_empty(),
            "quiet match start after the animated lobby must stay quiet: {live:?}"
        );
        assert!(
            !vision.non_gameplay,
            "non-gameplay state survived the survival HUD returning"
        );
        let feed = world_feed(w, h, phase, "ALPHA/BETA/GAMMA/DELTA", true, false);
        let mut found = Vec::new();
        for _ in 0..3 {
            for k in step(&mut vision, &feed) {
                if !found.contains(&k) {
                    found.push(k);
                }
            }
        }
        assert!(
            found.contains(&EventKind::Headshot) && found.contains(&EventKind::Kill),
            "first kill feed after an animated lobby at launch was missed: {found:?}"
        );
    }

    #[test]
    fn vision_suppresses_lobby_and_loading_ui_until_the_match_starts() {
        // A match ends into the lobby, the lobby animates a badge inside the
        // kill-feed ROI, then a dark loading screen shows a white tip, and a
        // tip swap animates again. None of that is a match event; the first
        // kill feed of the next match still has to be detected.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let mut vision = Vision::new();
        let at_ms = std::cell::Cell::new(0u64);
        let mut phase = 0u32;
        let step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
            let now = at_ms.get() + 333;
            at_ms.set(now);
            vision
                .analyze(
                    &Frame {
                        width: w,
                        height: h,
                        rgb: bytes,
                    },
                    start + Duration::from_millis(now),
                )
                .into_iter()
                .map(|d| d.kind)
                .collect()
        };
        for _ in 0..6 {
            phase += 20;
            assert!(step(&mut vision, &world(w, h, phase)).is_empty());
        }
        let mut stray = Vec::new();
        let menu = lobby(w, h, false);
        for _ in 0..8 {
            stray.extend(step(&mut vision, &menu));
        }
        let pulsed = lobby(w, h, true);
        for _ in 0..8 {
            stray.extend(step(&mut vision, &pulsed));
        }
        assert!(
            stray.is_empty(),
            "lobby UI was attributed as a match event: {stray:?}"
        );
        let tip = loading(w, h, "ERANGEL LOADING TIP");
        for _ in 0..8 {
            stray.extend(step(&mut vision, &tip));
        }
        let next_tip = loading(w, h, "PUBG LOADING TIP");
        for _ in 0..8 {
            stray.extend(step(&mut vision, &next_tip));
        }
        assert!(
            stray.is_empty(),
            "loading screen text was attributed as a match event: {stray:?}"
        );
        let mut live = Vec::new();
        for _ in 0..8 {
            phase += 20;
            live.extend(step(&mut vision, &world(w, h, phase)));
        }
        assert!(
            live.is_empty(),
            "quiet match start after loading must stay quiet: {live:?}"
        );
        let feed = world_feed(w, h, phase, "ALPHA/BETA/GAMMA/DELTA", true, false);
        let mut found = Vec::new();
        for _ in 0..3 {
            for k in step(&mut vision, &feed) {
                if !found.contains(&k) {
                    found.push(k);
                }
            }
        }
        assert!(
            found.contains(&EventKind::Headshot) && found.contains(&EventKind::Kill),
            "first kill feed after lobby/loading was missed: {found:?}"
        );
    }

    #[test]
    fn vision_starts_quiet_when_launched_on_a_lobby_or_loading_screen() {
        // The detector can start while PUBG is already sitting in the lobby
        // or on the dark loading screen. Seeding the background model from
        // the first real frame must keep that screen's menu/tip text from
        // reading as a Knock banner or kill-feed rows, and the first feed of
        // the match must still be detected once gameplay starts.
        let (w, h) = (1920, 1080);
        for (label, start_screen) in [
            ("lobby", lobby(w, h, false)),
            ("loading", loading(w, h, "ERANGEL LOADING TIP")),
        ] {
            let start = Instant::now();
            let mut vision = Vision::new();
            let at_ms = std::cell::Cell::new(0u64);
            let mut phase = 0u32;
            let step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
                let now = at_ms.get() + 333;
                at_ms.set(now);
                vision
                    .analyze(
                        &Frame {
                            width: w,
                            height: h,
                            rgb: bytes,
                        },
                        start + Duration::from_millis(now),
                    )
                    .into_iter()
                    .map(|d| d.kind)
                    .collect()
            };
            let mut stray = Vec::new();
            for _ in 0..8 {
                stray.extend(step(&mut vision, &start_screen));
            }
            assert!(
                stray.is_empty(),
                "{label} at launch was attributed as a match event: {stray:?}"
            );
            let mut live = Vec::new();
            for _ in 0..8 {
                phase += 20;
                live.extend(step(&mut vision, &world(w, h, phase)));
            }
            assert!(
                live.is_empty(),
                "quiet match start after {label} at launch must stay quiet: {live:?}"
            );
            let feed = world_feed(w, h, phase, "ALPHA/BETA/GAMMA/DELTA", true, false);
            let mut found = Vec::new();
            for _ in 0..3 {
                for k in step(&mut vision, &feed) {
                    if !found.contains(&k) {
                        found.push(k);
                    }
                }
            }
            assert!(
                found.contains(&EventKind::Headshot) && found.contains(&EventKind::Kill),
                "first kill feed after {label} at launch was missed: {found:?}"
            );
        }
    }

    #[test]
    fn vision_keeps_detecting_new_rows_during_a_short_still_pause() {
        // Boundary: standing still for a little over a second with a
        // kill-feed row on screen must not latch the lobby state. The next
        // fresh row is still a new event.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let mut vision = Vision::new();
        let at_ms = std::cell::Cell::new(0u64);
        let step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
            let now = at_ms.get() + 333;
            at_ms.set(now);
            vision
                .analyze(
                    &Frame {
                        width: w,
                        height: h,
                        rgb: bytes,
                    },
                    start + Duration::from_millis(now),
                )
                .into_iter()
                .map(|d| d.kind)
                .collect()
        };
        let still = world(w, h, 0);
        for _ in 0..4 {
            assert!(step(&mut vision, &still).is_empty());
        }
        let first = world_feed(w, h, 0, "ALPHA/BETA/GAMMA/DELTA", true, false);
        let mut seen = Vec::new();
        seen.extend(step(&mut vision, &first));
        assert!(
            seen.contains(&EventKind::Headshot) && seen.contains(&EventKind::Kill),
            "first feed row while still was missed: {seen:?}"
        );
        // Hold the same row well below STATIC_SCREEN_FRAMES of stillness.
        for _ in 0..4 {
            let _ = step(&mut vision, &first);
        }
        let next = world_feed_shifted(
            w,
            h,
            0,
            "OMEGA/SIGMA/THETA/DELTA/ALPHA/BETA",
            false,
            false,
        );
        let mut fresh = Vec::new();
        for _ in 0..2 {
            fresh.extend(step(&mut vision, &next));
        }
        assert!(
            fresh.contains(&EventKind::Kill),
            "a fresh kill-feed row after a short still pause was suppressed: {fresh:?}"
        );
        assert!(
            !vision.non_gameplay,
            "a still in-match frame with a changing kill feed latched the lobby state"
        );
    }

    #[test]
    fn rapid_consecutive_feed_rows_are_not_dropped_by_spacing() {
        // Two kills can land inside one 3 Hz sample interval. The 650 ms feed
        // spacing must hold back the immediate second frame, then emit the
        // still-visible second row once the spacing has elapsed. Dropping that
        // row forever because its pixels no longer change on later frames is a
        // missed Knock/Kill/Headshot in exactly the multi-kill sequence the
        // detector is meant to catch.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let at_ms = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        let step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
            let now = at_ms.get() + 333;
            at_ms.set(now);
            vision
                .analyze(
                    &Frame {
                        width: w,
                        height: h,
                        rgb: bytes,
                    },
                    start + Duration::from_millis(now),
                )
                .into_iter()
                .map(|d| d.kind)
                .collect()
        };
        for phase in 100..106 {
            assert!(
                step(&mut vision, &world(w, h, phase)).is_empty(),
                "quiet pre-feed baseline must not emit"
            );
        }
        let first = world_feed(w, h, 140, "ALPHA/BETA/GAMMA/DELTA", false, false);
        let first_events = step(&mut vision, &first);
        assert!(
            first_events.contains(&EventKind::Kill),
            "first kill-feed row was missed: {first_events:?}"
        );

        // The second row (a knock with its cyan marker) lands 333 ms later,
        // inside the 650 ms feed spacing.
        let second = world_feed_shifted(
            w,
            h,
            140,
            "OMEGA/SIGMA/THETA/PHI/CHI/PSI",
            false,
            true,
        );
        assert!(
            step(&mut vision, &second).is_empty(),
            "a row inside the 650 ms spacing must not emit immediately"
        );

        // The same row is still on screen on the following sample, now past
        // the spacing guard. It must be emitted once instead of being lost.
        let delayed = step(&mut vision, &second);
        assert!(
            delayed.contains(&EventKind::Knock),
            "rapid second feed row was dropped after the spacing cleared: {delayed:?}"
        );
        assert!(
            step(&mut vision, &second).is_empty(),
            "a pending feed row was emitted more than once"
        );
        assert!(
            !vision.non_gameplay,
            "a changing kill-feed row was latched as a menu"
        );
    }

    #[test]
    fn rapid_multi_kill_rows_are_not_merged_by_tracker_cooldown() {
        // Regression: the 650 ms feed spacing can hold a second distinct kill
        // row for one sample and emit it 666 ms after the first. A 1.4 s
        // per-kind Tracker cooldown then discarded the delayed row anyway, so
        // a double-kill / double-headshot burst was merged into one marker and
        // the second event never reached the timeline or auto-save.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        let mut tracker = Tracker::default();
        let step = |vision: &mut Vision, tracker: &mut Tracker, bytes: &[u8]| -> Vec<EventKind> {
            let ms = clock.get() + 333;
            clock.set(ms);
            let now = start + Duration::from_millis(ms);
            let mut accepted = Vec::new();
            for detection in vision.analyze(
                &Frame {
                    width: w,
                    height: h,
                    rgb: bytes,
                },
                now,
            ) {
                if tracker.push_from(now, detection.kind, detection.roi) == Push::Added {
                    accepted.push(detection.kind);
                }
            }
            accepted
        };

        for phase in 100..106 {
            assert!(
                step(&mut vision, &mut tracker, &world(w, h, phase)).is_empty(),
                "quiet pre-feed baseline must not emit"
            );
        }

        let first = world_feed(w, h, 140, "ALPHA/BETA/GAMMA/DELTA", false, false);
        assert!(
            step(&mut vision, &mut tracker, &first).contains(&EventKind::Kill),
            "first kill-feed row was not tracked"
        );

        // A second distinct kill row lands inside the 650 ms feed spacing and
        // is emitted once that spacing opens, 666 ms after the first kill.
        let second = world_feed_shifted(
            w,
            h,
            140,
            "OMEGA/SIGMA/THETA/PHI/CHI/PSI",
            false,
            false,
        );
        assert!(
            step(&mut vision, &mut tracker, &second).is_empty(),
            "second row must still be held by the 650 ms feed spacing"
        );
        let second_added = step(&mut vision, &mut tracker, &second);
        assert!(
            second_added.contains(&EventKind::Kill),
            "rapid second kill was merged by the tracker cooldown: {second_added:?}"
        );

        // Two headshot rows at the same 3 Hz cadence exercise the shorter
        // Headshot cooldown too: each gold marker carries Headshot + Kill.
        let third = world_feed_shifted(
            w,
            h,
            140,
            "KILO/LIMA/MIKE/NOVEMBER/OSCAR/PAPA",
            true,
            false,
        );
        assert!(step(&mut vision, &mut tracker, &third).is_empty());
        let third_added = step(&mut vision, &mut tracker, &third);
        assert!(
            third_added.contains(&EventKind::Headshot)
                && third_added.contains(&EventKind::Kill),
            "first rapid headshot kill was not tracked: {third_added:?}"
        );

        let fourth = world_feed_shifted(
            w,
            h,
            140,
            "QUEBEC/ROMEO/SIERRA/TANGO/UNIFORM/VICTOR",
            true,
            false,
        );
        assert!(step(&mut vision, &mut tracker, &fourth).is_empty());
        let fourth_added = step(&mut vision, &mut tracker, &fourth);
        assert!(
            fourth_added.contains(&EventKind::Headshot)
                && fourth_added.contains(&EventKind::Kill),
            "second headshot kill in the burst was merged: {fourth_added:?}"
        );
        let last_at = start + Duration::from_millis(clock.get());
        let markers = tracker.markers(last_at, 30.0);
        assert!(
            markers.iter().filter(|m| m.kind == "kill").count() == 4
                && markers.iter().filter(|m| m.kind == "headshot").count() == 2,
            "rapid multi-kill burst lost markers: {markers:?}"
        );
        assert_eq!(
            tracker.pending_due(),
            Some(last_at + POST_ROLL),
            "the post-roll did not follow the last kill in the burst"
        );
        assert!(
            !vision.non_gameplay,
            "a rapid multi-kill feed burst was latched as a menu"
        );
    }

    #[test]
    fn knock_then_finish_kill_is_not_reclassified_by_lingering_knock_marker() {
        // Regression: the feed ROI shows a stack of recent rows. After a
        // knock/headshot, that row's cyan/gold marker shifts down but remains
        // in the ROI when the next plain kill row arrives at the top. Summing
        // accents over the whole ROI attributed the old marker to the new
        // finish kill, so the finish was emitted as another Knock/Headshot
        // instead of Kill.
        let (w, h) = (1920, 1080);
        let run_case = |label: &str, marker: [u8; 3], initial_kind: EventKind| {
            let start = Instant::now();
            let clock = std::cell::Cell::new(0u64);
            let mut vision = Vision::new();
            let mut tracker = Tracker::default();
            let step =
                |vision: &mut Vision, tracker: &mut Tracker, bytes: &[u8]| -> Vec<EventKind> {
                    let ms = clock.get() + 333;
                    clock.set(ms);
                    let now = start + Duration::from_millis(ms);
                    let mut added = Vec::new();
                    for detection in vision.analyze(
                        &Frame {
                            width: w,
                            height: h,
                            rgb: bytes,
                        },
                        now,
                    ) {
                        if tracker.push_from(now, detection.kind, detection.roi) == Push::Added {
                            added.push(detection.kind);
                        }
                    }
                    added
                };

            for phase in 100..106 {
                assert!(
                    step(&mut vision, &mut tracker, &world(w, h, phase)).is_empty(),
                    "{label}: quiet pre-feed baseline must not emit"
                );
            }

            let marked = world_feed_stack(
                w,
                h,
                140,
                ("ALPHA", "BETA"),
                ("GAMMA", "DELTA"),
                ("ECHO", "FOXTROT"),
                Some(marker),
                None,
            );
            let initial = step(&mut vision, &mut tracker, &marked);
            assert!(
                initial.contains(&initial_kind),
                "{label}: initial marked row was not detected: {initial:?}"
            );

            // The marked row remains on screen and its marker is now in the
            // older second row while a plain kill row arrives at the top.
            let finished = world_feed_stack(
                w,
                h,
                140,
                ("OMEGA", "SIGMA"),
                ("ALPHA", "BETA"),
                ("GAMMA", "DELTA"),
                None,
                Some(marker),
            );
            assert!(
                step(&mut vision, &mut tracker, &finished).is_empty(),
                "{label}: next row must be held by the 650 ms feed spacing"
            );
            let finish_added = step(&mut vision, &mut tracker, &finished);
            assert!(
                finish_added.contains(&EventKind::Kill),
                "{label}: finish kill was misclassified or lost: {finish_added:?}"
            );
            assert!(
                !finish_added.contains(&initial_kind)
                    && !finish_added.contains(&EventKind::Knock)
                    && !finish_added.contains(&EventKind::Headshot),
                "{label}: lingering marker was attributed to the new row: {finish_added:?}"
            );
        };

        run_case("knock", [75, 195, 255], EventKind::Knock);
        run_case("headshot", [255, 190, 55], EventKind::Headshot);
    }

    #[test]
    fn fading_in_finish_row_does_not_reemit_stale_knock() {
        // PUBG inserts the finish-kill feed row at the top while the old
        // knocked row (with its cyan marker) shifts down. If the new row
        // fades in, it can be too faint to form the topmost text band for a
        // frame. Comparing the band at its absolute ROI row then sees the
        // shifted knock row as a brand-new row and re-emits a duplicate
        // Knock. Once the finish row is visible, the real Kill must still be
        // emitted exactly once while the stale Knock marker stays silent.
        let (w, h) = (1920, 1080);
        let s = w / CANON_W;
        let cyan = [75, 195, 255];
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        let mut tracker = Tracker::default();
        let mut step = |bytes: &[u8]| -> Vec<EventKind> {
            let ms = clock.get() + 333;
            clock.set(ms);
            let now = start + Duration::from_millis(ms);
            let mut added = Vec::new();
            for detection in vision.analyze(
                &Frame {
                    width: w,
                    height: h,
                    rgb: bytes,
                },
                now,
            ) {
                if tracker.push_from(now, detection.kind, detection.roi) == Push::Added {
                    added.push(detection.kind);
                }
            }
            added
        };

        for phase in 100..106 {
            assert!(
                step(&world(w, h, phase)).is_empty(),
                "quiet in-match baseline must not emit"
            );
        }

        let marked = world_feed_stack(
            w,
            h,
            140,
            ("ALPHA", "BETA"),
            ("GAMMA", "DELTA"),
            ("ECHO", "FOXTROT"),
            Some(cyan),
            None,
        );
        let initial = step(&marked);
        assert_eq!(
            initial,
            vec![EventKind::Knock],
            "initial knock row was not classified as one Knock"
        );
        assert!(step(&marked).is_empty(), "held knock row must not repeat");

        let finished = world_feed_stack(
            w,
            h,
            140,
            ("OMEGA", "SIGMA"),
            ("ALPHA", "BETA"),
            ("GAMMA", "DELTA"),
            None,
            Some(cyan),
        );
        let base = world(w, h, 140);
        let fade_top_row = |alpha: f32| -> Vec<u8> {
            let mut frame = finished.clone();
            // Only the new top row fades in; the shifted knock row below is
            // already opaque and carries the stale cyan marker.
            let top_end = 18 * s * w * 3;
            for i in 0..top_end {
                frame[i] = (base[i] as f32 * (1.0 - alpha) + finished[i] as f32 * alpha)
                    .round()
                    .clamp(0.0, 255.0) as u8;
            }
            frame
        };

        let faint = step(&fade_top_row(0.15));
        assert!(
            faint.is_empty(),
            "faint finish row must not re-emit the shifted knock row: {faint:?}"
        );

        let mut finish_events = Vec::new();
        for alpha in [0.35f32, 1.0] {
            finish_events.extend(step(&fade_top_row(alpha)));
        }
        assert_eq!(
            finish_events,
            vec![EventKind::Kill],
            "the finish row must emit exactly one Kill: {finish_events:?}"
        );

        let knock_markers = tracker
            .events
            .iter()
            .filter(|event| event.kind == EventKind::Knock)
            .count();
        let kill_markers = tracker
            .events
            .iter()
            .filter(|event| event.kind == EventKind::Kill)
            .count();
        assert_eq!(knock_markers, 1, "stale knock marker was duplicated");
        assert_eq!(kill_markers, 1, "finish kill marker was lost or duplicated");
        println!(
            "PUBG_FADEIN_FINISH_MEASURE {{\"faint_alpha\":0.15,\"faint_events\":{faint:?},\"finish_events\":{finish_events:?},\"knock_markers\":{knock_markers},\"kill_markers\":{kill_markers}}}"
        );
    }

    #[test]
    fn fading_killfeed_row_does_not_reemit_duplicate_events() {
        // A kill-feed row fades out over several 3 Hz samples. The fade
        // changes nearly every glyph pixel in FEED_ROI, so the raw frame
        // `changed` fraction can cross the new-row threshold and re-emit the
        // same row as another Kill after the 650 ms spacing guard opens. The
        // top-band structure did not change, only its opacity.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        let mut tracker = Tracker::default();
        let mut step = |bytes: &[u8]| -> Vec<EventKind> {
            let ms = clock.get() + 333;
            clock.set(ms);
            let now = start + Duration::from_millis(ms);
            let mut added = Vec::new();
            for detection in vision.analyze(
                &Frame {
                    width: w,
                    height: h,
                    rgb: bytes,
                },
                now,
            ) {
                if tracker.push_from(now, detection.kind, detection.roi) == Push::Added {
                    added.push(detection.kind);
                }
            }
            added
        };

        for phase in 100..106 {
            assert!(
                step(&world(w, h, phase)).is_empty(),
                "quiet in-match baseline must not emit"
            );
        }

        let base = world(w, h, 140);
        let opaque = world_feed_stack(
            w,
            h,
            140,
            ("OMEGA", "SIGMA"),
            ("ALPHA", "BETA"),
            ("GAMMA", "DELTA"),
            None,
            None,
        );
        let first = step(&opaque);
        assert_eq!(
            first
                .iter()
                .filter(|&&kind| kind == EventKind::Kill)
                .count(),
            1,
            "opaque feed row must emit one Kill: {first:?}"
        );
        assert!(
            !first.contains(&EventKind::Knock) && !first.contains(&EventKind::Headshot),
            "plain feed row was misclassified: {first:?}"
        );

        // Model PUBG's row fade-out as alpha blending against the same world.
        for tenth in 1..=5 {
            let alpha = 1.0 - tenth as f32 * 0.1;
            let faded = fade_frame(&base, &opaque, alpha);
            let added = step(&faded);
            assert!(
                added.is_empty(),
                "fading killfeed row at alpha {alpha:.1} re-emitted: {added:?}"
            );
        }

        // The new-row path must stay alive after a fade: a fresh opaque row
        // with different names still emits exactly one Kill.
        let next = world_feed_stack(
            w,
            h,
            141,
            ("QUEBEC", "ROMEO"),
            ("OMEGA", "SIGMA"),
            ("ALPHA", "BETA"),
            None,
            None,
        );
        let later = step(&next);
        assert!(
            later.contains(&EventKind::Kill),
            "a genuine new row after the fade was lost: {later:?}"
        );
        assert!(
            !later.contains(&EventKind::Knock) && !later.contains(&EventKind::Headshot),
            "the new row after the fade was misclassified: {later:?}"
        );
    }

    /// Deterministic 4:2:0 + block-quantiser stand-in for the lossy H.264/JPEG
    /// encode between the game and the detector. ffmpeg JPEG (q≈28) and 4:2:0
    /// YUV quantisation at a 640x360 capture scale churn the kill-feed glyph
    /// mask during an alpha fade — dropping some foreground cells and
    /// inventing a few noise cells — which used to read as a brand-new row.
    /// Keeping the quantiser inline lets this unit regression run without an
    /// external encoder.
    fn quantise_like_420(frame: &[u8], w: usize, h: usize, qy: i32, qc: i32) -> Vec<u8> {
        let mut y = vec![0i32; w * h];
        let mut cb = vec![0i32; w * h];
        let mut cr = vec![0i32; w * h];
        for i in 0..w * h {
            let r = frame[i * 3] as i32;
            let g = frame[i * 3 + 1] as i32;
            let b = frame[i * 3 + 2] as i32;
            y[i] = ((77 * r + 150 * g + 29 * b) >> 8).clamp(0, 255);
            cb[i] = ((-43 * r - 85 * g + 128 * b) >> 8) + 128;
            cr[i] = ((128 * r - 107 * g - 21 * b) >> 8) + 128;
        }
        // Round symmetrically around the mid-grey origin so quantising
        // chroma does not bias it toward neutral.
        let quant = |v: i32, q: i32| -> i32 {
            let d = v - 128;
            let step = if d >= 0 { (d + q / 2) / q } else { -((-d + q / 2) / q) };
            (128 + step * q).clamp(0, 255)
        };
        let mut out = vec![0u8; w * h * 3];
        for by in (0..h).step_by(8) {
            for bx in (0..w).step_by(8) {
                let (mut cb_sum, mut cr_sum) = (0i32, 0i32);
                for yy in by..(by + 8).min(h) {
                    for xx in bx..(bx + 8).min(w) {
                        cb_sum += cb[yy * w + xx];
                        cr_sum += cr[yy * w + xx];
                    }
                }
                let n = (((by + 8).min(h) - by) * ((bx + 8).min(w) - bx)) as i32;
                let cb_avg = quant(cb_sum / n, qc);
                let cr_avg = quant(cr_sum / n, qc);
                for yy in by..(by + 8).min(h) {
                    for xx in bx..(bx + 8).min(w) {
                        let i = yy * w + xx;
                        let yq = quant(y[i], qy);
                        let r = yq + (((cr_avg - 128) * 359) >> 8);
                        let g = yq - (((cb_avg - 128) * 88 + (cr_avg - 128) * 183) >> 8);
                        let b = yq + (((cb_avg - 128) * 454) >> 8);
                        out[i * 3] = r.clamp(0, 255) as u8;
                        out[i * 3 + 1] = g.clamp(0, 255) as u8;
                        out[i * 3 + 2] = b.clamp(0, 255) as u8;
                    }
                }
            }
        }
        out
    }

    /// Bilinear resample of a `gw x gh` window frame into the `rect` (x, y, w, h)
    /// of an `out_w x out_h` capture frame, modelling a 21:9 ultrawide window
    /// rendered inside a 16:9 capture with letterbox / pillarbox bars.
    fn resample_into_rect(
        game: &[u8],
        gw: usize,
        gh: usize,
        out_w: usize,
        out_h: usize,
        rect: (usize, usize, usize, usize),
    ) -> Vec<u8> {
        let mut out = vec![0u8; out_w * out_h * 3];
        let (rx, ry, rw, rh) = rect;
        for y in 0..rh {
            for x in 0..rw {
                let gx = (x as f32 + 0.5) * gw as f32 / rw as f32 - 0.5;
                let gy = (y as f32 + 0.5) * gh as f32 / rh as f32 - 0.5;
                let x0 = gx.floor().max(0.0) as usize;
                let y0 = gy.floor().max(0.0) as usize;
                let x1 = (x0 + 1).min(gw - 1);
                let y1 = (y0 + 1).min(gh - 1);
                let fx = (gx - gx.floor()).clamp(0.0, 1.0);
                let fy = (gy - gy.floor()).clamp(0.0, 1.0);
                let oi = ((ry + y) * out_w + rx + x) * 3;
                for c in 0..3 {
                    let p00 = game[(y0 * gw + x0) * 3 + c] as f32;
                    let p10 = game[(y0 * gw + x1) * 3 + c] as f32;
                    let p01 = game[(y1 * gw + x0) * 3 + c] as f32;
                    let p11 = game[(y1 * gw + x1) * 3 + c] as f32;
                    let top = p00 * (1.0 - fx) + p10 * fx;
                    let bot = p01 * (1.0 - fx) + p11 * fx;
                    out[oi + c] = (top * (1.0 - fy) + bot * fy).round() as u8;
                }
            }
        }
        out
    }

    #[test]
    fn compressed_letterboxed_ultrawide_fade_does_not_reemit_feed_row() {
        // Real captures sit behind a lossy H.264/JPEG encoder, and a 21:9
        // ultrawide window fitted into a 16:9 capture lands on non-integer
        // bounds. As the kill-feed row fades, the codec drops its dimmest
        // glyph rows and invents a little noise, so both the band's top edge
        // and its bit-exact glyph mask move. The row used to be read as a
        // brand-new row and the same Kill was emitted again once the 650 ms
        // spacing guard opened. Model the capture pipeline deterministically
        // (4:2:0 quantisation + letterbox/pillarbox resample, no external
        // encoder) and require exactly one Kill per row with a quiet fade.
        const FW: usize = 640;
        const FH: usize = 360;

        let moving = |phase: u32| -> Vec<u8> {
            let mut out = vec![0u8; FW * FH * 3];
            for y in 0..FH {
                for x in 0..FW {
                    let i = (y * FW + x) * 3;
                    let gx = (x / 2) as u32;
                    let gy = (y / 2) as u32;
                    let wave = ((gx / 3 + gy / 5 + phase) % 40) as u8;
                    out[i] = 22 + wave;
                    out[i + 1] = 28 + wave;
                    out[i + 2] = 38 + wave;
                }
            }
            draw_alive_hud(&mut out, FW);
            out
        };

        // (label, window size, HUD qx, content in 320x180 canonical, content
        // rect in the 640x360 capture). The 21:9 window is both width-fitted
        // (letterbox bars top/bottom) and placed on a mixed non-integer
        // letterbox/pillarbox rect; the 4:3 window is pillarboxed.
        let cases: [(&str, (u32, u32), f32, (i32, i32, i32, i32), (usize, usize, usize, usize)); 3] = [
            (
                "21:9-letterbox-fit",
                (3440, 1440),
                0.75,
                (0, 23, 320, 134),
                (0, 46, 640, 268),
            ),
            (
                "21:9-letterbox-mixed",
                (3440, 1440),
                0.75,
                (17, 30, 286, 120),
                (33, 60, 573, 240),
            ),
            (
                "4:3-pillarbox",
                (1920, 1440),
                1.0,
                (40, 0, 240, 180),
                (80, 0, 480, 360),
            ),
        ];

        let mut failures: Vec<String> = Vec::new();
        for (label, (window_w, window_h), qx, (cx, cy, cw, ch), rect) in cases {
            let content = ContentMap {
                x: cx,
                y: cy,
                w: cw,
                h: ch,
                rotation: 0,
                flipped: false,
            };
            let render = |phase: u32, feed: Option<(&[u8], f32)>| -> Vec<u8> {
                let base = moving(phase);
                let game = match feed {
                    Some((overlay, alpha)) => fade_frame(&base, overlay, alpha),
                    None => base,
                };
                resample_into_rect(&game, FW, FH, FW, FH, rect)
            };

            let kill = ui_feed(FW, FH, qx, 1.0, false, false);
            let headshot = ui_feed(FW, FH, qx, 1.0, true, false);

            let mut frames: Vec<Vec<u8>> = Vec::new();
            for phase in 100..106 {
                frames.push(render(phase, None));
            }
            let mut phase = 106u32;
            frames.push(render(phase, Some((&kill, 1.0))));
            for step in 1..=10 {
                phase += 1;
                frames.push(render(phase, Some((&kill, 1.0 - step as f32 * 0.07))));
            }
            for _ in 0..4 {
                phase += 1;
                frames.push(render(phase, None));
            }
            phase += 1;
            frames.push(render(phase, Some((&headshot, 1.0))));

            // Model the encoder: 4:2:0 chroma subsampling plus luma/chroma
            // quantisation at a strength matching the ffmpeg JPEG q=28 and
            // low-bitrate H.264 measurements.
            let frames: Vec<Vec<u8>> = frames
                .iter()
                .map(|frame| quantise_like_420(frame, FW, FH, 16, 8))
                .collect();

            let start = Instant::now();
            let mut vision = Vision::with_content(Some(content));
            vision.set_window_size(window_w, window_h);
            let mut tracker = Tracker::default();
            let mut emitted: Vec<(usize, Vec<EventKind>)> = Vec::new();
            let mut clock = 0u64;
            for (idx, frame) in frames.iter().enumerate() {
                clock += 333;
                let now = start + Duration::from_millis(clock);
                let mut added = Vec::new();
                for detection in vision.analyze(
                    &Frame {
                        width: FW,
                        height: FH,
                        rgb: frame,
                    },
                    now,
                ) {
                    if tracker.push_from(now, detection.kind, detection.roi) == Push::Added {
                        added.push(detection.kind);
                    }
                }
                if !added.is_empty() {
                    emitted.push((idx, added));
                }
            }

            let summary: Vec<String> = emitted
                .iter()
                .map(|(idx, kinds)| format!("{idx}:{kinds:?}"))
                .collect();
            let flat: Vec<EventKind> =
                emitted.iter().flat_map(|(_, kinds)| kinds.iter().copied()).collect();
            let kills = flat.iter().filter(|&&k| k == EventKind::Kill).count();
            let headshots = flat.iter().filter(|&&k| k == EventKind::Headshot).count();
            let knocks = flat.iter().filter(|&&k| k == EventKind::Knock).count();
            println!(
                "PUBG_COMPRESSED_FADE_MEASURE {{\"case\":\"{label}\",\"frames\":{},\"emitted\":{summary:?},\"kills\":{kills},\"headshots\":{headshots},\"knocks\":{knocks}}}",
                frames.len()
            );

            // Frame 6 is the opaque Kill row, frames 7-16 its alpha fade
            // (1.00 -> 0.30), frames 17-20 quiet, frame 21 the Headshot row.
            let kill_frames: Vec<usize> = emitted
                .iter()
                .filter(|(_, kinds)| kinds.contains(&EventKind::Kill))
                .map(|(idx, _)| *idx)
                .collect();
            if kill_frames != vec![6, 21] || kills != 2 {
                failures.push(format!(
                    "{label}: expected one Kill on frames [6, 21], emitted {summary:?}"
                ));
            }
            if headshots != 1 || knocks != 0 {
                failures.push(format!(
                    "{label}: expected 1 Headshot and 0 Knock, got headshots={headshots} knocks={knocks}: {summary:?}"
                ));
            }
        }
        assert!(
            failures.is_empty(),
            "compressed ultrawide fade re-emitted or misclassified feed rows: {}",
            failures.join("; ")
        );
    }

    #[test]
    fn bright_snow_background_does_not_mask_single_feed_or_kill_banner() {
        // Regression: on a sunlit Vikendi snowfield or bright sky the world
        // behind the HUD already exceeds the absolute foreground luminance
        // floor. Treating that connected bright scene as a HUD glyph inflated
        // `fg`/`solid` and rejected both a single-row kill feed and a red kill
        // banner before they could be classified.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let detect = |event: &[u8]| -> Vec<EventKind> {
            let clock = std::cell::Cell::new(0u64);
            let mut vision = Vision::new();
            for phase in 100..106 {
                let quiet = sample_vision(
                    &mut vision,
                    &clock,
                    start,
                    w,
                    h,
                    &bright_world(w, h, phase),
                );
                assert!(
                    quiet.is_empty(),
                    "quiet bright background emitted a false event: {quiet:?}"
                );
            }
            let mut events = Vec::new();
            for _ in 0..3 {
                events.extend(sample_vision(&mut vision, &clock, start, w, h, event));
            }
            events
        };

        let feed_events = detect(&bright_single_feed(w, h, 140, true));
        let banner_events = detect(&bright_kill_banner(w, h, 140));
        let feed_ok =
            feed_events.contains(&EventKind::Headshot) && feed_events.contains(&EventKind::Kill);
        let banner_ok =
            banner_events.contains(&EventKind::Kill) && !banner_events.contains(&EventKind::Death);
        assert!(
            feed_ok && banner_ok,
            "bright snow/sky background masked HUD events: feed={feed_events:?}, banner={banner_events:?}"
        );
    }

    /// Draw a deterministic translucent grey smoke puff in canonical HUD
    /// coordinates. A cloud is a broad region of light grey pixels: it can
    /// satisfy the brightness/edge/span tests for white HUD text even though
    /// it has no glyph strokes.
    fn draw_smoke_cloud(
        frame: &mut [u8],
        w: usize,
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
        alpha: f32,
    ) {
        let s = (w / CANON_W).max(1);
        let h = frame.len() / (w * 3);
        for y in 0..h {
            let v = (y as f32 + 0.5) / s as f32;
            for x in 0..w {
                let u = (x as f32 + 0.5) / s as f32;
                let dx = (u - cx) / rx;
                let dy = (v - cy) / ry;
                if dx * dx + dy * dy > 1.0 {
                    continue;
                }
                let noise = (((x * 13 + y * 29) % 19) as i16 - 9) as f32;
                let grey = 205.0 + noise * 0.5;
                let i = (y * w + x) * 3;
                for c in 0..3 {
                    frame[i + c] = (frame[i + c] as f32 * (1.0 - alpha) + grey * alpha)
                        .round()
                        .clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    #[test]
    fn smoke_clouds_do_not_emit_hud_banners() {
        let (w, h) = (1920, 1080);
        let start = Instant::now();

        let centre_smoke = {
            let clock = std::cell::Cell::new(0u64);
            let mut vision = Vision::new();
            for phase in 100..106 {
                let frame = world(w, h, phase);
                assert!(sample_vision(&mut vision, &clock, start, w, h, &frame).is_empty());
            }
            assert!(vision.frames >= 2, "quiet baseline was not learned");
            let mut frame = world(w, h, 140);
            draw_smoke_cloud(&mut frame, w, 160.0, 78.0, 55.0, 13.0, 0.85);
            let mut events = Vec::new();
            for _ in 0..3 {
                events.extend(sample_vision(&mut vision, &clock, start, w, h, &frame));
            }
            assert!(
                !vision.non_gameplay,
                "centre smoke was latched as a lobby/loading screen"
            );
            events
        };

        let feed_smoke = {
            let clock = std::cell::Cell::new(0u64);
            let mut vision = Vision::new();
            for phase in 100..106 {
                let frame = world(w, h, phase);
                assert!(sample_vision(&mut vision, &clock, start, w, h, &frame).is_empty());
            }
            assert!(vision.frames >= 2, "quiet baseline was not learned");
            let mut frame = world(w, h, 140);
            draw_smoke_cloud(&mut frame, w, 240.0, 24.0, 20.0, 12.0, 0.85);
            let mut events = Vec::new();
            for _ in 0..3 {
                events.extend(sample_vision(&mut vision, &clock, start, w, h, &frame));
            }
            assert!(
                !vision.non_gameplay,
                "kill-feed smoke was latched as a lobby/loading screen"
            );
            events
        };

        assert!(
            centre_smoke.is_empty() && feed_smoke.is_empty(),
            "smoke clouds emitted false HUD banners: centre={centre_smoke:?}, feed={feed_smoke:?}"
        );

        // The solidity gate must not suppress genuine white kill/knock HUD.
        let mut banner_vision = Vision::new();
        let banner_clock = std::cell::Cell::new(0u64);
        for phase in 100..104 {
            let frame = world(w, h, phase);
            assert!(sample_vision(&mut banner_vision, &banner_clock, start, w, h, &frame).is_empty());
        }
        let banner = world_banner(w, h, 140, "ENEMY KNOCKED OUT", [238, 242, 246], 160);
        let mut banner_events = Vec::new();
        for _ in 0..3 {
            banner_events.extend(sample_vision(
                &mut banner_vision,
                &banner_clock,
                start,
                w,
                h,
                &banner,
            ));
        }
        assert!(
            banner_events.contains(&EventKind::Knock),
            "a real white knock banner was suppressed: {banner_events:?}"
        );

        let mut feed_vision = Vision::new();
        let feed_clock = std::cell::Cell::new(0u64);
        for phase in 100..104 {
            let frame = world(w, h, phase);
            assert!(sample_vision(&mut feed_vision, &feed_clock, start, w, h, &frame).is_empty());
        }
        let feed = world_feed(w, h, 140, "ALPHA/BETA/GAMMA/DELTA", true, false);
        let mut feed_events = Vec::new();
        for _ in 0..3 {
            feed_events.extend(sample_vision(
                &mut feed_vision,
                &feed_clock,
                start,
                w,
                h,
                &feed,
            ));
        }
        assert!(
            feed_events.contains(&EventKind::Headshot)
                && feed_events.contains(&EventKind::Kill),
            "a real kill-feed row was suppressed: {feed_events:?}"
        );
    }

    #[test]
    fn dim_night_killfeed_is_detected_without_quiet_false_positives() {
        // On night maps the kill-feed glyphs can be rendered at low luma
        // (around 140) over the dark feed pill, below the fixed foreground
        // floor calibrated for bright daytime HUD text. Those rows must still
        // enter the feed candidate, while an empty dark moving scene stays
        // quiet and a bright headshot accent still yields Headshot+Kill.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        for phase in 100..106 {
            let frame = night_world(w, h, phase);
            assert!(
                sample_vision(&mut vision, &clock, start, w, h, &frame).is_empty(),
                "quiet night scene emitted HUD events"
            );
        }
        assert!(!vision.non_gameplay, "quiet night scene was latched as a menu");

        let feed = night_feed(w, h, 140, [140, 140, 140], true);
        let mut found = Vec::new();
        for _ in 0..3 {
            found.extend(sample_vision(
                &mut vision,
                &clock,
                start,
                w,
                h,
                &feed,
            ));
        }
        assert!(
            found.contains(&EventKind::Headshot) && found.contains(&EventKind::Kill),
            "dim night kill-feed row was missed: {found:?}"
        );
        assert!(!vision.non_gameplay, "night kill-feed row latched as a menu");
    }

    /// PUBG scales HUD elements with the window height (UE4 ShortestSide
    /// DPI): a 21:9 window keeps the 16:9 text height but squeezes the
    /// horizontal HUD extent, while a 4:3 window widens it, all in the
    /// 320x180 window-fraction canonical grid. A smaller in-game HUD scale
    /// shrinks both axes. `qx`/`qy` are those canonical per-axis scales; each
    /// widget stays anchored to the same screen point (centre banners at the
    /// centre, the kill feed at the top-right) so changing the scale resizes
    /// it instead of drifting it out of the ROI.
    fn ui_rect(
        f: &mut [u8],
        fw: usize,
        fh: usize,
        x0: f32,
        y0: f32,
        x1: f32,
        y1: f32,
        c: [u8; 3],
    ) {
        let sx = fw as f32 / CANON_W as f32;
        let sy = fh as f32 / CANON_H as f32;
        let px0 = (x0 * sx).round().max(0.0) as usize;
        let py0 = (y0 * sy).round().max(0.0) as usize;
        let px1 = (x1 * sx).round().max(0.0) as usize;
        let py1 = (y1 * sy).round().max(0.0) as usize;
        if px1 <= px0 || py1 <= py0 || px0 >= fw || py0 >= fh {
            return;
        }
        fill(
            f,
            fw,
            px0,
            py0,
            (px1 - px0).min(fw - px0),
            (py1 - py0).min(fh - py0),
            c,
        );
    }

    fn ui_text(
        f: &mut [u8],
        fw: usize,
        fh: usize,
        x: f32,
        y: f32,
        qx: f32,
        qy: f32,
        value: &str,
        c: [u8; 3],
    ) {
        let mut cx = x;
        for ch in value.chars() {
            for (gy, row) in glyph(ch).iter().enumerate() {
                for gx in 0..5 {
                    if row[gx] != 0 {
                        ui_rect(
                            f,
                            fw,
                            fh,
                            cx + gx as f32 * qx,
                            y + gy as f32 * qy,
                            cx + (gx + 1) as f32 * qx,
                            y + (gy + 1) as f32 * qy,
                            c,
                        );
                    }
                }
            }
            cx += 6.0 * qx;
        }
    }

    fn ui_feed(fw: usize, fh: usize, qx: f32, qy: f32, headshot: bool, knock: bool) -> Vec<u8> {
        let mut f = scene(fw, fh);
        // Top-right anchored: the right margin scales, the widget grows left.
        let right = 320.0 - 4.0 * qx;
        let pill_x = right - 108.0 * qx;
        let top = 4.0 * qy;
        ui_rect(
            &mut f,
            fw,
            fh,
            pill_x,
            top,
            right,
            top + 42.0 * qy,
            [8, 12, 18],
        );
        ui_text(
            &mut f,
            fw,
            fh,
            pill_x + 8.0 * qx,
            top + 5.0 * qy,
            qx,
            qy,
            "ALPHA",
            [245, 245, 245],
        );
        ui_text(
            &mut f,
            fw,
            fh,
            pill_x + 60.0 * qx,
            top + 5.0 * qy,
            qx,
            qy,
            "BETA",
            [245, 245, 245],
        );
        if headshot {
            ui_rect(
                &mut f,
                fw,
                fh,
                pill_x + 44.0 * qx,
                top + 4.0 * qy,
                pill_x + 49.0 * qx,
                top + 12.0 * qy,
                [255, 190, 55],
            );
        } else if knock {
            ui_rect(
                &mut f,
                fw,
                fh,
                pill_x + 44.0 * qx,
                top + 4.0 * qy,
                pill_x + 49.0 * qx,
                top + 12.0 * qy,
                [75, 195, 255],
            );
        }
        ui_text(
            &mut f,
            fw,
            fh,
            pill_x + 14.0 * qx,
            top + 19.0 * qy,
            qx,
            qy,
            "GAMMA",
            [245, 245, 245],
        );
        ui_text(
            &mut f,
            fw,
            fh,
            pill_x + 68.0 * qx,
            top + 19.0 * qy,
            qx,
            qy,
            "DELTA",
            [245, 245, 245],
        );
        f
    }

    fn ui_banner(
        fw: usize,
        fh: usize,
        qx: f32,
        qy: f32,
        value: &str,
        color: [u8; 3],
        box_w: f32,
    ) -> Vec<u8> {
        let mut f = scene(fw, fh);
        let tw = value.chars().count() as f32 * 6.0 * qx;
        let x = (320.0 - tw) / 2.0;
        let bw = box_w * qx;
        let cy = 83.0;
        ui_rect(
            &mut f,
            fw,
            fh,
            (320.0 - bw) / 2.0,
            cy - 17.0 * qy,
            (320.0 + bw) / 2.0,
            cy + 17.0 * qy,
            [7, 10, 14],
        );
        ui_text(&mut f, fw, fh, x, 75.5 - 3.5 * qy, qx, qy, value, color);
        f
    }

    fn ui_chicken(fw: usize, fh: usize, qx: f32, qy: f32) -> Vec<u8> {
        ui_chicken_colored(fw, fh, qx, qy, [255, 196, 62], [255, 205, 72])
    }

    fn ui_chicken_colored(
        fw: usize,
        fh: usize,
        qx: f32,
        qy: f32,
        bar: [u8; 3],
        color: [u8; 3],
    ) -> Vec<u8> {
        let mut f = scene(fw, fh);
        let msg = "WINNER WINNER CHICKEN DINNER!";
        let tw = msg.chars().count() as f32 * 6.0 * qx;
        let x = (320.0 - tw) / 2.0;
        let bw = 192.0 * qx;
        let cy = 82.0;
        let top = cy - 20.0 * qy;
        let bottom = cy + 20.0 * qy;
        ui_rect(
            &mut f,
            fw,
            fh,
            (320.0 - bw) / 2.0,
            top,
            (320.0 + bw) / 2.0,
            bottom,
            [20, 16, 8],
        );
        ui_rect(
            &mut f,
            fw,
            fh,
            (320.0 - bw) / 2.0,
            top,
            (320.0 + bw) / 2.0,
            top + 2.0 * qy,
            bar,
        );
        ui_rect(
            &mut f,
            fw,
            fh,
            (320.0 - bw) / 2.0,
            bottom - 2.0 * qy,
            (320.0 + bw) / 2.0,
            bottom,
            bar,
        );
        ui_text(&mut f, fw, fh, x, 80.5 - 3.5 * qy, qx, qy, msg, color);
        f
    }

    fn ui_death(fw: usize, fh: usize, qx: f32, qy: f32) -> Vec<u8> {
        ui_death_colored(fw, fh, qx, qy, [235, 70, 62])
    }

    fn ui_death_colored(
        fw: usize,
        fh: usize,
        qx: f32,
        qy: f32,
        color: [u8; 3],
    ) -> Vec<u8> {
        let mut f = scene(fw, fh);
        for i in (0..f.len()).step_by(3) {
            f[i] /= 4;
            f[i + 1] /= 4;
            f[i + 2] /= 4;
        }
        let msg = "YOU ARE DEAD";
        let tw = msg.chars().count() as f32 * 6.0 * qx;
        ui_text(
            &mut f,
            fw,
            fh,
            (320.0 - tw) / 2.0,
            79.5 - 3.5 * qy,
            qx,
            qy,
            msg,
            color,
        );
        f
    }

    fn analyze_window_frame(
        window: (u32, u32),
        fw: usize,
        fh: usize,
        warm: &[Vec<u8>],
        event: Option<&[u8]>,
    ) -> Vec<EventKind> {
        let mut vision = Vision::new();
        vision.set_window_size(window.0, window.1);
        let now = Instant::now();
        for f in warm {
            let _ = vision.analyze(
                &Frame {
                    width: fw,
                    height: fh,
                    rgb: f,
                },
                now,
            );
        }
        let Some(bytes) = event else {
            let quiet = scene(fw, fh);
            return vision
                .analyze(
                    &Frame {
                        width: fw,
                        height: fh,
                        rgb: &quiet,
                    },
                    now,
                )
                .into_iter()
                .map(|d| d.kind)
                .collect();
        };
        let mut found = Vec::new();
        for _ in 0..3 {
            for d in vision.analyze(
                &Frame {
                    width: fw,
                    height: fh,
                    rgb: bytes,
                },
                now,
            ) {
                if !found.contains(&d.kind) {
                    found.push(d.kind);
                }
            }
        }
        found
    }

    #[test]
    fn vision_detects_ultrawide_and_4k_hud_events_with_the_captured_window_size() {
        // Production frames reach the detector at 640x360 after the capture
        // scale, so only the source window size tells a 21:9 HUD apart from
        // 16:9. The HUD is drawn the way PUBG lays it out for each window.
        let cases: [(u32, u32, usize, usize); 6] = [
            (1920, 1080, 640, 360),
            (2560, 1440, 640, 360),
            (3840, 2160, 640, 360),
            (2560, 1080, 640, 360),
            (3440, 1440, 640, 360),
            (2560, 1080, 2560, 1080),
        ];
        for (ww, wh, fw, fh) in cases {
            let q = hud_squeeze_for_size(ww, wh);
            let warm: Vec<Vec<u8>> = (0..4).map(|_| scene(fw, fh)).collect();
            let tag = format!("{ww}x{wh}@{fw}x{fh}");
            let kill = ui_banner(fw, fh, q, 1.0, "YOU KILLED ENEMY", [240, 72, 62], 150.0);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&kill)).contains(&EventKind::Kill),
                "{tag} kill banner missed"
            );
            let knock = ui_banner(fw, fh, q, 1.0, "ENEMY KNOCKED OUT", [238, 242, 246], 160.0);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&knock)).contains(&EventKind::Knock),
                "{tag} knock banner missed"
            );
            let hs = ui_feed(fw, fh, q, 1.0, true, false);
            let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&hs));
            assert!(
                got.contains(&EventKind::Headshot) && got.contains(&EventKind::Kill),
                "{tag} headshot feed missed: {got:?}"
            );
            let kn = ui_feed(fw, fh, q, 1.0, false, true);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&kn)).contains(&EventKind::Knock),
                "{tag} knock feed missed"
            );
            let win = ui_chicken(fw, fh, q, 1.0);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&win)).contains(&EventKind::ChickenDinner),
                "{tag} chicken dinner missed"
            );
            let dead = ui_death(fw, fh, q, 1.0);
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, Some(&dead)).contains(&EventKind::Death),
                "{tag} death overlay missed"
            );
            assert!(
                analyze_window_frame((ww, wh), fw, fh, &warm, None).is_empty(),
                "{tag} quiet scene must stay quiet"
            );
        }
    }

    #[test]
    fn vision_window_resize_reseats_features_without_clearing_death_hold() {
        let content = plain_content(0, 0, 320, 180);
        let warm = with_window_background(320, 180, content);
        let mut vision = Vision::with_content(Some(content));
        vision.set_window_size(1920, 1080);
        assert_eq!(vision.reseat_warmup, 0, "initial geometry must not warm up");
        let now = Instant::now();
        for _ in 0..3 {
            let _ = vision.analyze(
                &Frame {
                    width: 320,
                    height: 180,
                    rgb: &warm,
                },
                now,
            );
        }
        let hold = now + DEATH_KILL_HOLD;
        vision.dead_until = Some(hold);
        // 16:9 and 4:3 both clamp to a 1.0 squeeze, but the HUD is stretched
        // by the aspect change and its quiet model must still be re-learned.
        vision.set_window_size(1024, 768);
        assert_eq!(vision.reseat_warmup, RESEAT_WARMUP_FRAMES);
        assert_eq!(vision.dead_until, Some(hold));
        assert_eq!(vision.hud_squeeze, 1.0);
    }

    #[test]
    fn vision_reseat_keeps_in_flight_state_and_detects_new_events() {
        let full = plain_content(0, 0, 320, 180);
        let moved = plain_content(40, 45, 240, 135);
        let neutral_full = with_window_background(320, 180, full);
        let event_full = with_window_killfeed(320, 180, full, true);
        let neutral_moved = with_window_background(320, 180, moved);
        let event_moved = with_window_killfeed(320, 180, moved, true);
        fn frame(bytes: &[u8]) -> Frame<'_> {
            Frame {
                width: 320,
                height: 180,
                rgb: bytes,
            }
        }
        let mut clock = Instant::now();
        let mut step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
            clock += Duration::from_millis(700);
            vision
                .analyze(&frame(bytes), clock)
                .into_iter()
                .map(|d| d.kind)
                .collect()
        };
        let mut vision = Vision::with_content(Some(full));
        for _ in 0..2 {
            assert!(step(&mut vision, &neutral_full).is_empty());
        }
        let first = step(&mut vision, &event_full);
        assert!(
            first.contains(&EventKind::Headshot) && first.contains(&EventKind::Kill),
            "precondition: kill feed was not detected before the geometry change: {first:?}"
        );
        // The window moves while the feed is still on screen: re-anchoring the
        // ROI must not emit the same feed again.
        vision.reseat_content(Some(moved));
        let mut repeated = Vec::new();
        for _ in 0..5 {
            repeated.extend(step(&mut vision, &event_moved));
        }
        assert!(
            repeated.is_empty(),
            "in-flight feed was re-emitted after the ROI re-seat: {repeated:?}"
        );
        // The feed clears; a fresh feed after the move must still be detected.
        for _ in 0..4 {
            let _ = step(&mut vision, &neutral_moved);
        }
        let mut fresh = Vec::new();
        for _ in 0..3 {
            fresh.extend(step(&mut vision, &event_moved));
        }
        assert!(
            fresh.contains(&EventKind::Headshot) && fresh.contains(&EventKind::Kill),
            "fresh feed after the ROI re-seat was missed: {fresh:?}"
        );
    }

    /// Ground-truth accuracy (14 event cases across 1080p/1440p + quiet
    /// scenes) and the per-frame CPU cost of `Vision::analyze`. Run with:
    /// `cargo test --release measure_accuracy_and_cpu -- --ignored --nocapture`
    #[test]
    #[ignore = "benchmark: prints accuracy and CPU measurements as JSON"]
    fn measure_accuracy_and_cpu() {
        for (w, h) in [(1920, 1080), (2560, 1440)] {
            let warm: Vec<Vec<u8>> = (0..4).map(|_| scene(w, h)).collect();
            let cases: Vec<(&str, Vec<u8>)> = vec![
                ("kill", with_banner(w, h, "YOU KILLED ENEMY", [240, 72, 62], 150)),
                ("knock", with_banner(w, h, "ENEMY KNOCKED OUT", [238, 242, 246], 160)),
                ("headshot", with_killfeed(w, h, true, false)),
                ("kill", with_killfeed(w, h, false, false)),
                ("knock", with_killfeed(w, h, false, true)),
                ("chicken_dinner", chicken(w, h)),
                ("death", death(w, h)),
            ];
            let mut hits = 0usize;
            let mut seen_cases = Vec::new();
            for (expected, bytes) in &cases {
                let found = analyze_once(w, h, &warm, Some(bytes));
                let hit = found.iter().any(|k| k.as_str() == *expected);
                hits += hit as usize;
                seen_cases.push(serde_json::json!({
                    "expected": expected,
                    "seen": found.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
                    "hit": hit,
                }));
            }
            // False positives: 60 quiet frames with different synthetic world
            // noise after two warm-up frames.
            let mut stray = 0usize;
            let mut vision = Vision::new();
            let now = Instant::now();
            for f in warm.iter().take(2) {
                let _ = vision.analyze(&Frame { width: w, height: h, rgb: f }, now);
            }
            for i in 2..62u16 {
                let frame = world(w, h, u32::from(i) * 20);
                if !vision
                    .analyze(&Frame { width: w, height: h, rgb: &frame }, now)
                    .is_empty()
                {
                    stray += 1;
                }
            }
            // CPU: 240 analyses of a prebuilt frame, timed without fixture
            // generation. 3 Hz production sampling = 30 analyses per second.
            let sample = with_banner(w, h, "YOU KILLED ENEMY", [240, 72, 62], 150);
            let mut vision = Vision::new();
            for f in &warm {
                let _ = vision.analyze(&Frame { width: w, height: h, rgb: f }, now);
            }
            let mut times = Vec::with_capacity(240);
            for _ in 0..240 {
                let start = Instant::now();
                let _ = vision.analyze(
                    &Frame { width: w, height: h, rgb: &sample },
                    now,
                );
                times.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            times.sort_by(|a, b| a.total_cmp(b));
            let avg = times.iter().sum::<f64>() / times.len() as f64;
            let p95 = times[(times.len() * 95 / 100).min(times.len() - 1)];
            let max = *times.last().unwrap();
            println!(
                "PUBG_MEASURE {}",
                serde_json::json!({
                    "resolution": format!("{w}x{h}"),
                    "cases": cases.len(),
                    "detected": hits,
                    "accuracy": hits as f64 / cases.len() as f64,
                    "detail": seen_cases,
                    "quiet_frames": 60,
                    "false_positives": stray,
                    "analyze_ms_avg": avg,
                    "analyze_ms_p95": p95,
                    "analyze_ms_max": max,
                    "cpu_percent_at_3hz_one_core": avg * 3.0 / 10.0,
                })
            );
        }
    }

    #[test]
    fn tracker_coalesces_and_saves_three_seconds_after_the_burst() {
        let mut t = Tracker::default();
        let start = Instant::now();
        assert_eq!(t.push(start, EventKind::Kill), Push::Added);
        assert_eq!(t.push(start + Duration::from_millis(500), EventKind::Kill), Push::Duplicate);
        assert_eq!(t.push(start + Duration::from_secs(1), EventKind::Headshot), Push::Added);
        // The burst keeps a full 3 s of post-roll after its latest event.
        assert_eq!(t.pending_due(), Some(start + Duration::from_secs(4)));
        assert_eq!(t.push(start + Duration::from_secs(4), EventKind::Knock), Push::Added);
        assert_eq!(t.pending_due(), Some(start + Duration::from_secs(7)));
        assert!(!t.take_due(start + Duration::from_secs(6)));
        assert!(t.take_due(start + Duration::from_secs(7)));
        let m = t.markers(start + Duration::from_secs(7), 30.0);
        assert_eq!(m.len(), 3);
        assert!(m.iter().any(|e| e.kind == "kill"));
        assert!(m.iter().any(|e| e.kind == "headshot"));
        assert!(m.iter().any(|e| e.kind == "knock"));
        // A save still records a marker arriving inside the cooldown, and
        // now keeps it queued for the cooldown boundary instead of dropping
        // the next auto-save forever.
        assert_eq!(
            t.push(start + Duration::from_secs(8), EventKind::Kill),
            Push::Added
        );
        assert_eq!(
            t.pending_due(),
            Some(start + Duration::from_secs(7) + AUTO_SAVE_COOLDOWN)
        );
    }

    #[test]
    fn tracker_queues_consecutive_bursts_during_auto_save_cooldown() {
        let start = Instant::now();
        let mut t = Tracker::default();
        assert_eq!(
            t.push_from(start, EventKind::Kill, KILLFEED_SOURCE),
            Push::Added
        );
        let first_save = start + POST_ROLL;
        assert!(t.take_due(first_save));

        // A second fight 5 s after the first auto-save falls inside the 10 s
        // cooldown. Its marker is recorded, but the save must remain pending
        // and mature when the cooldown opens instead of being forgotten.
        let during = first_save + Duration::from_secs(5);
        assert_eq!(
            t.push_from(during, EventKind::Kill, KILLFEED_SOURCE),
            Push::Added
        );
        let cooldown_due = first_save + AUTO_SAVE_COOLDOWN;
        assert_eq!(t.pending_due(), Some(cooldown_due));
        assert!(!t.take_due(cooldown_due - Duration::from_millis(1)));
        assert!(t.take_due(cooldown_due));
        assert_eq!(
            t.markers(cooldown_due, 30.0)
                .iter()
                .filter(|marker| marker.kind == "kill")
                .count(),
            2,
            "the post-cooldown clip must retain both highlight markers"
        );

        // An event late in the cooldown keeps a full post-roll after itself;
        // the cooldown floor must not shorten that post-roll.
        let mut late = Tracker::default();
        assert_eq!(
            late.push_from(start, EventKind::Knock, KILLFEED_SOURCE),
            Push::Added
        );
        assert!(late.take_due(first_save));
        let second = first_save + Duration::from_secs(9);
        assert_eq!(
            late.push_from(second, EventKind::Knock, KILLFEED_SOURCE),
            Push::Added
        );
        assert_eq!(late.pending_due(), Some(second + POST_ROLL));
    }

    #[test]
    fn synthetic_frame_burst_during_auto_save_cooldown_is_not_dropped() {
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        let mut tracker = Tracker::default();
        let step =
            |vision: &mut Vision, tracker: &mut Tracker, bytes: &[u8]| -> (u64, Vec<EventKind>) {
                let ms = clock.get() + 333;
                clock.set(ms);
                let now = start + Duration::from_millis(ms);
                let mut added = Vec::new();
                for detection in vision.analyze(
                    &Frame {
                        width: w,
                        height: h,
                        rgb: bytes,
                    },
                    now,
                ) {
                    if tracker.push_from(now, detection.kind, detection.roi) == Push::Added {
                        added.push(detection.kind);
                    }
                }
                (ms, added)
            };

        for phase in 100..106 {
            let (_, added) = step(&mut vision, &mut tracker, &world(w, h, phase));
            assert!(added.is_empty(), "quiet baseline must not emit: {added:?}");
        }
        let first = world_feed(w, h, 140, "ALPHA/BETA/GAMMA/DELTA", false, false);
        let (first_ms, first_added) = step(&mut vision, &mut tracker, &first);
        assert!(
            first_added.contains(&EventKind::Kill),
            "first killfeed row was missed: {first_added:?}"
        );
        let first_save = start + Duration::from_millis(first_ms) + POST_ROLL;
        assert!(tracker.take_due(first_save), "first auto-save due missing");

        // Three quiet samples clear Vision's in-flight row so the next fight
        // is classified as a fresh row rather than the same lingering feed.
        for phase in 141..144 {
            let (_, added) = step(&mut vision, &mut tracker, &world(w, h, phase));
            assert!(added.is_empty(), "quiet gap must not emit: {added:?}");
        }

        // Jump to five seconds after the first save, inside the auto-save
        // cooldown, and show a genuinely distinct killfeed row.
        let second_ms = first_ms + POST_ROLL.as_millis() as u64 + 5000;
        clock.set(second_ms - 333);
        let second = world_feed_shifted(w, h, 145, "OMEGA/SIGMA/THETA/PHI/CHI/PSI", false, false);
        let (second_ms, second_added) = step(&mut vision, &mut tracker, &second);
        assert!(
            second_added.contains(&EventKind::Kill),
            "second killfeed row was missed: {second_added:?}"
        );
        let due = tracker
            .pending_due()
            .expect("a cooldown burst must keep a pending auto-save");
        let expected_due = first_save + AUTO_SAVE_COOLDOWN;
        assert_eq!(due, expected_due, "cooldown boundary due mismatch");
        assert!(tracker.take_due(due), "queued auto-save did not mature");
        assert_eq!(
            tracker
                .markers(due, 30.0)
                .iter()
                .filter(|marker| marker.kind == "kill")
                .count(),
            2,
            "the clip saved at the cooldown boundary lost a kill marker"
        );
        eprintln!(
            "PUBG_COOLDOWN_MEASURE {}",
            serde_json::json!({
                "resolution": format!("{w}x{h}"),
                "first_event_ms": first_ms,
                "first_save_ms": (first_save - start).as_millis() as u64,
                "second_event_ms": second_ms,
                "cooldown_due_ms": (due - start).as_millis() as u64,
                "cooldown_ms": AUTO_SAVE_COOLDOWN.as_millis() as u64,
                "post_roll_ms": POST_ROLL.as_millis() as u64,
            })
        );
    }

    #[test]
    fn tracker_keeps_rapid_feed_rows_but_merges_cross_roi_duplicates() {
        let start = Instant::now();
        let mut t = Tracker::default();
        // Two distinct kill-feed rows exactly one held 3 Hz sample apart.
        assert_eq!(
            t.push_from(start, EventKind::Kill, KILLFEED_SOURCE),
            Push::Added
        );
        assert_eq!(
            t.push_from(
                start + Duration::from_millis(666),
                EventKind::Kill,
                KILLFEED_SOURCE
            ),
            Push::Added
        );
        // A banner and its matching feed row within one sample are one event.
        let mut cross = Tracker::default();
        assert_eq!(
            cross.push_from(start, EventKind::Kill, "banner"),
            Push::Added
        );
        assert_eq!(
            cross.push_from(
                start + Duration::from_millis(333),
                EventKind::Kill,
                KILLFEED_SOURCE
            ),
            Push::Duplicate
        );
        // The promoted feed observer still accepts the next distinct row.
        assert_eq!(
            cross.push_from(
                start + Duration::from_millis(666),
                EventKind::Kill,
                KILLFEED_SOURCE
            ),
            Push::Added
        );
        // Non-feed duplicate protection stays at the longer per-kind window.
        let mut banner = Tracker::default();
        assert_eq!(
            banner.push_from(start, EventKind::Knock, "banner"),
            Push::Added
        );
        assert_eq!(
            banner.push_from(
                start + Duration::from_millis(1000),
                EventKind::Knock,
                "banner"
            ),
            Push::Duplicate
        );
        assert_eq!(
            banner.push_from(
                start + Duration::from_millis(1400),
                EventKind::Knock,
                "banner"
            ),
            Push::Added
        );
    }

    #[test]
    fn tracker_markers_keep_the_newest_events_when_the_cap_is_hit() {
        // A busy match can produce more than 50 events inside one clip window.
        // The marker list is capped at 50, so it must keep the events nearest
        // the clip end (the burst that just triggered the save), not the
        // oldest ones.
        let mut t = Tracker::default();
        let start = Instant::now();
        let kinds = [EventKind::Kill, EventKind::Headshot, EventKind::Knock];
        for i in 0..60u64 {
            let at = start + Duration::from_secs(i);
            assert_eq!(t.push(at, kinds[(i % 3) as usize]), Push::Added);
        }
        let end = start + Duration::from_secs(60);
        let markers = t.markers(end, 120.0);
        assert_eq!(markers.len(), 50);
        let newest = markers.last().expect("marker");
        assert!(
            (newest.offset_s - 119.0).abs() < 1e-6,
            "markers dropped the newest event: {:?}",
            markers.iter().map(|m| m.offset_s).collect::<Vec<_>>()
        );
        let oldest = markers.first().expect("marker");
        assert!(
            (oldest.offset_s - 70.0).abs() < 1e-6,
            "markers kept too old an event: {}",
            oldest.offset_s
        );
    }

    #[test]
    fn capture_paths_are_os_screen_readers_only() {
        let x11 = capture_args(&CaptureTarget::X11 {
            display: ":99".into(),
            window_id: 42,
        });
        assert!(x11.windows(2).any(|w| w[0] == "x11grab" && w[1] == "-framerate"));
        assert!(x11.windows(2).any(|w| w[0] == "-framerate" && w[1] == "3"));
        assert!(x11.iter().all(|a| !a.contains("game_capture") && !a.contains("inject")));
        #[cfg(not(target_os = "linux"))]
        {
            let gdi = capture_args(&CaptureTarget::Gdi {
                title: Some("PUBG: BATTLEGROUNDS".into()),
            });
            assert!(gdi.iter().any(|a| a == "gdigrab"));
            assert!(gdi.iter().any(|a| a == "title=PUBG: BATTLEGROUNDS"));
            assert!(gdi.iter().any(|a| a == "rawvideo"));
            assert!(gdi
                .iter()
                .all(|a| !a.contains("game_capture") && !a.contains("d3d11")));
        }
        #[cfg(target_os = "linux")]
        {
            let wayland = capture_args(&CaptureTarget::Wayland {
                width: 1280,
                height: 720,
                format: crate::wayland_capture::PixelFormat::Bgr0,
            });
            assert!(wayland.windows(2).any(|w| w[0] == "-f" && w[1] == "rawvideo"));
            assert!(wayland.windows(2).any(|w| w[0] == "-pix_fmt" && w[1] == "bgr0"));
            assert!(wayland.windows(2).any(|w| w[0] == "-s" && w[1] == "1280x720"));
            assert!(wayland.windows(2).any(|w| w[0] == "-i" && w[1] == "pipe:0"));
            assert!(wayland.iter().any(|a| a == "rgb24"));
            assert!(wayland
                .iter()
                .all(|a| !a.contains("game_capture") && !a.contains("inject")));
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a running sway/Wayland session and weston-simple-shm"]
    async fn real_wayland_event_frames() {
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("weston-simple-shm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("weston-simple-shm");
        tokio::time::sleep(Duration::from_millis(700)).await;

        let pid = client.id().unwrap_or(0);
        if let Ok(expected_output) = std::env::var("CAPTURE_OUTPUT") {
            crate::wayland_capture::place_test_client_on_output(pid, &expected_output).await;
        }
        let mut capture =
            crate::wayland_capture::WaylandCapture::connect_for_pid(pid).expect("Wayland capture");
        let first = capture.capture_owned().expect("first Wayland frame");
        let target = CaptureTarget::Wayland {
            width: first.info.width,
            height: first.info.height,
            format: first.info.format,
        };
        let mut command = performance::background(&ffmpeg);
        command
            .args(capture_args(&target))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().expect("event frame reader");
        let stdin = child.stdin.take().expect("event pipe");
        let mut stdout = child.stdout.take().expect("event stdout");
        let handle = tokio::runtime::Handle::current();
        let info = first.info;
        let pump = tokio::task::spawn_blocking(move || -> std::result::Result<(), String> {
            let mut sink = stdin;
            handle
                .block_on(crate::wayland_capture::write_packed_async(
                    &mut sink,
                    info,
                    &first.data,
                ))
                .map_err(|e| e.to_string())?;
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(333));
                let frame = capture.capture().map_err(|e| e.to_string())?;
                handle
                    .block_on(crate::wayland_capture::write_packed_async(
                        &mut sink,
                        frame.info,
                        frame.data(),
                    ))
                    .map_err(|e| e.to_string())?;
            }
            Ok(())
        });

        let mut frames = Vec::new();
        let mut frame = vec![0u8; FRAME_BYTES];
        for _ in 0..6 {
            tokio::time::timeout(Duration::from_secs(10), stdout.read_exact(&mut frame))
                .await
                .expect("event frame timeout")
                .expect("event frame read");
            frames.push(frame.clone());
        }
        pump.await.expect("pump thread").expect("pump");
        let _ = child.kill().await;
        let _ = child.wait().await;
        let _ = client.kill().await;
        let _ = client.wait().await;

        let mean = frames
            .iter()
            .flat_map(|f| f.iter())
            .map(|&b| b as u64)
            .sum::<u64>() as f64
            / (frames.len() * FRAME_BYTES) as f64;
        let max_diff = frames
            .windows(2)
            .map(|pair| {
                pair[0]
                    .iter()
                    .zip(&pair[1])
                    .map(|(&a, &b)| (a as i32 - b as i32).unsigned_abs())
                    .sum::<u32>() as f64
                    / FRAME_BYTES as f64
            })
            .fold(0.0f64, f64::max);
        assert!(mean > 1.0, "Wayland event frames are black (mean={mean:.2})");
        assert!(
            max_diff > 0.5,
            "Wayland event frames are static (max_diff={max_diff:.2})"
        );
        println!(
            "wayland_event_frames frames={} bytes_each={} mean_rgb={mean:.2} max_frame_diff={max_diff:.2}",
            frames.len(),
            FRAME_BYTES
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a 2-output sway/Wayland session and a delayed weston-simple-shm"]
    async fn real_wayland_delayed_event_target() {
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let expected = std::env::var("CAPTURE_OUTPUT").expect("CAPTURE_OUTPUT");
        let background = std::env::var("CAPTURE_BACKGROUND").expect("CAPTURE_BACKGROUND");
        let mut client = tokio::process::Command::new("sh")
            .args(["-c", "sleep 1.5; exec weston-simple-shm"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("delayed weston-simple-shm");
        let pid = client.id().unwrap_or(0);
        let started = Instant::now();
        let selected = select_linux_target(pid, GameKind::Pubg).await;
        let ready_ms = started.elapsed().as_millis();
        let _ = client.kill().await;
        let _ = client.wait().await;
        let (target, initial) = selected.expect("delayed Wayland event target");
        let CaptureTarget::Wayland { width, height, .. } = target else {
            panic!("expected Wayland event target");
        };
        let first_output = crate::wayland_capture::WaylandCapture::connect()
            .ok()
            .and_then(|capture| capture.output_name().map(str::to_owned));
        assert_ne!(
            first_output.as_deref(),
            Some(expected.as_str()),
            "delayed view target must not already be the first output"
        );
        let (capture, first) = initial.expect("initial Wayland frame");
        assert_eq!(capture.output_name(), Some(expected.as_str()));
        let (b, g, r) = crate::wayland_capture::corner_bgr(&first);
        match background.as_str() {
            "red" => assert!(r > b + 80, "event target is not red: b={b} g={g} r={r}"),
            "blue" => assert!(b > r + 80, "event target is not blue: b={b} g={g} r={r}"),
            other => panic!("unknown CAPTURE_BACKGROUND {other}"),
        }
        assert!(
            ready_ms >= 1200 && ready_ms < 6000,
            "event target did not wait for the delayed view: {ready_ms}ms"
        );
        println!(
            "wayland_delayed_event_target ready_ms={ready_ms} output={expected} width={width} height={height} bgr={b},{g},{r}"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a real XWayland session and an X11 client without _NET_WM_PID"]
    async fn real_xwayland_event_target_without_pid() {
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let mut client = tokio::process::Command::new("xmessage")
            .args([
                "-name",
                "fullmoon-x11",
                "-title",
                "PUBG XWayland",
                "-geometry",
                "400x200+60+60",
                "hello",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("xmessage");
        let pid = client.id().unwrap_or(0);
        let started = Instant::now();
        let selected = select_linux_target(pid, GameKind::Pubg).await;
        let ready_ms = started.elapsed().as_millis();
        let _ = client.kill().await;
        let _ = client.wait().await;
        let (target, _) = selected.expect("XWayland event target");
        let CaptureTarget::X11 { window_id, .. } = target else {
            panic!("expected X11 event target for XWayland client");
        };
        assert!(
            ready_ms < 4000,
            "XWayland event target waited too long: {ready_ms}ms"
        );
        println!("xwayland_event_target ready_ms={ready_ms} window_id={window_id:#x}");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a real XWayland session with duplicate-titled X11 clients without _NET_WM_PID"]
    async fn real_xwayland_duplicate_title_event_target() {
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let spawn = |name: &str, geometry: &str, text: &str| {
            tokio::process::Command::new("xmessage")
                .args([
                    "-name",
                    name,
                    "-title",
                    "PUBG Duplicate",
                    "-geometry",
                    geometry,
                    text,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .expect("xmessage")
        };
        let mut decoy = spawn("fullmoon-decoy", "400x200+40+40", "decoy");
        let mut client = spawn("fullmoon-target", "400x200+480+40", "target");
        let pid = client.id().unwrap_or(0);
        let started = Instant::now();
        let selected = select_linux_target(pid, GameKind::Pubg).await;
        let ready_ms = started.elapsed().as_millis();
        let (target, _) = selected.expect("duplicate-title XWayland event target");
        let CaptureTarget::X11 { window_id, .. } = target else {
            panic!("expected X11 event target for duplicate-titled XWayland client");
        };
        use x11rb::protocol::xproto::ConnectionExt as _;
        let (conn, _) = x11rb::connect(None).expect("X11 connection");
        let wm_class = conn
            .get_property(
                false,
                window_id,
                x11rb::protocol::xproto::AtomEnum::WM_CLASS,
                x11rb::protocol::xproto::AtomEnum::STRING,
                0,
                10,
            )
            .unwrap()
            .reply()
            .unwrap();
        let class = String::from_utf8_lossy(&wm_class.value).to_string();
        assert!(
            class.contains("fullmoon-target"),
            "event detector selected the wrong duplicate-titled window: WM_CLASS={class:?}"
        );
        let _ = decoy.kill().await;
        let _ = client.kill().await;
        let _ = decoy.wait().await;
        let _ = client.wait().await;
        assert!(
            ready_ms < 4000,
            "duplicate-title XWayland event target waited too long: {ready_ms}ms"
        );
        println!(
            "xwayland_dup_title_event_target ready_ms={ready_ms} window_id={window_id:#x} class=fullmoon-target"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs XWayland, one PID with two PID-less windows, and a cross-PID decoy"]
    async fn real_xwayland_multi_window_cross_pid_decoy_event_targets_own_main() {
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let helper = std::env::var("CAPTURE_HELPER_BIN").expect("CAPTURE_HELPER_BIN");
        let ids_dir =
            std::path::PathBuf::from(std::env::var("CAPTURE_IDS_DIR").expect("CAPTURE_IDS_DIR"));
        std::fs::create_dir_all(&ids_dir).unwrap();
        let decoy_file = ids_dir.join("decoy.id");
        let target_file = ids_dir.join("target.id");

        let mut decoy = tokio::process::Command::new(&helper)
            .args([
                decoy_file.to_str().expect("decoy id path"),
                "720",
                "405",
                "0",
                "0",
                "#c02020",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("cross-PID decoy helper");
        let mut target = tokio::process::Command::new(&helper)
            .args([
                target_file.to_str().expect("target id path"),
                "480",
                "270",
                "760",
                "0",
                "#2020c0",
                "240",
                "135",
                "0",
                "450",
                "#20c020",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("same-PID two-window helper");
        let decoy_pid = decoy.id().unwrap_or(0);
        let target_pid = target.id().unwrap_or(0);

        let mut ready = None;
        for _ in 0..80 {
            let decoy_file = decoy_file.clone();
            let target_file = target_file.clone();
            let ids = tokio::task::spawn_blocking(move || {
                let decoy_ids: Vec<u32> = std::fs::read_to_string(&decoy_file)
                    .ok()?
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                let target_ids: Vec<u32> = std::fs::read_to_string(&target_file)
                    .ok()?
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                if decoy_ids.len() != 1 || target_ids.len() != 2 {
                    return None;
                }
                let decoy_window = decoy_ids[0];
                let main_window = target_ids[0];
                let overlay_window = target_ids[1];
                if crate::recorder::xreplay_window(decoy_pid, GameKind::Pubg).is_some()
                    || crate::recorder::xreplay_window(target_pid, GameKind::Pubg).is_some()
                {
                    return None;
                }
                let decoy_entries = test_sway_x11_entries_for_pid(decoy_pid)?;
                let target_entries = test_sway_x11_entries_for_pid(target_pid)?;
                if decoy_entries.len() != 1 || target_entries.len() != 2 {
                    return None;
                }
                if decoy_entries[0].0 != decoy_window
                    || !target_entries
                        .iter()
                        .any(|(window, _)| *window == main_window)
                    || !target_entries
                        .iter()
                        .any(|(window, _)| *window == overlay_window)
                {
                    return None;
                }
                let (decoy_w, decoy_h, decoy_viewable) =
                    crate::recorder::xreplay_window_state(decoy_window)?;
                let (main_w, main_h, main_viewable) =
                    crate::recorder::xreplay_window_state(main_window)?;
                let (overlay_w, overlay_h, overlay_viewable) =
                    crate::recorder::xreplay_window_state(overlay_window)?;
                if !decoy_viewable
                    || !main_viewable
                    || !overlay_viewable
                    || decoy_w <= main_w
                    || decoy_h <= main_h
                    || main_w <= overlay_w
                    || main_h <= overlay_h
                {
                    return None;
                }
                let decoy_con = decoy_entries[0].1;
                let main_con = target_entries
                    .iter()
                    .find(|(window, _)| *window == main_window)?
                    .1;
                let overlay_con = target_entries
                    .iter()
                    .find(|(window, _)| *window == overlay_window)?
                    .1;
                if !test_move_sway_window(decoy_con, 0, 0)
                    || !test_move_sway_window(overlay_con, 0, 450)
                    || !test_move_sway_window(main_con, 760, 0)
                {
                    return None;
                }
                Some((
                    main_window,
                    overlay_window,
                    decoy_window,
                    (main_w, main_h),
                    (overlay_w, overlay_h),
                    (decoy_w, decoy_h),
                ))
            })
            .await
            .ok()
            .flatten();
            if let Some(ids) = ids {
                ready = Some(ids);
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let Some((main_window, overlay_window, decoy_window, main_size, overlay_size, decoy_size)) =
            ready
        else {
            let _ = decoy.kill().await;
            let _ = target.kill().await;
            let _ = decoy.wait().await;
            let _ = target.wait().await;
            panic!("same-PID multi-window cross-PID decoy did not become ready");
        };
        tokio::time::sleep(Duration::from_millis(300)).await;

        let started = Instant::now();
        let selected = select_linux_target(target_pid, GameKind::Pubg).await;
        let ready_ms = started.elapsed().as_millis();
        let _ = decoy.kill().await;
        let _ = target.kill().await;
        let _ = decoy.wait().await;
        let _ = target.wait().await;
        let (target, _) = selected.expect("same-PID multi-window cross-PID event target");
        let CaptureTarget::X11 { window_id, .. } = target else {
            panic!("expected X11 event target for same-PID multi-window cross-PID decoy");
        };
        println!(
            "xwayland_multi_window_cross_pid_decoy_event main={main_window:#x}:{}x{} overlay={overlay_window:#x}:{}x{} decoy={decoy_window:#x}:{}x{} selected={window_id:#x} ready_ms={ready_ms}",
            main_size.0,
            main_size.1,
            overlay_size.0,
            overlay_size.1,
            decoy_size.0,
            decoy_size.1
        );
        assert_eq!(
            window_id, main_window,
            "event detector selected the cross-PID decoy instead of the target PID's main window"
        );
        assert!(
            ready_ms < 4000,
            "same-PID multi-window cross-PID event target waited too long: {ready_ms}ms"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs XWayland and two PID-less clients with identical title/class"]
    async fn real_xwayland_cross_pid_duplicate_event_targets_sway_window() {
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let helper = std::env::var("CAPTURE_HELPER_BIN").expect("CAPTURE_HELPER_BIN");
        let ids_dir =
            std::path::PathBuf::from(std::env::var("CAPTURE_IDS_DIR").expect("CAPTURE_IDS_DIR"));
        std::fs::create_dir_all(&ids_dir).unwrap();
        let spawn = |id_file: &Path, w: &str, h: &str, x: &str, y: &str, bg: &str| {
            tokio::process::Command::new(&helper)
                .args([id_file.to_str().expect("id file path"), w, h, x, y, bg])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .kill_on_drop(true)
                .spawn()
                .expect("XWayland duplicate-window helper")
        };
        let decoy_file = ids_dir.join("decoy.id");
        let target_file = ids_dir.join("target.id");
        let mut decoy = spawn(&decoy_file, "720", "405", "0", "0", "#c02020");
        let mut target = spawn(&target_file, "480", "270", "780", "0", "#2020c0");
        let decoy_pid = decoy.id().unwrap_or(0);
        let target_pid = target.id().unwrap_or(0);

        let mut ready = None;
        for _ in 0..80 {
            let target_file = target_file.clone();
            let decoy_file = decoy_file.clone();
            let ids = tokio::task::spawn_blocking(move || {
                let target_window: u32 = std::fs::read_to_string(&target_file)
                    .ok()?
                    .trim()
                    .parse()
                    .ok()?;
                let decoy_window: u32 = std::fs::read_to_string(&decoy_file)
                    .ok()?
                    .trim()
                    .parse()
                    .ok()?;
                if crate::wayland_capture::sway_x11_window_for_pid(target_pid)? != target_window {
                    return None;
                }
                if crate::wayland_capture::sway_x11_window_for_pid(decoy_pid)? != decoy_window {
                    return None;
                }
                if crate::recorder::xreplay_window(target_pid, GameKind::Pubg).is_some()
                    || crate::recorder::xreplay_window(decoy_pid, GameKind::Pubg).is_some()
                {
                    return None;
                }
                Some((target_window, decoy_window))
            })
            .await
            .ok()
            .flatten();
            if let Some(ids) = ids {
                ready = Some(ids);
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let Some((target_window, decoy_window)) = ready else {
            let _ = decoy.kill().await;
            let _ = target.kill().await;
            let _ = decoy.wait().await;
            let _ = target.wait().await;
            panic!("cross-PID PID-less duplicate XWayland windows did not become ready");
        };

        let started = Instant::now();
        let selected = select_linux_target(target_pid, GameKind::Pubg).await;
        let ready_ms = started.elapsed().as_millis();
        let _ = decoy.kill().await;
        let _ = target.kill().await;
        let _ = decoy.wait().await;
        let _ = target.wait().await;
        let (target, _) = selected.expect("XWayland cross-PID duplicate event target");
        let CaptureTarget::X11 { window_id, .. } = target else {
            panic!("expected X11 event target for cross-PID XWayland duplicate");
        };
        println!(
            "xwayland_cross_pid_duplicate_event target={target_window:#x} decoy={decoy_window:#x} selected={window_id:#x} ready_ms={ready_ms}"
        );
        assert_eq!(
            window_id, target_window,
            "event detector selected the larger duplicate from another PID"
        );
        assert!(
            ready_ms < 4000,
            "cross-PID XWayland event target waited too long: {ready_ms}ms"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a sway headless output that can be resized at runtime"]
    async fn real_wayland_output_resize_keeps_event_detection() {
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let output = std::env::var("CAPTURE_OUTPUT").unwrap_or_else(|_| "HEADLESS-1".to_string());
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("weston-simple-shm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("weston-simple-shm");
        tokio::time::sleep(Duration::from_millis(700)).await;
        let pid = client.id().unwrap_or(0);
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let (target, first) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("Wayland event target");
        assert!(
            matches!(target, CaptureTarget::Wayland { .. }),
            "expected Wayland target, got {}",
            target.label()
        );
        let task = tokio::spawn(async move {
            run_wayland_target(&ffmpeg, &target, pid, first).await
        });
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(!task.is_finished(), "event detection stopped before the resize");
        let status = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "mode", "--custom", "800x600"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("swaymsg resize");
        assert!(status.success(), "swaymsg output resize failed");
        tokio::time::sleep(Duration::from_millis(2500)).await;
        let alive = !task.is_finished();
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        let _ = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "mode", "--custom", "1024x576"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        assert!(
            alive,
            "Wayland event detection stopped on output resize"
        );
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("event detection failed after resize: {e}"),
            other => panic!("event detection did not stop cleanly: {other:?}"),
        }
        println!("wayland_resize_event alive_after_resize={alive} output={output}");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a 2-output sway/Wayland session where a view can move at runtime"]
    async fn real_wayland_output_move_keeps_event_detection() {
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let initial_output = std::env::var("CAPTURE_OUTPUT").expect("CAPTURE_OUTPUT");
        let next_output = std::env::var("CAPTURE_NEXT_OUTPUT").expect("CAPTURE_NEXT_OUTPUT");
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("weston-simple-shm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("weston-simple-shm");
        tokio::time::sleep(Duration::from_millis(700)).await;
        let pid = client.id().unwrap_or(0);
        crate::wayland_capture::place_test_client_on_output(pid, &initial_output).await;
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let (target, first) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("Wayland event target");
        assert!(
            matches!(target, CaptureTarget::Wayland { .. }),
            "expected Wayland target, got {}",
            target.label()
        );
        let before = WAYLAND_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let task =
            tokio::spawn(async move { run_wayland_target(&ffmpeg, &target, pid, first).await });
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(
            !task.is_finished(),
            "event detection stopped before the output move"
        );
        crate::wayland_capture::move_test_client_to_output(pid, &next_output).await;
        let mut restarts = before;
        for _ in 0..60 {
            restarts = WAYLAND_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
            if restarts > before || task.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        tokio::time::sleep(Duration::from_millis(800)).await;
        let alive_after = !task.is_finished();
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(alive_after, "event detection stopped on output move");
        assert!(
            restarts > before,
            "event detector did not reconnect after output move"
        );
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("event detection failed after output move: {e}"),
            other => panic!("event detection did not stop cleanly: {other:?}"),
        }
        println!(
            "wayland_move_event initial_output={initial_output} next_output={next_output} restarts={} alive_after={alive_after}",
            restarts - before
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a sway headless output that can be disabled at runtime"]
    async fn real_wayland_output_disable_keeps_event_detection() {
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let output = std::env::var("CAPTURE_OUTPUT").unwrap_or_else(|_| "HEADLESS-1".to_string());
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("weston-simple-shm")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("weston-simple-shm");
        tokio::time::sleep(Duration::from_millis(700)).await;
        let pid = client.id().unwrap_or(0);
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let (target, first) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("Wayland event target");
        assert!(
            matches!(target, CaptureTarget::Wayland { .. }),
            "expected Wayland target, got {}",
            target.label()
        );
        let before = WAYLAND_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let task = tokio::spawn(async move {
            run_wayland_target(&ffmpeg, &target, pid, first).await
        });
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(
            !task.is_finished(),
            "event detection stopped before the output disable"
        );
        let disabled = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "disable"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("swaymsg disable");
        let disabled_ok = disabled.success();
        tokio::time::sleep(Duration::from_millis(3500)).await;
        let alive_disabled = !task.is_finished();
        let enabled = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "enable"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("swaymsg enable");
        let enabled_ok = enabled.success();
        let mut restarts = before;
        for _ in 0..60 {
            restarts = WAYLAND_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
            if restarts > before || task.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        let alive_resumed = !task.is_finished();
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        let _ = tokio::process::Command::new("swaymsg")
            .args(["--", "output", &output, "mode", "--custom", "1024x576"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        assert!(disabled_ok, "swaymsg output disable failed");
        assert!(enabled_ok, "swaymsg output enable failed");
        assert!(
            alive_disabled,
            "Wayland event detection stopped while output was disabled"
        );
        assert!(
            alive_resumed,
            "Wayland event detection stopped after output was re-enabled"
        );
        assert!(
            restarts > before,
            "Wayland event detector did not reconnect after output re-enable"
        );
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("event detection failed after output disable: {e}"),
            other => panic!("event detection did not stop cleanly: {other:?}"),
        }
        println!(
            "wayland_disable_event alive_disabled={alive_disabled} alive_resumed={alive_resumed} restarts={} output={output}",
            restarts - before
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs Xvfb and CAPTURE_EVENT_BIN, a screen-reading PUBG fixture window"]
    async fn real_x11_window_resize_preserves_pubg_death_hold() {
        assert!(std::env::var_os("FULLMOON_DATA_ROOT").is_some());
        assert!(std::env::var_os("DISPLAY").is_some());
        let helper = std::env::var("CAPTURE_EVENT_BIN").expect("CAPTURE_EVENT_BIN");
        let phase = std::env::temp_dir().join(format!(
            "fullmoon-pubg-event-phase-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::write(&phase, "world").expect("seed fixture phase");
        let settings = serde_json::json!({
            "automatic": false,
            "enabled": true,
            "obs_url": "ws://127.0.0.1:4455",
            "obs_password": "",
            "hotkey": "F8",
            "ffmpeg_path": null
        });
        crate::paths::ensure_dir(&crate::paths::clips_dir())
            .await
            .expect("clips dir");
        std::fs::write(
            crate::paths::clips_settings_file(),
            serde_json::to_vec_pretty(&settings).expect("settings json"),
        )
        .expect("write clip settings");

        let mut client = tokio::process::Command::new(&helper)
            .arg(&phase)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("PUBG fixture window");
        let pid = client.id().unwrap_or(0);
        let mut window = None;
        for _ in 0..80 {
            window = tokio::task::spawn_blocking(move || {
                crate::recorder::xreplay_window(pid, GameKind::Pubg)
            })
            .await
            .unwrap();
            if window.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let window = window.expect("PUBG fixture window did not map");
        let win = format!("{window}");
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        reset_session();
        let (target, _) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("X11 event target");
        let CaptureTarget::X11 { window_id, .. } = target else {
            panic!("expected X11 event target, got {}", target.label());
        };
        let before = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let task = tokio::spawn(async move { run_screen_target(&ffmpeg, &target, pid).await });

        let event_kinds = || -> Vec<EventKind> {
            TRACK
                .lock()
                .unwrap()
                .events
                .iter()
                .map(|event| event.kind)
                .collect()
        };
        let write_phase = |value: &str| {
            let tmp = phase.with_extension("tmp");
            std::fs::write(&tmp, value).expect("write fixture phase temp");
            std::fs::rename(&tmp, &phase).expect("publish fixture phase");
        };

        // Seed the live baseline, then show the PUBG death overlay. The hold
        // must suppress the spectated player's kill feed that follows.
        tokio::time::sleep(Duration::from_millis(1200)).await;
        write_phase("death");
        let mut death_seen = false;
        for _ in 0..50 {
            if event_kinds().contains(&EventKind::Death) {
                death_seen = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(death_seen, "death overlay was not detected: {:?}", event_kinds());

        write_phase("spectator");
        tokio::time::sleep(Duration::from_millis(1400)).await;
        let before_resize = event_kinds();
        assert!(
            !before_resize.iter().any(|kind| matches!(
                kind,
                EventKind::Kill | EventKind::Knock | EventKind::Headshot
            )),
            "spectator feed was attributed before the resize: {before_resize:?}"
        );

        // A window resize/aspect change makes the capture reader restart. The
        // death hold belongs to the game session, not to one ffmpeg process.
        let status = tokio::process::Command::new("xdotool")
            .args(["windowsize", &win, "800", "600"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("xdotool windowsize");
        assert!(status.success(), "xdotool windowsize failed");
        let mut restarted = before;
        for _ in 0..60 {
            restarted = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
            if restarted > before {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            restarted > before,
            "event reader did not restart after the resize"
        );
        tokio::time::sleep(Duration::from_millis(1000)).await;

        write_phase("feed");
        tokio::time::sleep(Duration::from_millis(2400)).await;
        let after_resize = event_kinds();

        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        let _ = std::fs::remove_file(&phase);
        reset_session();
        match stopped {
            Ok(Ok(Ok(()))) => {}
            other => panic!("event detector did not stop cleanly after resize: {other:?}"),
        }
        println!(
            "x11_resize_death_hold window={window_id:#x} restarts={} events_after={after_resize:?}",
            restarted - before
        );
        assert!(
            !after_resize.iter().any(|kind| matches!(
                kind,
                EventKind::Kill | EventKind::Knock | EventKind::Headshot
            )),
            "window reader restart dropped the PUBG death hold and attributed the spectated kill feed: {after_resize:?}"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an XWayland session whose X11 window can be resized at runtime"]
    async fn real_x11_window_resize_keeps_event_detection() {
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("xmessage")
            .args([
                "-name",
                "fullmoon-resize",
                "-title",
                "PUBG Resize",
                "-geometry",
                "400x200+40+40",
                "hello",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("xmessage");
        tokio::time::sleep(Duration::from_millis(700)).await;
        let pid = client.id().unwrap_or(0);
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let (target, _) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("X11 event target");
        let CaptureTarget::X11 { window_id, .. } = target else {
            panic!("expected X11 event target, got {}", target.label());
        };
        let before = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let task = tokio::spawn(async move { run_screen_target(&ffmpeg, &target, pid).await });
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(
            !task.is_finished(),
            "event detection stopped before the resize"
        );
        let status = tokio::process::Command::new("swaymsg")
            .arg(format!("[pid={pid}] resize set 600 300"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("swaymsg resize");
        assert!(status.success(), "swaymsg window resize failed");
        tokio::time::sleep(Duration::from_millis(2000)).await;
        let restarts = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let alive_grow = !task.is_finished();
        let _ = tokio::process::Command::new("swaymsg")
            .arg(format!("[pid={pid}] resize set 200 100"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await;
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let alive_shrink = !task.is_finished();
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(alive_grow, "event detection stopped on window grow");
        assert!(
            restarts > before,
            "event detection did not reopen the window reader after resize"
        );
        assert!(
            alive_shrink,
            "event detection did not recover from window shrink"
        );
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("event detection failed after resize: {e}"),
            other => panic!("event detection did not stop cleanly: {other:?}"),
        }
        println!(
            "x11_resize_event restarts={} alive_grow={alive_grow} alive_shrink={alive_shrink} window={window_id:#x}",
            restarts - before
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an XWayland session whose X11 window can be unmapped at runtime"]
    async fn real_x11_window_unmap_keeps_event_detection() {
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new("xmessage")
            .args([
                "-name",
                "fullmoon-unmap",
                "-title",
                "PUBG Unmap",
                "-geometry",
                "400x200+40+40",
                "hello",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("xmessage");
        tokio::time::sleep(Duration::from_millis(700)).await;
        let pid = client.id().unwrap_or(0);
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let (target, _) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("X11 event target");
        let CaptureTarget::X11 { window_id, .. } = target else {
            panic!("expected X11 event target, got {}", target.label());
        };
        let initial = x11_window_state(window_id)
            .await
            .expect("X11 event window state");
        assert!(initial.viewable, "X11 event window was not viewable");
        let before = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let task = tokio::spawn(async move { run_screen_target(&ffmpeg, &target, pid).await });
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(!task.is_finished(), "event detection stopped before the unmap");
        let window_arg = format!("{window_id:#x}");
        let status = tokio::process::Command::new("xdotool")
            .args(["windowunmap", &window_arg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("xdotool windowunmap");
        assert!(status.success(), "xdotool windowunmap failed");
        let mut unmapped = false;
        for _ in 0..40 {
            if x11_window_state(window_id)
                .await
                .is_some_and(|state| !state.viewable)
            {
                unmapped = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(unmapped, "X11 event window did not become unviewable");
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let alive_unmapped = !task.is_finished();
        let status = tokio::process::Command::new("xdotool")
            .args(["windowmap", &window_arg])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("xdotool windowmap");
        assert!(status.success(), "xdotool windowmap failed");
        let mut remapped = false;
        for _ in 0..40 {
            if x11_window_state(window_id)
                .await
                .is_some_and(|state| state.viewable)
            {
                remapped = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(remapped, "X11 event window did not become viewable again");
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let alive_remapped = !task.is_finished();
        let restarts = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(alive_unmapped, "event detection stopped while window was unmapped");
        assert!(alive_remapped, "event detection did not resume after remap");
        assert!(
            restarts > before,
            "event detection did not reopen the window reader after unmap/remap"
        );
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("event detection failed after unmap/remap: {e}"),
            other => panic!("event detection did not stop cleanly: {other:?}"),
        }
        println!(
            "x11_unmap_event alive_unmapped={alive_unmapped} alive_remapped={alive_remapped} restarts={} viewable_before={} viewable_unmapped={unmapped} viewable_remapped={remapped} window={window_id:#x}",
            restarts - before,
            initial.viewable
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs XWayland and a helper with two same-PID PUBG windows"]
    async fn real_x11_multi_window_event_targets_main() {
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let helper = std::env::var("CAPTURE_MULTI_BIN").expect("CAPTURE_MULTI_BIN");
        let id_file = std::path::PathBuf::from(
            std::env::var("CAPTURE_MULTI_ID_FILE").expect("CAPTURE_MULTI_ID_FILE"),
        );
        let _ = tokio::fs::remove_file(&id_file).await;
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new(&helper)
            .arg(&id_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("X11 multi-window helper");
        let pid = client.id().unwrap_or(0);
        let mut ids = None;
        for _ in 0..80 {
            if let Ok(text) = tokio::fs::read_to_string(&id_file).await {
                let values: Vec<u32> = text
                    .split_whitespace()
                    .filter_map(|part| part.parse().ok())
                    .collect();
                if values.len() == 2 {
                    ids = Some((values[0], values[1]));
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let (overlay, main_window) = ids.expect("two X11 window ids");
        let mut both_registered = false;
        for _ in 0..80 {
            let list = tokio::process::Command::new("xprop")
                .args(["-root", "_NET_CLIENT_LIST"])
                .stdin(Stdio::null())
                .stderr(Stdio::null())
                .output()
                .await
                .ok()
                .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
                .unwrap_or_default();
            let listed = list.contains(&format!("0x{overlay:x}"))
                && list.contains(&format!("0x{main_window:x}"));
            let viewable = x11_window_state(overlay)
                .await
                .is_some_and(|state| state.viewable)
                && x11_window_state(main_window)
                    .await
                    .is_some_and(|state| state.viewable);
            if listed && viewable {
                both_registered = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            both_registered,
            "both same-PID X11 windows were not registered as viewable"
        );
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let (target, _) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("multi-window event target");
        let CaptureTarget::X11 { window_id, .. } = target else {
            panic!("expected X11 event target, got {}", target.label());
        };
        let restarts_before = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let task = tokio::spawn(async move { run_screen_target(&ffmpeg, &target, pid).await });
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let alive_after = !task.is_finished();
        let restarts = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert_eq!(
            window_id, main_window,
            "event detector selected the overlay instead of the largest game window"
        );
        assert!(
            alive_after,
            "event detection stopped on the selected main window"
        );
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("event detection failed on multi-window target: {e}"),
            other => panic!("event detection did not stop cleanly: {other:?}"),
        }
        println!(
            "x11_multi_window_event target={window_id:#x} overlay={overlay:#x} main={main_window:#x} restarts={} alive_after={alive_after}",
            restarts - restarts_before
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs an XWayland session whose X11 window can be recreated at runtime"]
    async fn real_x11_window_recreate_keeps_event_detection() {
        assert!(std::env::var_os("DISPLAY").is_some());
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let helper = std::env::var("CAPTURE_X11_RECREATE_BIN").expect("CAPTURE_X11_RECREATE_BIN");
        let id_file = std::path::PathBuf::from(
            std::env::var("CAPTURE_WINDOW_ID_FILE").expect("CAPTURE_WINDOW_ID_FILE"),
        );
        let _ = tokio::fs::remove_file(&id_file).await;
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new(&helper)
            .arg(&id_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("X11 window recreate helper");
        let pid = client.id().unwrap_or(0);
        let mut initial_window = None;
        for _ in 0..60 {
            if let Ok(text) = tokio::fs::read_to_string(&id_file).await {
                if let Ok(id) = text.trim().parse::<u32>() {
                    initial_window = Some(id);
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let initial_window = initial_window.expect("initial X11 window id");
        let mut viewable = false;
        for _ in 0..50 {
            if x11_window_state(initial_window)
                .await
                .is_some_and(|state| state.viewable)
            {
                viewable = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(viewable, "initial recreate-test window was not viewable");
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let (target, _) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("X11 event target");
        let CaptureTarget::X11 { window_id, .. } = target else {
            panic!("expected X11 event target, got {}", target.label());
        };
        assert_eq!(window_id, initial_window);
        let restarts_before = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let replacements_before =
            X11_WINDOW_REPLACEMENTS.load(std::sync::atomic::Ordering::Relaxed);
        let task = tokio::spawn(async move { run_screen_target(&ffmpeg, &target, pid).await });
        tokio::time::sleep(Duration::from_millis(1200)).await;
        assert!(
            !task.is_finished(),
            "event detection stopped before the window recreate"
        );
        let status = tokio::process::Command::new("/usr/bin/kill")
            .args(["-USR1", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("kill -USR1");
        assert!(status.success(), "kill -USR1 failed");
        let mut replacement = window_id;
        for _ in 0..60 {
            if let Ok(text) = tokio::fs::read_to_string(&id_file).await {
                if let Ok(id) = text.trim().parse::<u32>() {
                    if id != window_id {
                        replacement = id;
                        break;
                    }
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert_ne!(
            replacement, window_id,
            "X11 helper did not recreate its window"
        );
        let mut replacement_viewable = false;
        for _ in 0..50 {
            if x11_window_state(replacement)
                .await
                .is_some_and(|state| state.viewable)
            {
                replacement_viewable = true;
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            replacement_viewable,
            "recreated X11 window was not viewable"
        );
        let mut replacements = replacements_before;
        for _ in 0..60 {
            replacements = X11_WINDOW_REPLACEMENTS.load(std::sync::atomic::Ordering::Relaxed);
            if replacements > replacements_before || task.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        tokio::time::sleep(Duration::from_millis(1500)).await;
        let alive_after = !task.is_finished();
        let last_window = X11_LAST_WINDOW_ID.load(std::sync::atomic::Ordering::Relaxed);
        let restarts = X11_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(alive_after, "event detection stopped on window recreate");
        assert!(
            replacements > replacements_before,
            "event detector did not resolve a replacement X11 window"
        );
        assert_eq!(
            last_window, replacement,
            "event detector did not follow the recreated X11 window"
        );
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("event detection failed after window recreate: {e}"),
            other => panic!("event detection did not stop cleanly: {other:?}"),
        }
        println!(
            "x11_recreate_event window_before={window_id:#x} window_after={replacement:#x} replacements={} restarts={} alive_after={alive_after}",
            replacements - replacements_before,
            restarts - restarts_before
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a 2-output sway session and two native Wayland windows from one PID"]
    async fn real_wayland_multi_window_event_targets_main() {
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        let helper = std::env::var("CAPTURE_MULTI_BIN").expect("CAPTURE_MULTI_BIN");
        let ready_file = std::path::PathBuf::from(
            std::env::var("CAPTURE_MULTI_READY_FILE").expect("CAPTURE_MULTI_READY_FILE"),
        );
        let _ = tokio::fs::remove_file(&ready_file).await;
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let mut client = tokio::process::Command::new(&helper)
            .arg(&ready_file)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("Wayland multi-window helper");
        let pid = client.id().unwrap_or(0);
        let mut ready = false;
        for _ in 0..80 {
            if let Ok(text) = tokio::fs::read_to_string(&ready_file).await {
                if text.trim().parse::<u32>().ok() == Some(pid) {
                    ready = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(ready, "Wayland multi-window helper did not become ready");
        let mut view_areas = Vec::new();
        for _ in 0..80 {
            view_areas = tokio::task::spawn_blocking(move || {
                crate::wayland_capture::sway_view_areas_for_pid(pid)
            })
            .await
            .unwrap_or_default();
            if view_areas.len() >= 2 && view_areas.iter().any(|(_, area)| *area > 0) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(
            view_areas.len() >= 2,
            "expected two native Wayland views, got {view_areas:?}"
        );
        let mut sorted = view_areas.clone();
        sorted.sort_by_key(|(_, area)| *area);
        let (overlay_output, overlay_area) = sorted[0].clone();
        let (main_output, main_area) = sorted[sorted.len() - 1].clone();
        assert_ne!(
            overlay_output, main_output,
            "multi-window views did not land on separate outputs: {view_areas:?}"
        );
        let selected_output = tokio::task::spawn_blocking(move || {
            crate::wayland_capture::WaylandCapture::connect_for_pid(pid)
                .ok()
                .and_then(|capture| capture.output_name().map(str::to_owned))
        })
        .await
        .unwrap()
        .expect("selected Wayland output");
        assert_eq!(
            selected_output, main_output,
            "event detector selected the smaller overlay output"
        );
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let (target, first) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("multi-window Wayland event target");
        assert!(
            matches!(target, CaptureTarget::Wayland { .. }),
            "expected Wayland target, got {}",
            target.label()
        );
        let restarts_before = WAYLAND_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let task =
            tokio::spawn(async move { run_wayland_target(&ffmpeg, &target, pid, first).await });
        tokio::time::sleep(Duration::from_millis(1200)).await;
        let alive_after = !task.is_finished();
        let restarts = WAYLAND_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        assert!(
            alive_after,
            "event detection stopped on the selected main Wayland output"
        );
        assert_eq!(
            restarts, restarts_before,
            "event detector unexpectedly reconnected"
        );
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("event detection failed on multi-window Wayland target: {e}"),
            other => panic!("event detection did not stop cleanly: {other:?}"),
        }
        println!(
            "wayland_multi_window_event selected_output={selected_output} overlay_output={overlay_output}:area={overlay_area} main_output={main_output}:area={main_area} restarts={} alive_after={alive_after}",
            restarts - restarts_before
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs two sway headless outputs with an offset/scaled output and a native Wayland HUD window"]
    async fn real_wayland_offset_scaled_window_roi_detects_kill() {
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        assert!(
            std::env::var_os("DISPLAY").is_none(),
            "this measurement targets native Wayland output capture"
        );
        let helper = std::env::var("CAPTURE_ROI_BIN").expect("CAPTURE_ROI_BIN");
        let ready_file = std::path::PathBuf::from(
            std::env::var("CAPTURE_ROI_READY_FILE").expect("CAPTURE_ROI_READY_FILE"),
        );
        let go_file = std::path::PathBuf::from(
            std::env::var("CAPTURE_ROI_GO_FILE").expect("CAPTURE_ROI_GO_FILE"),
        );
        let output = std::env::var("CAPTURE_OUTPUT").unwrap_or_else(|_| "HEADLESS-2".to_string());
        let _ = std::fs::remove_file(&ready_file);
        let _ = std::fs::remove_file(&go_file);
        let mut client = tokio::process::Command::new(&helper)
            .args([
                ready_file.to_str().expect("ready file"),
                go_file.to_str().expect("go file"),
                "480",
                "270",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("Wayland ROI window helper");
        let pid = client.id().unwrap_or(0);
        let mut ready = false;
        for _ in 0..80 {
            if let Ok(text) = tokio::fs::read_to_string(&ready_file).await {
                if text.trim().parse::<u32>().ok() == Some(pid) {
                    ready = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(ready, "Wayland ROI window helper did not become ready");
        let output_for_view = output.clone();
        let mut placed = false;
        for _ in 0..80 {
            let view =
                tokio::task::spawn_blocking(move || crate::wayland_capture::sway_view_for_pid(pid))
                    .await
                    .unwrap_or(crate::wayland_capture::SwayView::Unavailable);
            if let crate::wayland_capture::SwayView::Found {
                output: view_output,
                native: true,
                ..
            } = view
            {
                if view_output == output_for_view {
                    placed = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(placed, "Wayland ROI window did not land on {output}");
        tokio::time::sleep(Duration::from_millis(400)).await;

        reset_session();
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let started = Instant::now();
        let (target, first) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("Wayland output event target");
        let select_ms = started.elapsed().as_millis();
        let (width, height) = match &target {
            CaptureTarget::Wayland { width, height, .. } => (*width, *height),
            other => panic!("expected Wayland output target, got {}", other.label()),
        };
        assert!(
            (width as f64 / height as f64 - 16.0 / 9.0).abs() < 0.01,
            "unexpected Wayland capture aspect {width}x{height}"
        );
        let fraction = crate::wayland_capture::sway_content_fraction_for_pid(pid, &output);
        println!(
            "wayland_offset_scaled_roi_map output={output} fraction={fraction:?} content={:?}",
            fraction.and_then(|(fraction, rotation, flipped)| {
                canonical_content_rect(fraction, rotation, flipped)
            })
        );
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let task =
            tokio::spawn(async move { run_wayland_target(&ffmpeg, &target, pid, first).await });
        tokio::time::sleep(Duration::from_millis(1600)).await;
        tokio::fs::write(&go_file, b"go\n").await.unwrap();
        let mut detected: Option<&'static str> = None;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Some(kind) = TRACK
                .lock()
                .unwrap()
                .events
                .iter()
                .map(|event| event.kind.as_str())
                .find(|kind| matches!(*kind, "kill" | "headshot" | "knock"))
            {
                detected = Some(kind);
                break;
            }
        }
        let elapsed_ms = started.elapsed().as_millis();
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        let _ = std::fs::remove_file(&go_file);
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("Wayland ROI event detector failed: {e}"),
            other => panic!("Wayland ROI event detector did not stop cleanly: {other:?}"),
        }
        let expected = match std::env::var("CAPTURE_ROI_HELPER_MODE").as_deref() {
            Ok("banner") => "kill",
            _ => "headshot",
        };
        assert_eq!(
            detected,
            Some(expected),
            "Wayland ROI mapping did not preserve the expected PUBG event (helper mode expects {expected})"
        );
        println!(
            "wayland_offset_scaled_roi_event output={output} target={width}x{height} select_ms={select_ms} detected={detected:?} elapsed_ms={elapsed_ms}"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a sway headless output with a native Wayland HUD window cropped on the right and bottom edges"]
    async fn real_wayland_cropped_window_death_overlay_is_detected() {
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        assert!(
            std::env::var_os("DISPLAY").is_none(),
            "this measurement targets native Wayland output capture"
        );
        assert_eq!(
            std::env::var("CAPTURE_ROI_HELPER_MODE").as_deref(),
            Ok("death"),
            "the cropped death-overlay measurement needs the death helper"
        );
        let helper = std::env::var("CAPTURE_ROI_BIN").expect("CAPTURE_ROI_BIN");
        let ready_file = std::path::PathBuf::from(
            std::env::var("CAPTURE_ROI_READY_FILE").expect("CAPTURE_ROI_READY_FILE"),
        );
        let go_file = std::path::PathBuf::from(
            std::env::var("CAPTURE_ROI_GO_FILE").expect("CAPTURE_ROI_GO_FILE"),
        );
        let output = std::env::var("CAPTURE_OUTPUT").unwrap_or_else(|_| "HEADLESS-2".to_string());
        let _ = std::fs::remove_file(&ready_file);
        let _ = std::fs::remove_file(&go_file);
        let mut client = tokio::process::Command::new(&helper)
            .args([
                ready_file.to_str().expect("ready file"),
                go_file.to_str().expect("go file"),
                "480",
                "270",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("Wayland ROI window helper");
        let pid = client.id().unwrap_or(0);
        let mut ready = false;
        for _ in 0..80 {
            if let Ok(text) = tokio::fs::read_to_string(&ready_file).await {
                if text.trim().parse::<u32>().ok() == Some(pid) {
                    ready = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(ready, "Wayland ROI window helper did not become ready");
        let output_for_view = output.clone();
        let mut placed = false;
        for _ in 0..80 {
            let view =
                tokio::task::spawn_blocking(move || crate::wayland_capture::sway_view_for_pid(pid))
                    .await
                    .unwrap_or(crate::wayland_capture::SwayView::Unavailable);
            if let crate::wayland_capture::SwayView::Found {
                output: view_output,
                native: true,
                ..
            } = view
            {
                if view_output == output_for_view {
                    placed = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(placed, "Wayland ROI window did not land on {output}");
        tokio::time::sleep(Duration::from_millis(400)).await;

        reset_session();
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let started = Instant::now();
        let (target, first) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("Wayland output event target");
        let select_ms = started.elapsed().as_millis();
        let (width, height) = match &target {
            CaptureTarget::Wayland { width, height, .. } => (*width, *height),
            other => panic!("expected Wayland output target, got {}", other.label()),
        };
        let fraction = crate::wayland_capture::sway_content_fraction_for_pid(pid, &output);
        println!(
            "wayland_cropped_death_map output={output} fraction={fraction:?} content={:?}",
            fraction.and_then(|(fraction, rotation, flipped)| {
                canonical_content_rect(fraction, rotation, flipped)
            })
        );
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let task =
            tokio::spawn(async move { run_wayland_target(&ffmpeg, &target, pid, first).await });
        tokio::time::sleep(Duration::from_millis(1600)).await;
        tokio::fs::write(&go_file, b"go\n").await.unwrap();
        let mut detected: Option<&'static str> = None;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Some(kind) = TRACK
                .lock()
                .unwrap()
                .events
                .iter()
                .map(|event| event.kind.as_str())
                .find(|kind| *kind == "death")
            {
                detected = Some(kind);
                break;
            }
        }
        let elapsed_ms = started.elapsed().as_millis();
        let events: Vec<&'static str> = TRACK
            .lock()
            .unwrap()
            .events
            .iter()
            .map(|event| event.kind.as_str())
            .collect();
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        let _ = std::fs::remove_file(&go_file);
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("Wayland death event detector failed: {e}"),
            other => panic!("Wayland death event detector did not stop cleanly: {other:?}"),
        }
        assert_eq!(
            detected,
            Some("death"),
            "a cropped death overlay was not reported as Death (events={events:?})"
        );
        println!(
            "wayland_cropped_death_event output={output} target={width}x{height} select_ms={select_ms} detected={detected:?} events={events:?} elapsed_ms={elapsed_ms}"
        );
    }

    #[cfg(target_os = "linux")]
    async fn wayland_content_for_pid(pid: u32, output: &str) -> Option<ContentMap> {
        let output = output.to_owned();
        tokio::task::spawn_blocking(move || {
            crate::wayland_capture::sway_content_fraction_for_pid(pid, &output).and_then(
                |(fraction, rotation, flipped)| canonical_content_rect(fraction, rotation, flipped),
            )
        })
        .await
        .ok()
        .flatten()
    }

    #[cfg(target_os = "linux")]
    #[derive(Clone)]
    struct WaylandReseedCase {
        action: String,
        move_position: (i32, i32),
        reseed_delay: Duration,
        initial_transform: Option<&'static str>,
        expected_orientation: Option<(u16, bool)>,
    }

    #[cfg(target_os = "linux")]
    async fn run_wayland_mid_session_roi_reseed(case: WaylandReseedCase) {
        assert!(std::env::var_os("WAYLAND_DISPLAY").is_some());
        assert!(
            std::env::var_os("DISPLAY").is_none(),
            "this measurement targets native Wayland output capture"
        );
        let helper = std::env::var("CAPTURE_ROI_BIN").expect("CAPTURE_ROI_BIN");
        let ready_file = std::path::PathBuf::from(
            std::env::var("CAPTURE_ROI_READY_FILE").expect("CAPTURE_ROI_READY_FILE"),
        );
        let go_file = std::path::PathBuf::from(
            std::env::var("CAPTURE_ROI_GO_FILE").expect("CAPTURE_ROI_GO_FILE"),
        );
        let output = std::env::var("CAPTURE_OUTPUT").unwrap_or_else(|_| "HEADLESS-2".to_string());
        let _ = std::fs::remove_file(&ready_file);
        let _ = std::fs::remove_file(&go_file);
        let mut client = tokio::process::Command::new(&helper)
            .args([
                ready_file.to_str().expect("ready file"),
                go_file.to_str().expect("go file"),
                "480",
                "270",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("Wayland ROI window helper");
        let pid = client.id().unwrap_or(0);
        let mut ready = false;
        for _ in 0..80 {
            if let Ok(text) = tokio::fs::read_to_string(&ready_file).await {
                if text.trim().parse::<u32>().ok() == Some(pid) {
                    ready = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(ready, "Wayland ROI window helper did not become ready");
        let output_for_view = output.clone();
        let mut placed = false;
        for _ in 0..80 {
            let view =
                tokio::task::spawn_blocking(move || crate::wayland_capture::sway_view_for_pid(pid))
                    .await
                    .unwrap_or(crate::wayland_capture::SwayView::Unavailable);
            if let crate::wayland_capture::SwayView::Found {
                output: view_output,
                native: true,
                ..
            } = view
            {
                if view_output == output_for_view {
                    placed = true;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        assert!(placed, "Wayland ROI window did not land on {output}");

        if let Some(transform) = case.initial_transform {
            let status = tokio::process::Command::new("swaymsg")
                .args(["--", "output", &output, "transform", transform])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .await
                .expect("swaymsg initial transform");
            assert!(
                status.success(),
                "swaymsg initial output transform failed: {transform}"
            );
            let mut transformed = false;
            for _ in 0..60 {
                if let Some(content) = wayland_content_for_pid(pid, &output).await {
                    if case.expected_orientation.is_none_or(|orientation| {
                        (content.rotation, content.flipped) == orientation
                    }) {
                        transformed = true;
                        break;
                    }
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            assert!(
                transformed,
                "sway did not report transform {transform} for the view"
            );
        }
        tokio::time::sleep(Duration::from_millis(400)).await;

        let Some(before) = wayland_content_for_pid(pid, &output).await else {
            panic!("initial Wayland ROI content map missing");
        };
        if let Some(orientation) = case.expected_orientation {
            assert_eq!(
                (before.rotation, before.flipped),
                orientation,
                "unexpected initial output orientation: before={before:?}"
            );
        }

        reset_session();
        crate::recorder::set_test_session(true, Some(GameKind::Pubg), 2);
        let started = Instant::now();
        let (target, first) = select_linux_target(pid, GameKind::Pubg)
            .await
            .expect("Wayland output event target");
        assert!(
            matches!(target, CaptureTarget::Wayland { .. }),
            "expected Wayland target, got {}",
            target.label()
        );
        let ffmpeg = clips::tool_for(&clips::load_settings().await, "ffmpeg");
        let restarts_before = WAYLAND_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed);
        let task =
            tokio::spawn(async move { run_wayland_target(&ffmpeg, &target, pid, first).await });

        // Baseline warm-up on the neutral window, then show the kill feed so
        // it is still on screen when the window geometry changes.
        tokio::time::sleep(Duration::from_millis(1600)).await;
        tokio::fs::write(&go_file, b"go\n").await.unwrap();
        let mut first_detected: Option<&'static str> = None;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Some(kind) = TRACK
                .lock()
                .unwrap()
                .events
                .iter()
                .map(|event| event.kind.as_str())
                .find(|kind| matches!(*kind, "kill" | "headshot" | "knock"))
            {
                first_detected = Some(kind);
                break;
            }
        }
        let first_ms = started.elapsed().as_millis();
        assert!(
            first_detected.is_some(),
            "in-flight feed was not detected before the geometry change"
        );

        // Keep the feed on screen for the configured pre-reseed window,
        // then clear the tracker so only emissions caused by the ROI re-seat
        // are counted.
        tokio::time::sleep(case.reseed_delay).await;
        reset_session();
        let command = match case.action.as_str() {
            "move" => format!(
                "[pid={pid}] move position {} {}",
                case.move_position.0, case.move_position.1
            ),
            "resize" => format!("[pid={pid}] resize set 640 360"),
            _ => format!("[pid={pid}] fullscreen enable"),
        };
        let status = tokio::process::Command::new("swaymsg")
            .args([command.as_str()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("swaymsg mid-session geometry change");
        assert!(
            status.success(),
            "swaymsg mid-session geometry change failed: {command}"
        );
        let change_at = Instant::now();
        let mut after = before;
        for _ in 0..60 {
            if let Some(content) = wayland_content_for_pid(pid, &output).await {
                if content != before {
                    after = content;
                    break;
                }
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let reseed_ms = change_at.elapsed().as_millis();
        assert_ne!(
            after, before,
            "sway did not report a new window rect after {}",
            case.action
        );
        if let Some(orientation) = case.expected_orientation {
            assert_eq!(
                (after.rotation, after.flipped),
                orientation,
                "re-seat changed the output orientation unexpectedly: after={after:?}"
            );
        }
        // Let the running capture loop consume the new ROI mapping and
        // analyse several frames while the feed is still on screen.
        tokio::time::sleep(Duration::from_millis(2600)).await;
        let duplicates: Vec<&'static str> = TRACK
            .lock()
            .unwrap()
            .events
            .iter()
            .map(|event| event.kind.as_str())
            .filter(|kind| matches!(*kind, "kill" | "headshot" | "knock"))
            .collect();
        let restarts =
            WAYLAND_READER_RESTARTS.load(std::sync::atomic::Ordering::Relaxed) - restarts_before;
        assert!(
            duplicates.is_empty(),
            "mid-session ROI re-seed re-emitted an in-flight event: {duplicates:?}"
        );
        assert_eq!(
            restarts, 0,
            "mid-session ROI re-seed reopened the Wayland capture reader"
        );

        // The new mapping must still detect a fresh event after the change.
        let _ = std::fs::remove_file(&go_file);
        tokio::time::sleep(Duration::from_millis(1300)).await;
        reset_session();
        tokio::fs::write(&go_file, b"go\n").await.unwrap();
        let mut next_detected: Option<&'static str> = None;
        for _ in 0..40 {
            tokio::time::sleep(Duration::from_millis(200)).await;
            if let Some(kind) = TRACK
                .lock()
                .unwrap()
                .events
                .iter()
                .map(|event| event.kind.as_str())
                .find(|kind| matches!(*kind, "kill" | "headshot" | "knock"))
            {
                next_detected = Some(kind);
                break;
            }
        }
        let elapsed_ms = started.elapsed().as_millis();
        crate::recorder::set_test_session(false, None, 0);
        let stopped = tokio::time::timeout(Duration::from_secs(5), task).await;
        let _ = client.kill().await;
        let _ = client.wait().await;
        let _ = std::fs::remove_file(&go_file);
        match stopped {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(e))) => panic!("Wayland ROI event detector failed: {e}"),
            other => panic!("Wayland ROI event detector did not stop cleanly: {other:?}"),
        }
        let expected = match std::env::var("CAPTURE_ROI_HELPER_MODE").as_deref() {
            Ok("banner") => "kill",
            _ => "headshot",
        };
        assert_eq!(
            next_detected,
            Some(expected),
            "Wayland ROI re-seat did not detect a fresh event with the new mapping"
        );
        println!(
            "wayland_mid_session_roi_reseed action={} before={:?} after={:?} reseed_delay_ms={} reseed_ms={} first_detected={:?} first_ms={} duplicates={:?} next_detected={:?} restarts={} elapsed_ms={}",
            case.action,
            before,
            after,
            case.reseed_delay.as_millis(),
            reseed_ms,
            first_detected,
            first_ms,
            duplicates,
            next_detected,
            restarts,
            elapsed_ms
        );
    }

    fn sample_vision(
        vision: &mut Vision,
        clock_ms: &std::cell::Cell<u64>,
        start: Instant,
        w: usize,
        h: usize,
        bytes: &[u8],
    ) -> Vec<EventKind> {
        let now = clock_ms.get() + 333;
        clock_ms.set(now);
        vision
            .analyze(
                &Frame {
                    width: w,
                    height: h,
                    rgb: bytes,
                },
                start + Duration::from_millis(now),
            )
            .into_iter()
            .map(|d| d.kind)
            .collect()
    }

    fn scale_rgb(bytes: &[u8], factor: f32) -> Vec<u8> {
        bytes
            .iter()
            .map(|&v| (v as f32 * factor).min(255.0) as u8)
            .collect()
    }

    fn draw_dead_text(frame: &mut [u8], w: usize) {
        let s = w / CANON_W;
        text(
            frame,
            w,
            ((CANON_W - 12 * 6) / 2) * s,
            76 * s,
            s,
            "YOU ARE DEAD",
            [235, 70, 62],
        );
    }

    /// Flashbang whiteout: the whole frame saturates for seconds and then
    /// fades back to the in-match scene. The whiteout must never be averaged
    /// into the moving luma baseline; otherwise the normal frame that returns
    /// afterwards reads as "darkened", a red kill banner during flash recovery
    /// is classified as the dark death overlay, and the armed death hold
    /// silences every kill for the rest of the match.
    #[test]
    fn flashbang_whiteout_recovery_keeps_the_kill_and_never_arms_a_death_hold() {
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        for i in 0..6u32 {
            assert!(sample_vision(
                &mut vision,
                &clock,
                start,
                w,
                h,
                &world(w, h, i * 20)
            )
            .is_empty());
        }
        // 2 s of full whiteout.
        let white = vec![250u8; w * h * 3];
        for _ in 0..6 {
            let seen = sample_vision(&mut vision, &clock, start, w, h, &white);
            assert!(seen.is_empty(), "whiteout emitted a false event: {seen:?}");
        }
        // A 2 s fade back to the match scene.
        for (i, alpha) in [0.9f32, 0.7, 0.5, 0.3, 0.15, 0.0].into_iter().enumerate() {
            let scene = world(w, h, 120 + i as u32 * 10);
            let frame: Vec<u8> = scene
                .iter()
                .map(|&v| (v as f32 * (1.0 - alpha) + 250.0 * alpha).min(255.0) as u8)
                .collect();
            let seen = sample_vision(&mut vision, &clock, start, w, h, &frame);
            assert!(seen.is_empty(), "flash fade emitted a false event: {seen:?}");
        }
        // A kill right after the flash: the red banner is a Kill, not Death.
        let banner = world_banner(w, h, 200, "YOU KILLED ENEMY", [240, 72, 62], 150);
        let recovered = sample_vision(&mut vision, &clock, start, w, h, &banner);
        assert!(
            recovered.contains(&EventKind::Kill),
            "flash recovery kill banner missed: {recovered:?}"
        );
        assert!(
            !recovered.contains(&EventKind::Death),
            "flash recovery kill banner was read as Death: {recovered:?}"
        );
        assert!(
            vision.dead_until.is_none(),
            "flash recovery armed the kill-attribution death hold"
        );
        // The kill feed after the flash must still be attributed.
        let feed = world_feed(w, h, 220, "ALPHA/BETA/GAMMA/DELTA", false, true);
        let mut next = Vec::new();
        for _ in 0..3 {
            next.extend(sample_vision(&mut vision, &clock, start, w, h, &feed));
        }
        assert!(
            next.contains(&EventKind::Knock),
            "kill feed after a flashbang was suppressed: {next:?}"
        );
    }

    /// The defensive baseline freeze must not hide a real death during flash
    /// recovery: the death overlay still darkens the scene and draws its red
    /// banner.
    #[test]
    fn a_real_death_after_a_flashbang_whiteout_is_still_detected() {
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        for i in 0..6u32 {
            let _ = sample_vision(&mut vision, &clock, start, w, h, &world(w, h, i * 20));
        }
        let white = vec![250u8; w * h * 3];
        for _ in 0..6 {
            let _ = sample_vision(&mut vision, &clock, start, w, h, &white);
        }
        for i in 0..4u32 {
            let _ = sample_vision(&mut vision, &clock, start, w, h, &world(w, h, 120 + i * 20));
        }
        let mut dead = Vec::new();
        for _ in 0..3 {
            dead.extend(sample_vision(
                &mut vision,
                &clock,
                start,
                w,
                h,
                &world_death(w, h, 200),
            ));
        }
        assert!(
            dead.contains(&EventKind::Death),
            "a real death after the flashbang whiteout was missed: {dead:?}"
        );
    }

    /// A real move into a brighter area (e.g. leaving a dark building) is not
    /// a flash: after the commit window the baseline re-anchors, so a death
    /// overlay on that brighter scene is still recognised as darkened.
    #[test]
    fn a_sustained_brighter_scene_reanchors_the_luma_baseline() {
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        // Warm up on the same scene the brighter area is derived from, so the
        // change is purely brightness (no scene cut re-seeds the baseline).
        for _ in 0..6 {
            let _ = sample_vision(&mut vision, &clock, start, w, h, &world(w, h, 140));
        }
        let bright = scale_rgb(&world(w, h, 140), 4.0);
        // 24 is the production commit window; two extra frames past it.
        for _ in 0..26 {
            let _ = sample_vision(&mut vision, &clock, start, w, h, &bright);
        }
        let baseline = vision.baseline.global_luma;
        assert!(
            baseline > 80.0,
            "the baseline stayed anchored to the dark scene: {baseline}"
        );
        // The dark death overlay on the bright scene is 0.6x of it.
        let mut dead = scale_rgb(&backdrop(w, h, 140), 4.0 * 0.6);
        draw_dead_text(&mut dead, w);
        let mut seen = Vec::new();
        for _ in 0..3 {
            seen.extend(sample_vision(&mut vision, &clock, start, w, h, &dead));
        }
        assert!(
            seen.contains(&EventKind::Death),
            "death overlay after a sustained bright scene was missed: {seen:?}"
        );
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs sway headless outputs and a native Wayland HUD window moved or resized mid-session"]
    async fn real_wayland_mid_session_roi_reseed_keeps_event_detection() {
        let action =
            std::env::var("CAPTURE_ROI_ACTION").unwrap_or_else(|_| "fullscreen".to_string());
        run_wayland_mid_session_roi_reseed(WaylandReseedCase {
            action,
            move_position: (640, 180),
            reseed_delay: Duration::from_millis(1700),
            initial_transform: None,
            expected_orientation: None,
        })
        .await;
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    #[ignore = "needs a sway headless output and a native Wayland HUD window nudged mid-session after rotate+flip"]
    async fn real_wayland_rotated_mid_session_roi_reseed_keeps_event_detection() {
        run_wayland_mid_session_roi_reseed(WaylandReseedCase {
            action: "move".to_string(),
            move_position: (220, 90),
            reseed_delay: Duration::from_millis(850),
            initial_transform: Some("flipped-90"),
            expected_orientation: Some((90, true)),
        })
        .await;
    }

    /// Killer-POV death-cam frame: the panning world plus the killer's
    /// kill-feed row at the top right, without the local survival HUD (the
    /// death cam does not draw the spectated player's health bar).
    fn deathcam_feed(w: usize, h: usize, phase: u32, names: &str, headshot: bool) -> Vec<u8> {
        let mut f = backdrop(w, h, phase);
        let s = w / CANON_W;
        let part: Vec<&str> = names.split('/').collect();
        fill(&mut f, w, 208 * s, 4 * s, 108 * s, 42 * s, [8, 12, 18]);
        text(&mut f, w, 216 * s, 9 * s, s, part[0], [245, 245, 245]);
        text(&mut f, w, 268 * s, 9 * s, s, part[1], [245, 245, 245]);
        if headshot {
            fill(&mut f, w, 252 * s, 8 * s, 5 * s, 8 * s, [255, 190, 55]);
        }
        text(&mut f, w, 222 * s, 23 * s, s, part[2], [245, 245, 245]);
        text(&mut f, w, 276 * s, 23 * s, s, part[3], [245, 245, 245]);
        f
    }

    #[test]
    fn killcam_transition_with_a_lingering_feed_row_keeps_the_death_hold() {
        // Regression: after the death overlay the death cam opens with a
        // scene cut. Its first frames can be still, draw no survival HUD,
        // and still show the killer's lingering kill-feed row. The post-cut
        // classifier used to treat any sampled-ROI text — including that
        // feed row — as a lobby/loading screen, drop the death hold, and
        // then attribute the moving death cam's kill feed to the local
        // player as Headshot/Kill.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let at_ms = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        let step = |vision: &mut Vision, bytes: &[u8]| -> Vec<EventKind> {
            let now = at_ms.get() + 333;
            at_ms.set(now);
            vision
                .analyze(
                    &Frame {
                        width: w,
                        height: h,
                        rgb: bytes,
                    },
                    start + Duration::from_millis(now),
                )
                .into_iter()
                .map(|d| d.kind)
                .collect()
        };
        let mut phase = 0u32;
        for _ in 0..6 {
            phase += 20;
            assert!(step(&mut vision, &world(w, h, phase)).is_empty());
        }
        let dead = world_death(w, h, phase);
        let mut death_seen = Vec::new();
        for _ in 0..3 {
            death_seen.extend(step(&mut vision, &dead));
        }
        assert!(
            death_seen.contains(&EventKind::Death),
            "death overlay was not detected: {death_seen:?}"
        );
        assert!(
            vision.dead_until.is_some(),
            "death overlay did not arm the kill-attribution hold"
        );

        // Death cam opens: scene cut to a still killer view with the
        // lingering kill-feed row and no survival HUD. Hold it still past
        // STATIC_SCREEN_FRAMES so both the post-cut and stillness latches
        // see the same row.
        let still_cam = deathcam_feed(w, h, 140, "ALPHA/BETA/GAMMA/DELTA", false);
        let mut stray = Vec::new();
        for _ in 0..(STATIC_SCREEN_FRAMES as usize + 3) {
            stray.extend(step(&mut vision, &still_cam));
        }
        assert!(
            stray.is_empty(),
            "a kill-cam transition frame emitted a match event: {stray:?}"
        );
        assert!(
            !vision.non_gameplay,
            "a kill-cam feed row was latched as a lobby/loading screen"
        );
        assert!(
            vision.dead_until.is_some(),
            "the death hold was dropped by the kill-cam transition"
        );

        // Playback starts moving and the killer's further kills scroll
        // through the feed; none of them belong to the local player.
        let mut leaked = Vec::new();
        for _ in 0..12u32 {
            phase += 20;
            leaked.extend(step(
                &mut vision,
                &deathcam_feed(w, h, phase, "OMEGA/SIGMA/THETA/GAMMA", true),
            ));
        }
        assert!(
            !leaked.iter().any(|k| matches!(
                k,
                EventKind::Kill | EventKind::Knock | EventKind::Headshot
            )),
            "kill-cam feed rows were attributed as local player kills: {leaked:?}"
        );
        assert!(
            vision.dead_until.is_some(),
            "the death hold expired inside the kill cam"
        );

        // Returning to the lobby (centred white menu text, no survival HUD)
        // still ends the hold so the next match is attributed again.
        let menu = lobby(w, h, false);
        for _ in 0..10 {
            let _ = step(&mut vision, &menu);
        }
        assert!(
            vision.non_gameplay,
            "a lobby with centred menu text was not recognised"
        );
        assert!(
            vision.dead_until.is_none(),
            "the lobby did not clear the death hold"
        );
        let mut live = Vec::new();
        for _ in 0..8 {
            phase += 20;
            live.extend(step(&mut vision, &world(w, h, phase)));
        }
        assert!(
            live.is_empty(),
            "quiet match start after the lobby emitted: {live:?}"
        );
        let feed = world_feed(w, h, phase, "ALPHA/BETA/GAMMA/DELTA", false, true);
        let mut recovered = Vec::new();
        for _ in 0..3 {
            recovered.extend(step(&mut vision, &feed));
        }
        assert!(
            recovered.contains(&EventKind::Knock),
            "the next match's kill feed stayed suppressed: {recovered:?}"
        );
    }

    /// Kill feed with `rows` stacked entries (newest at the top), using the
    /// same 14-row cadence as `world_feed_shifted`. An optional marker is
    /// drawn on the newest row's icon slot.
    fn world_feed_rows(
        w: usize,
        h: usize,
        phase: u32,
        rows: &[(&str, &str)],
        marker: Option<[u8; 3]>,
    ) -> Vec<u8> {
        let mut f = world(w, h, phase);
        let s = w / CANON_W;
        let pill_h = (rows.len() * 14 + 2) * s;
        fill(&mut f, w, 208 * s, 2 * s, 108 * s, pill_h, [8, 12, 18]);
        for (i, (a, b)) in rows.iter().enumerate() {
            let y = (5 + i * 14) * s;
            text(&mut f, w, 216 * s, y, s, a, [245, 245, 245]);
            text(&mut f, w, 268 * s, y, s, b, [245, 245, 245]);
        }
        if let Some(color) = marker {
            fill(&mut f, w, 252 * s, 4 * s, 5 * s, 8 * s, color);
        }
        f
    }

    #[test]
    fn squad_four_kill_feed_scroll_reports_every_row() {
        // A 4-player squad wipe scrolls four kill-feed rows in at the 3 Hz
        // capture cadence. Row 4 lands at the bottom scroll boundary of
        // FEED_ROI (its last glyph rows fall past y=52) while row 3 is still
        // held by the 650 ms spacing guard. The held row must survive the
        // next scroll-in row; a single pending flag forgot it and the middle
        // kill vanished from the timeline and auto-save triggers.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        let mut tracker = Tracker::default();
        let step = |vision: &mut Vision, tracker: &mut Tracker, bytes: &[u8]| -> Vec<EventKind> {
            let ms = clock.get() + 333;
            clock.set(ms);
            let now = start + Duration::from_millis(ms);
            let mut added = Vec::new();
            for detection in vision.analyze(
                &Frame {
                    width: w,
                    height: h,
                    rgb: bytes,
                },
                now,
            ) {
                if tracker.push_from(now, detection.kind, detection.roi) == Push::Added {
                    added.push(detection.kind);
                }
            }
            added
        };
        for phase in 100..106 {
            assert!(
                step(&mut vision, &mut tracker, &world(w, h, phase)).is_empty(),
                "quiet in-match baseline must not emit"
            );
        }

        let cyan = [75, 195, 255];
        let gold = [255, 190, 55];
        let row1: &[(&str, &str)] = &[("ALPHA", "BETA")];
        let row2: &[(&str, &str)] = &[("GAMMA", "DELTA"), ("ALPHA", "BETA")];
        let row3: &[(&str, &str)] = &[
            ("ECHO", "FOXTROT"),
            ("GAMMA", "DELTA"),
            ("ALPHA", "BETA"),
        ];
        let row4: &[(&str, &str)] = &[
            ("GOLF", "HOTEL"),
            ("ECHO", "FOXTROT"),
            ("GAMMA", "DELTA"),
            ("ALPHA", "BETA"),
        ];

        let mut emitted = Vec::new();
        emitted.extend(step(
            &mut vision,
            &mut tracker,
            &world_feed_rows(w, h, 140, row1, None),
        ));
        // Row 2 is a knock (cyan marker) and lands inside the spacing guard.
        emitted.extend(step(
            &mut vision,
            &mut tracker,
            &world_feed_rows(w, h, 140, row2, Some(cyan)),
        ));
        emitted.extend(step(
            &mut vision,
            &mut tracker,
            &world_feed_rows(w, h, 140, row2, Some(cyan)),
        ));
        // Row 3 still lands inside the spacing guard and is held.
        emitted.extend(step(
            &mut vision,
            &mut tracker,
            &world_feed_rows(w, h, 140, row3, None),
        ));
        // Row 4 (a gold headshot) scrolls in on the next sample, filling the
        // feed to its 4-row scroll boundary.
        emitted.extend(step(
            &mut vision,
            &mut tracker,
            &world_feed_rows(w, h, 140, row4, Some(gold)),
        ));
        // The feed is static while the spacing guard opens: every held row
        // must still be emitted, in arrival order.
        for _ in 0..3 {
            emitted.extend(step(
                &mut vision,
                &mut tracker,
                &world_feed_rows(w, h, 140, row4, Some(gold)),
            ));
        }

        let kill = emitted.iter().filter(|k| **k == EventKind::Kill).count();
        let knock = emitted.iter().filter(|k| **k == EventKind::Knock).count();
        let headshot = emitted
            .iter()
            .filter(|k| **k == EventKind::Headshot)
            .count();
        println!(
            "PUBG_SQUAD_SCROLL_MEASURE {{\"rows\":4,\"emitted\":{emitted:?},\"kills\":{kill},\"knocks\":{knock},\"headshots\":{headshot}}}"
        );
        assert_eq!(
            emitted,
            vec![
                EventKind::Kill,
                EventKind::Knock,
                EventKind::Kill,
                EventKind::Headshot,
                EventKind::Kill,
            ],
            "four scrolled squad kill-feed rows must each report exactly once, in order"
        );
        let markers = tracker.markers(start + Duration::from_millis(clock.get()), 30.0);
        assert_eq!(
            markers.iter().filter(|m| m.kind == "kill").count(),
            3,
            "kill markers were lost or duplicated: {markers:?}"
        );
        assert_eq!(
            markers.iter().filter(|m| m.kind == "knock").count(),
            1,
            "knock marker was lost or duplicated: {markers:?}"
        );
        assert_eq!(
            markers.iter().filter(|m| m.kind == "headshot").count(),
            1,
            "headshot marker was lost or duplicated: {markers:?}"
        );
    }

    /// Run a whole synthetic 3 Hz capture through Vision and Tracker and
    /// return every accepted event together with its sample index.
    fn run_feed_sequence(
        w: usize,
        h: usize,
        frames: &[Vec<u8>],
    ) -> (Vec<(usize, EventKind)>, Tracker, Vision, Instant, u64) {
        let start = Instant::now();
        let mut clock = 0u64;
        let mut vision = Vision::new();
        let mut tracker = Tracker::default();
        let mut emitted = Vec::new();
        for (index, bytes) in frames.iter().enumerate() {
            clock += 333;
            let now = start + Duration::from_millis(clock);
            for detection in vision.analyze(
                &Frame {
                    width: w,
                    height: h,
                    rgb: bytes,
                },
                now,
            ) {
                if tracker.push_from(now, detection.kind, detection.roi) == Push::Added {
                    emitted.push((index, detection.kind));
                }
            }
        }
        (emitted, tracker, vision, start, clock)
    }

    #[test]
    fn simultaneous_multi_kill_popup_reports_every_row() {
        // Regression: PUBG inserts every kill of a multi-kill popup at the top
        // of the feed. When two or more new kills land between two 3 Hz
        // samples above an already-visible row, only the topmost text band
        // changed shape relative to the previous frame, so only one Kill was
        // reported and the rest of the popup vanished from the timeline and
        // auto-save triggers. The previous top row shifts down and anchors
        // the scroll: every band above it is a new row that must be reported.
        let (w, h) = (1920, 1080);
        let quiet: Vec<Vec<u8>> = (100..106).map(|phase| world(w, h, phase)).collect();
        let cyan = [75, 195, 255];
        let gold = [255, 190, 55];
        let kinds_of = |emitted: &[(usize, EventKind)]| -> Vec<EventKind> {
            emitted.iter().map(|&(_, kind)| kind).collect()
        };

        // 1. One row is held, then two more kills land in the same sample
        //    (three kills total). The shifted older row must be anchored and
        //    both new rows reported, oldest first.
        let one: &[(&str, &str)] = &[("ALPHA", "BETA")];
        let rows3: &[(&str, &str)] = &[
            ("ECHO", "FOXTROT"),
            ("GAMMA", "DELTA"),
            ("ALPHA", "BETA"),
        ];
        let mut frames = quiet.clone();
        for _ in 0..3 {
            frames.push(world_feed_rows(w, h, 140, one, None));
        }
        for _ in 0..7 {
            frames.push(world_feed_rows(w, h, 140, rows3, None));
        }
        let (emitted, tracker, vision, start, clock) = run_feed_sequence(w, h, &frames);
        let kinds = kinds_of(&emitted);
        println!(
            "PUBG_SIMULTANEOUS_MULTIKILL_MEASURE {}",
            serde_json::json!({
                "case": "one_then_two_kills_one_sample",
                "kills": 3,
                "emitted": kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
            })
        );
        assert_eq!(
            kinds,
            vec![EventKind::Kill, EventKind::Kill, EventKind::Kill],
            "two kills inserted in one sample above a held row must all report"
        );
        let end = start + Duration::from_millis(clock);
        let markers = tracker.markers(end, 30.0);
        assert_eq!(
            markers.iter().filter(|m| m.kind == "kill").count(),
            3,
            "the popup lost or duplicated a kill marker: {markers:?}"
        );
        let last_emit = emitted.iter().map(|&(i, _)| i as u64).max().unwrap();
        assert_eq!(
            tracker.pending_due(),
            Some(start + Duration::from_millis((last_emit + 1) * 333) + POST_ROLL),
            "the post-roll did not follow the last row of the popup"
        );
        assert!(
            vision.feed_pending.is_empty(),
            "popup rows stayed queued after the feed was held"
        );
        assert!(
            !vision.non_gameplay,
            "a multi-kill popup was latched as a menu"
        );

        // 2. One held row, then three kills in one sample (four kills total),
        //    with a cyan knock marker on the middle new row. The non-top new
        //    bands must be classified per band, not from the top band's
        //    accents.
        let three = world_feed_stack(
            w,
            h,
            140,
            ("ECHO", "FOXTROT"),
            ("GAMMA", "DELTA"),
            ("ALPHA", "BETA"),
            None,
            Some(cyan),
        );
        let one_frame = world_feed_rows(w, h, 140, one, None);
        let mut frames = quiet.clone();
        for _ in 0..3 {
            frames.push(one_frame.clone());
        }
        // The three-row stack's bottom row is ALPHA (the held row); the two
        // new rows above it arrived in the same sample.
        for _ in 0..7 {
            frames.push(three.clone());
        }
        let (emitted, tracker, vision, start, clock) = run_feed_sequence(w, h, &frames);
        let kinds = kinds_of(&emitted);
        println!(
            "PUBG_SIMULTANEOUS_MULTIKILL_MEASURE {}",
            serde_json::json!({
                "case": "three_rows_one_sample_knock_middle",
                "kills": 3,
                "emitted": kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
            })
        );
        assert_eq!(
            kinds,
            vec![EventKind::Kill, EventKind::Knock, EventKind::Kill],
            "a three-kill popup above a held row must report every row, oldest first"
        );
        let end = start + Duration::from_millis(clock);
        let markers = tracker.markers(end, 30.0);
        assert_eq!(
            markers.iter().filter(|m| m.kind == "kill").count(),
            2,
            "three-kill popup lost or duplicated a kill marker: {markers:?}"
        );
        assert_eq!(
            markers.iter().filter(|m| m.kind == "knock").count(),
            1,
            "the knock marker inside the popup was lost: {markers:?}"
        );
        let last_emit = emitted.iter().map(|&(i, _)| i as u64).max().unwrap();
        assert_eq!(
            tracker.pending_due(),
            Some(start + Duration::from_millis((last_emit + 1) * 333) + POST_ROLL),
            "the post-roll did not follow the last row of the three-kill popup"
        );
        assert!(vision.feed_pending.is_empty());

        // 3. One held row, then three kills in one sample with a gold
        //    headshot marker on the middle new row; the headshot must carry
        //    its companion Kill.
        let three_headshot = world_feed_stack(
            w,
            h,
            140,
            ("ECHO", "FOXTROT"),
            ("GAMMA", "DELTA"),
            ("ALPHA", "BETA"),
            None,
            Some(gold),
        );
        let mut frames = quiet.clone();
        for _ in 0..3 {
            frames.push(one_frame.clone());
        }
        for _ in 0..7 {
            frames.push(three_headshot.clone());
        }
        let (emitted, tracker, vision, start, clock) = run_feed_sequence(w, h, &frames);
        let kinds = kinds_of(&emitted);
        println!(
            "PUBG_SIMULTANEOUS_MULTIKILL_MEASURE {}",
            serde_json::json!({
                "case": "three_rows_one_sample_headshot_middle",
                "kills": 3,
                "emitted": kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
            })
        );
        assert_eq!(
            kinds,
            vec![
                EventKind::Kill,
                EventKind::Headshot,
                EventKind::Kill,
                EventKind::Kill
            ],
            "a headshot inside a three-kill popup must report its headshot and companion kill"
        );
        let end = start + Duration::from_millis(clock);
        let markers = tracker.markers(end, 30.0);
        assert_eq!(
            markers.iter().filter(|m| m.kind == "kill").count(),
            3,
            "headshot popup lost or duplicated a kill marker: {markers:?}"
        );
        assert_eq!(
            markers.iter().filter(|m| m.kind == "headshot").count(),
            1,
            "headshot marker inside the popup was lost: {markers:?}"
        );
        let last_emit = emitted.iter().map(|&(i, _)| i as u64).max().unwrap();
        assert_eq!(
            tracker.pending_due(),
            Some(start + Duration::from_millis((last_emit + 1) * 333) + POST_ROLL),
            "the post-roll did not follow the last row of the headshot popup"
        );
        assert!(vision.feed_pending.is_empty());

        // 4. Feed already at its four-row scroll boundary: two new kills land
        //    in one sample, pushing two older rows out, so the band count
        //    stays at four. Only the anchored previous top row reveals that
        //    two rows arrived instead of one.
        let rows4_a: &[(&str, &str)] = &[
            ("GOLF", "HOTEL"),
            ("ECHO", "FOXTROT"),
            ("GAMMA", "DELTA"),
            ("ALPHA", "BETA"),
        ];
        let rows4_b: &[(&str, &str)] = &[
            ("KILO", "LIMA"),
            ("JULIET", "INDIA"),
            ("GOLF", "HOTEL"),
            ("ECHO", "FOXTROT"),
        ];
        let mut frames = quiet.clone();
        for _ in 0..4 {
            frames.push(world_feed_rows(w, h, 140, rows4_a, None));
        }
        for _ in 0..7 {
            frames.push(world_feed_rows(w, h, 140, rows4_b, None));
        }
        let (emitted, tracker, vision, start, clock) = run_feed_sequence(w, h, &frames);
        let kinds = kinds_of(&emitted);
        println!(
            "PUBG_SIMULTANEOUS_MULTIKILL_MEASURE {}",
            serde_json::json!({
                "case": "capped_feed_two_new_rows_one_sample",
                "kills": 4,
                "emitted": kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
            })
        );
        // The four-row stack first appears from an empty feed and reports its
        // top row; the two kills that scroll in later must both report.
        assert_eq!(
            kinds.iter().filter(|k| **k == EventKind::Kill).count(),
            3,
            "capped feed lost a kill when two rows arrived in one sample: {kinds:?}"
        );
        let end = start + Duration::from_millis(clock);
        let markers = tracker.markers(end, 30.0);
        assert_eq!(
            markers.iter().filter(|m| m.kind == "kill").count(),
            3,
            "capped feed lost or duplicated a kill marker: {markers:?}"
        );
        let last_emit = emitted.iter().map(|&(i, _)| i as u64).max().unwrap();
        assert_eq!(
            tracker.pending_due(),
            Some(start + Duration::from_millis((last_emit + 1) * 333) + POST_ROLL),
            "the post-roll did not follow the last row of the capped feed popup"
        );
        assert!(vision.feed_pending.is_empty());
    }

    #[test]
    fn colorblind_mode_killfeed_highlights_keep_their_event_kind() {
        // Regression: PUBG's colour-blind modes recolour the kill-feed
        // highlights away from the default gold headshot / cyan knock pair.
        // The fixed RGB gates (green >= 105 for gold, green - red >= 15 for
        // cyan) miss the recoloured accents, so a headshot or knock row was
        // reported as a plain Kill. Representative Protanopia / Deuteranopia
        // / Tritanopia palettes must keep their event kind, and the default
        // palette must keep working unchanged.
        let (w, h) = (1920, 1080);
        let quiet: Vec<Vec<u8>> = (100..106).map(|phase| world(w, h, phase)).collect();
        // (palette, headshot marker, knock marker)
        let palettes: [(&str, [u8; 3], [u8; 3]); 5] = [
            ("default", [255, 190, 55], [75, 195, 255]),
            ("protanopia", [255, 96, 12], [96, 104, 255]),
            ("deuteranopia", [255, 100, 40], [128, 106, 240]),
            ("tritanopia", [232, 92, 176], [0, 170, 120]),
            // Standard ColorBrewer Dark2 colour-blind-safe magenta / teal.
            ("dark2", [231, 41, 138], [27, 158, 119]),
        ];
        for (name, headshot, knock) in palettes {
            let mut frames = quiet.clone();
            let hs = world_feed_rows(w, h, 140, &[("ALPHA", "BETA")], Some(headshot));
            for _ in 0..5 {
                frames.push(hs.clone());
            }
            // Three quiet samples clear the in-flight feed so the knock row
            // is evaluated as a fresh row.
            for phase in 110..114 {
                frames.push(world(w, h, phase));
            }
            let kn = world_feed_rows(w, h, 140, &[("ALPHA", "BETA")], Some(knock));
            for _ in 0..5 {
                frames.push(kn.clone());
            }
            let (emitted, tracker, vision, start, clock) = run_feed_sequence(w, h, &frames);
            let kinds: Vec<EventKind> = emitted.iter().map(|&(_, kind)| kind).collect();
            println!(
                "PUBG_COLORBLIND_FEED_MEASURE {}",
                serde_json::json!({
                    "palette": name,
                    "headshot_color": headshot,
                    "knock_color": knock,
                    "emitted": kinds.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
                })
            );
            assert_eq!(
                kinds,
                vec![
                    EventKind::Headshot,
                    EventKind::Kill,
                    EventKind::Knock
                ],
                "{name}: recoloured kill-feed highlights lost their event kind"
            );
            let end = start + Duration::from_millis(clock);
            let markers = tracker.markers(end, 30.0);
            assert_eq!(
                markers.iter().filter(|m| m.kind == "headshot").count(),
                1,
                "{name}: headshot marker lost: {markers:?}"
            );
            assert_eq!(
                markers.iter().filter(|m| m.kind == "kill").count(),
                1,
                "{name}: kill marker lost: {markers:?}"
            );
            assert_eq!(
                markers.iter().filter(|m| m.kind == "knock").count(),
                1,
                "{name}: knock marker lost: {markers:?}"
            );
            assert!(
                vision.feed_pending.is_empty(),
                "{name}: feed queue was not drained"
            );
            assert!(
                !vision.non_gameplay,
                "{name}: colour-blind killfeed was latched as a menu"
            );
        }
    }

    #[test]
    fn colorblind_mode_center_chicken_and_death_banners_keep_their_event_kind() {
        // Regression: PUBG's colour-blind modes also recolour the centre
        // victory (chicken dinner) and death/match-end banners away from the
        // default gold (r>=160, g>=105, b<=115) and red (r>=130, g<=135)
        // gates. Protanopia / Deuteranopia shift the gold banner toward
        // orange/amber, Tritanopia turns it pink/magenta, and the death
        // banner's red can shift to amber. The fixed RGB gates missed the
        // recoloured accents: a colour-blind chicken banner was reported as
        // a plain Kill (its orange/magenta text still tripped the red gate)
        // and an amber death overlay produced no event at all, at every HUD
        // scale and window aspect (60% HUD at 1440p/4K, 21:9, 32:9, 4:3).
        let (w, h) = (1920, 1080);
        // (palette, chicken accent, death text)
        let palettes: [(&str, [u8; 3], [u8; 3]); 5] = [
            ("default", [255, 205, 72], [235, 70, 62]),
            ("protanopia", [255, 96, 12], [255, 170, 60]),
            ("deuteranopia", [255, 100, 40], [255, 180, 76]),
            ("tritanopia", [232, 92, 176], [232, 92, 176]),
            // Standard ColorBrewer Dark2 colour-blind-safe magenta.
            ("dark2", [231, 41, 138], [231, 41, 138]),
        ];
        for (name, chicken_accent, death_color) in palettes {
            let start = Instant::now();
            let clock = std::cell::Cell::new(0u64);
            let mut vision = Vision::new();
            let mut quiet = Vec::new();
            for phase in 100..106 {
                quiet.extend(sample_vision(
                    &mut vision,
                    &clock,
                    start,
                    w,
                    h,
                    &world(w, h, phase),
                ));
            }
            assert!(
                quiet.is_empty(),
                "{name}: quiet in-match frames emitted {quiet:?}"
            );
            assert!(!vision.non_gameplay, "{name}: quiet frames latched a menu");

            let mut chicken_events = Vec::new();
            for phase in 140..143 {
                let frame = world_chicken_colored(w, h, phase, chicken_accent);
                chicken_events.extend(sample_vision(&mut vision, &clock, start, w, h, &frame));
            }
            println!(
                "PUBG_COLORBLIND_CENTER_MEASURE {}",
                serde_json::json!({
                    "palette": name,
                    "chicken_accent": chicken_accent,
                    "chicken_events": chicken_events.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
                    "death_color": death_color,
                })
            );
            assert_eq!(
                chicken_events,
                vec![EventKind::ChickenDinner],
                "{name}: recoloured chicken-dinner banner lost its event kind"
            );
            assert!(
                !vision.non_gameplay,
                "{name}: colour-blind chicken banner latched a menu"
            );

            // Three quiet samples clear the in-flight centre banner state so
            // the death overlay is evaluated as a fresh banner.
            for phase in 110..114 {
                let _ = sample_vision(&mut vision, &clock, start, w, h, &world(w, h, phase));
            }
            let mut death_events = Vec::new();
            for phase in 150..153 {
                let frame = world_death_colored(w, h, phase, death_color);
                death_events.extend(sample_vision(&mut vision, &clock, start, w, h, &frame));
            }
            println!(
                "PUBG_COLORBLIND_CENTER_MEASURE {}",
                serde_json::json!({
                    "palette": name,
                    "death_color": death_color,
                    "death_events": death_events.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
                    "non_gameplay": vision.non_gameplay,
                })
            );
            assert_eq!(
                death_events,
                vec![EventKind::Death],
                "{name}: recoloured death banner lost its event kind"
            );
            assert!(
                !vision.non_gameplay,
                "{name}: colour-blind death banner latched a menu"
            );
        }

        // HUD scale / resolution variants of both banners with the same
        // palettes: the hue accent must normalise with the HUD area scale
        // just like the fixed colour fractions, and quiet scenes must stay
        // quiet.
        let (fw, fh) = (640usize, 360usize);
        let cases: [(&str, (u32, u32), f32); 6] = [
            ("1080p-hud100", (1920, 1080), 1.0),
            ("1440p-hud60", (2560, 1440), 0.6),
            ("4k-hud60", (3840, 2160), 0.6),
            ("21:9-hud60", (2560, 1080), 0.6),
            ("32:9-hud60", (5120, 1440), 0.6),
            ("4:3-hud60", (1024, 768), 0.6),
        ];
        let mut failures: Vec<String> = Vec::new();
        for (label, (ww, wh), hud) in cases {
            let qy = hud;
            let qx = ((16.0 / 9.0) / (ww as f32 / wh as f32)) * hud;
            let warm: Vec<Vec<u8>> = (0..4).map(|_| scene(fw, fh)).collect();
            for (name, chicken_accent, death_color) in palettes {
                let chicken =
                    ui_chicken_colored(fw, fh, qx, qy, chicken_accent, chicken_accent);
                let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&chicken));
                if !got.contains(&EventKind::ChickenDinner) || got.contains(&EventKind::Kill) {
                    failures.push(format!(
                        "{label} {ww}x{wh} {name} chicken: got {got:?}"
                    ));
                }
                let death = ui_death_colored(fw, fh, qx, qy, death_color);
                let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&death));
                if !got.contains(&EventKind::Death)
                    || got.contains(&EventKind::ChickenDinner)
                    || got.contains(&EventKind::Kill)
                {
                    failures.push(format!(
                        "{label} {ww}x{wh} {name} death: got {got:?}"
                    ));
                }
            }
            // A recoloured plain kill banner must not become a chicken
            // dinner, and a white knock banner must keep its kind.
            let kill = ui_banner(fw, fh, qx, qy, "YOU KILLED ENEMY", [255, 96, 12], 150.0);
            let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&kill));
            if !got.contains(&EventKind::Kill) || got.contains(&EventKind::ChickenDinner) {
                failures.push(format!("{label} {ww}x{wh} orange kill banner: got {got:?}"));
            }
            let knock = ui_banner(fw, fh, qx, qy, "ENEMY KNOCKED OUT", [238, 242, 246], 160.0);
            let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&knock));
            if !got.contains(&EventKind::Knock)
                || got.contains(&EventKind::ChickenDinner)
                || got.contains(&EventKind::Death)
            {
                failures.push(format!("{label} {ww}x{wh} white knock banner: got {got:?}"));
            }
            let quiet = analyze_window_frame((ww, wh), fw, fh, &warm, None);
            if !quiet.is_empty() {
                failures.push(format!("{label} {ww}x{wh} quiet: got {quiet:?}"));
            }
        }
        assert!(
            failures.is_empty(),
            "colour-blind centre banners across HUD scales missed: {}",
            failures.join("; ")
        );
    }

    #[test]
    fn colorblind_mode_kill_and_knock_banners_keep_their_event_kind() {
        // Regression: PUBG's colour-blind modes recolour the centre kill and
        // knock banners away from the fixed red (r>=130, g<=135) and cyan
        // (b>=125, g>=95, b-r>=35, g-r>=15) gates. Protanopia/Deuteranopia
        // shift the red kill banner toward amber/yellow, and Tritanopia /
        // Dark2 shift the cyan knock accent toward teal, blue, violet and
        // green. Those hues still tripped the generic foreground mask but
        // neither fixed colour gate, so the banner was masked as text yet
        // emitted no event at all, at every HUD scale and window aspect.
        // Plain kill accents must still report Kill (never ChickenDinner),
        // recoloured knock accents must report Knock, and the amber
        // chicken-dinner banner must keep reporting ChickenDinner.
        let (w, h) = (1920, 1080);
        let kills: [(&str, [u8; 3]); 7] = [
            ("default-red", [240, 72, 62]),
            ("protanopia-amber", [255, 170, 60]),
            ("protanopia-yellow", [255, 210, 80]),
            ("deuteranopia-orange", [255, 96, 12]),
            ("deuteranopia-amber", [255, 100, 40]),
            ("tritanopia-magenta", [232, 92, 176]),
            ("dark2-pink", [231, 41, 138]),
        ];
        let knocks: [(&str, [u8; 3]); 7] = [
            ("default-white", [238, 242, 246]),
            ("standard-cyan", [75, 195, 255]),
            ("protanopia-teal", [0, 170, 120]),
            ("dark2-teal", [27, 158, 119]),
            ("deuteranopia-blue", [96, 104, 255]),
            ("tritanopia-violet", [128, 106, 240]),
            ("tritanopia-green", [80, 220, 90]),
        ];

        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        let mut quiet = Vec::new();
        for phase in 100..106 {
            quiet.extend(sample_vision(
                &mut vision,
                &clock,
                start,
                w,
                h,
                &world(w, h, phase),
            ));
        }
        assert!(quiet.is_empty(), "quiet in-match frames emitted {quiet:?}");
        assert!(!vision.non_gameplay, "quiet frames latched a menu");
        let clear = |vision: &mut Vision, clock: &std::cell::Cell<u64>| {
            for phase in 110..114 {
                let _ = sample_vision(vision, clock, start, w, h, &world(w, h, phase));
            }
        };

        for (name, color) in kills {
            let mut events = Vec::new();
            for phase in 140..143 {
                events.extend(sample_vision(
                    &mut vision,
                    &clock,
                    start,
                    w,
                    h,
                    &world_banner(w, h, phase, "YOU KILLED ENEMY", color, 150),
                ));
            }
            println!(
                "PUBG_COLORBLIND_KILLKNOCK_MEASURE {}",
                serde_json::json!({
                    "kind": "kill",
                    "palette": name,
                    "color": color,
                    "events": events.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
                })
            );
            assert_eq!(
                events,
                vec![EventKind::Kill],
                "{name}: recoloured kill banner lost its event kind"
            );
            assert!(
                !vision.non_gameplay,
                "{name}: recoloured kill banner latched a menu"
            );
            clear(&mut vision, &clock);
        }
        for (name, color) in knocks {
            let mut events = Vec::new();
            for phase in 145..148 {
                events.extend(sample_vision(
                    &mut vision,
                    &clock,
                    start,
                    w,
                    h,
                    &world_banner(w, h, phase, "ENEMY KNOCKED OUT", color, 160),
                ));
            }
            println!(
                "PUBG_COLORBLIND_KILLKNOCK_MEASURE {}",
                serde_json::json!({
                    "kind": "knock",
                    "palette": name,
                    "color": color,
                    "events": events.iter().map(|k| k.as_str()).collect::<Vec<_>>(),
                })
            );
            assert_eq!(
                events,
                vec![EventKind::Knock],
                "{name}: recoloured knock banner lost its event kind"
            );
            assert!(
                !vision.non_gameplay,
                "{name}: recoloured knock banner latched a menu"
            );
            clear(&mut vision, &clock);
        }

        // A long amber kill line at the wider 220-unit box has the largest
        // normalised foreground a plain kill banner reaches. It must stay a
        // Kill rather than falling through to the chicken-dinner gate.
        let mut long_kill = Vec::new();
        for phase in 150..153 {
            long_kill.extend(sample_vision(
                &mut vision,
                &clock,
                start,
                w,
                h,
                &world_banner(
                    w,
                    h,
                    phase,
                    "YOU KILLED ENEMY WITH HEADSHOT",
                    [255, 170, 60],
                    220,
                ),
            ));
        }
        assert_eq!(
            long_kill,
            vec![EventKind::Kill],
            "long amber kill banner lost its event kind"
        );
        clear(&mut vision, &clock);

        // The full amber chicken-dinner banner must still win the chicken
        // branch, not collapse into a warm Kill.
        let mut chicken = Vec::new();
        for phase in 155..158 {
            chicken.extend(sample_vision(
                &mut vision,
                &clock,
                start,
                w,
                h,
                &world_chicken_colored(w, h, phase, [255, 170, 60]),
            ));
        }
        assert_eq!(
            chicken,
            vec![EventKind::ChickenDinner],
            "amber chicken-dinner banner lost its event kind"
        );

        // HUD scale / resolution variants: hue accent counts must normalise
        // with the HUD area scale just like the fixed colour fractions, and
        // quiet scenes must stay quiet.
        let (fw, fh) = (640usize, 360usize);
        let cases: [(&str, (u32, u32), f32); 6] = [
            ("1080p-hud100", (1920, 1080), 1.0),
            ("1440p-hud60", (2560, 1440), 0.6),
            ("4k-hud60", (3840, 2160), 0.6),
            ("21:9-hud60", (2560, 1080), 0.6),
            ("32:9-hud60", (5120, 1440), 0.6),
            ("4:3-hud60", (1024, 768), 0.6),
        ];
        let mut failures: Vec<String> = Vec::new();
        for (label, (ww, wh), hud) in cases {
            let qy = hud;
            let qx = ((16.0 / 9.0) / (ww as f32 / wh as f32)) * hud;
            let warm: Vec<Vec<u8>> = (0..4).map(|_| scene(fw, fh)).collect();
            for (name, color) in kills {
                let kill = ui_banner(fw, fh, qx, qy, "YOU KILLED ENEMY", color, 150.0);
                let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&kill));
                if !got.contains(&EventKind::Kill)
                    || got.contains(&EventKind::ChickenDinner)
                    || got.contains(&EventKind::Knock)
                    || got.contains(&EventKind::Death)
                {
                    failures.push(format!("{label} {ww}x{wh} {name} kill: got {got:?}"));
                }
            }
            for (name, color) in knocks {
                let knock = ui_banner(fw, fh, qx, qy, "ENEMY KNOCKED OUT", color, 160.0);
                let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&knock));
                if !got.contains(&EventKind::Knock)
                    || got.contains(&EventKind::Kill)
                    || got.contains(&EventKind::ChickenDinner)
                    || got.contains(&EventKind::Death)
                {
                    failures.push(format!("{label} {ww}x{wh} {name} knock: got {got:?}"));
                }
            }
            let chicken =
                ui_chicken_colored(fw, fh, qx, qy, [255, 170, 60], [255, 170, 60]);
            let got = analyze_window_frame((ww, wh), fw, fh, &warm, Some(&chicken));
            if !got.contains(&EventKind::ChickenDinner) || got.contains(&EventKind::Kill) {
                failures.push(format!("{label} {ww}x{wh} amber chicken: got {got:?}"));
            }
            let quiet = analyze_window_frame((ww, wh), fw, fh, &warm, None);
            if !quiet.is_empty() {
                failures.push(format!("{label} {ww}x{wh} quiet: got {quiet:?}"));
            }
        }
        assert!(
            failures.is_empty(),
            "colour-blind kill/knock banners across HUD scales missed: {}",
            failures.join("; ")
        );
    }

    #[test]
    fn feed_row_before_matching_banner_does_not_merge_next_consecutive_event() {
        // Regression: when a kill-feed Knock row is classified one sample
        // before the matching centre Knock banner for the same event, the
        // banner push is a cross-ROI duplicate. Tracker::push_from used to
        // overwrite the remembered observer with the banner source, so the
        // next genuinely distinct Knock feed row one held 3 Hz sample later
        // (666 ms after the first row) hit the longer 1.4 s cross-source
        // cooldown and was merged away. Consecutive knocks (or kills) where
        // the feed row lands first lost the second event from the timeline
        // and the auto-save burst.
        let (w, h) = (1920, 1080);
        let start = Instant::now();
        let clock = std::cell::Cell::new(0u64);
        let mut vision = Vision::new();
        let mut tracker = Tracker::default();
        let step = |vision: &mut Vision,
                    tracker: &mut Tracker,
                    bytes: &[u8]|
         -> (
            Vec<(EventKind, &'static str)>,
            Vec<(EventKind, &'static str)>,
        ) {
            let ms = clock.get() + 333;
            clock.set(ms);
            let now = start + Duration::from_millis(ms);
            let mut raw = Vec::new();
            let mut accepted = Vec::new();
            for detection in vision.analyze(
                &Frame {
                    width: w,
                    height: h,
                    rgb: bytes,
                },
                now,
            ) {
                raw.push((detection.kind, detection.roi));
                if tracker.push_from(now, detection.kind, detection.roi) == Push::Added {
                    accepted.push((detection.kind, detection.roi));
                }
            }
            (raw, accepted)
        };

        for phase in 100..106 {
            let (raw, accepted) = step(&mut vision, &mut tracker, &world(w, h, phase));
            assert!(
                raw.is_empty() && accepted.is_empty(),
                "quiet pre-feed baseline must not emit: raw={raw:?} accepted={accepted:?}"
            );
        }

        // First Knock: the feed row is classified on its own before the
        // matching centre banner.
        let first = world_feed(w, h, 140, "ALPHA/BETA/GAMMA/DELTA", false, true);
        let (first_raw, first_seen) = step(&mut vision, &mut tracker, &first);
        assert!(
            first_seen.contains(&(EventKind::Knock, KILLFEED_SOURCE)),
            "first knock feed row was not detected: {first_seen:?}"
        );

        // One sample later the same row is still on screen and the matching
        // centre Knock banner appears: one event from two ROIs.
        let mut both = first.clone();
        let s = w / CANON_W;
        let msg = "ENEMY KNOCKED OUT";
        let tw = msg.chars().count() * 6 * s;
        fill(
            &mut both,
            w,
            (w - 160 * s) / 2,
            66 * s,
            160 * s,
            34 * s,
            [7, 10, 14],
        );
        text(
            &mut both,
            w,
            w.saturating_sub(tw) / 2,
            72 * s,
            s,
            msg,
            [238, 242, 246],
        );
        let (banner_raw, banner_seen) = step(&mut vision, &mut tracker, &both);
        assert!(
            banner_seen.is_empty(),
            "matching centre banner was not merged with its feed row: {banner_seen:?}"
        );

        // One more held 3 Hz sample later (666 ms after the first feed row)
        // a genuinely distinct second Knock row scrolls in at the top.
        let second = world_feed_shifted(
            w,
            h,
            140,
            "OMEGA/SIGMA/THETA/PHI/CHI/PSI",
            false,
            true,
        );
        let (second_raw, second_seen) = step(&mut vision, &mut tracker, &second);
        let show = |list: &[(EventKind, &'static str)]| -> Vec<Vec<&'static str>> {
            list.iter()
                .map(|(kind, roi)| vec![kind.as_str(), *roi])
                .collect()
        };
        println!(
            "PUBG_CONSECUTIVE_KNOCK_MEASURE {}",
            serde_json::json!({
                "first_raw": show(&first_raw),
                "first_accepted": show(&first_seen),
                "banner_raw": show(&banner_raw),
                "banner_accepted": show(&banner_seen),
                "second_raw": show(&second_raw),
                "second_accepted": show(&second_seen),
            })
        );
        assert!(
            second_seen.contains(&(EventKind::Knock, KILLFEED_SOURCE)),
            "consecutive knock row was merged after the matching centre banner: {second_seen:?}"
        );

        let last_at = start + Duration::from_millis(clock.get());
        let markers = tracker.markers(last_at, 30.0);
        assert_eq!(
            markers.iter().filter(|m| m.kind == "knock").count(),
            2,
            "consecutive knock markers were merged: {markers:?}"
        );
        assert!(
            !vision.non_gameplay,
            "consecutive knock feed rows latched a menu"
        );

        // Same defect for a consecutive Kill pair: the first feed row lands
        // before the matching red centre Kill banner and a distinct second
        // Kill row follows one held 3 Hz sample later.
        let mut kill_vision = Vision::new();
        let mut kill_tracker = Tracker::default();
        for phase in 100..106 {
            let (raw, accepted) = step(&mut kill_vision, &mut kill_tracker, &world(w, h, phase));
            assert!(
                raw.is_empty() && accepted.is_empty(),
                "quiet pre-kill baseline must not emit: raw={raw:?} accepted={accepted:?}"
            );
        }
        let first_kill = world_feed(w, h, 141, "ALPHA/BETA/GAMMA/DELTA", false, false);
        let (first_raw, first_seen) = step(&mut kill_vision, &mut kill_tracker, &first_kill);
        assert!(
            first_seen.contains(&(EventKind::Kill, KILLFEED_SOURCE)),
            "first kill feed row was not detected: {first_seen:?}"
        );
        let mut both_kill = first_kill.clone();
        let msg = "YOU KILLED ENEMY";
        let tw = msg.chars().count() * 6 * s;
        fill(
            &mut both_kill,
            w,
            (w - 150 * s) / 2,
            66 * s,
            150 * s,
            34 * s,
            [7, 10, 14],
        );
        text(
            &mut both_kill,
            w,
            w.saturating_sub(tw) / 2,
            72 * s,
            s,
            msg,
            [240, 72, 62],
        );
        let (banner_raw, banner_seen) = step(&mut kill_vision, &mut kill_tracker, &both_kill);
        assert!(
            banner_seen.is_empty(),
            "matching red kill banner was not merged with its feed row: {banner_seen:?}"
        );
        let second_kill = world_feed_shifted(
            w,
            h,
            141,
            "OMEGA/SIGMA/THETA/PHI/CHI/PSI",
            false,
            false,
        );
        let (second_raw, second_seen) = step(&mut kill_vision, &mut kill_tracker, &second_kill);
        println!(
            "PUBG_CONSECUTIVE_KILL_MEASURE {}",
            serde_json::json!({
                "first_raw": show(&first_raw),
                "first_accepted": show(&first_seen),
                "banner_raw": show(&banner_raw),
                "banner_accepted": show(&banner_seen),
                "second_raw": show(&second_raw),
                "second_accepted": show(&second_seen),
            })
        );
        assert!(
            second_seen.contains(&(EventKind::Kill, KILLFEED_SOURCE)),
            "consecutive kill row was merged after the matching centre banner: {second_seen:?}"
        );
        let last_at = start + Duration::from_millis(clock.get());
        let kill_markers = kill_tracker.markers(last_at, 30.0);
        assert_eq!(
            kill_markers.iter().filter(|m| m.kind == "kill").count(),
            2,
            "consecutive kill markers were merged: {kill_markers:?}"
        );

        // Cross-source observer symmetry for both kinds at the Tracker
        // boundary.
        for kind in [EventKind::Kill, EventKind::Knock] {
            let mut t = Tracker::default();
            assert_eq!(
                t.push_from(start, kind, KILLFEED_SOURCE),
                Push::Added,
                "{kind:?}: first feed row was not tracked"
            );
            assert_eq!(
                t.push_from(start + Duration::from_millis(333), kind, "banner"),
                Push::Duplicate,
                "{kind:?}: matching centre banner was not merged"
            );
            assert_eq!(
                t.push_from(start + Duration::from_millis(666), kind, KILLFEED_SOURCE),
                Push::Added,
                "{kind:?}: feed row before its matching banner merged the next row"
            );
        }
    }


    /// Offline harness used while evaluating real YouTube gameplay frames
    /// (frames are piped in as raw 640x360 RGB24 on stdin, one JSON line per
    /// frame is written on stdout).
    #[test]
    #[ignore]
    fn ml_probe_stream() {
        use std::io::{Read, Write};
        let w = 640usize;
        let h = 360usize;
        let mut raw = vec![0u8; w * h * 3];
        let start = Instant::now();
        let use_ml = std::env::var("PUBG_ML").map(|v| v == "1").unwrap_or(false);
        let mut vision = if use_ml { Vision::production() } else { Vision::new() };
        let mut tick = 0u64;
        let stdin = std::io::stdin();
        let mut stdin = stdin.lock();
        let stdout = std::io::stdout();
        let mut out = std::io::BufWriter::new(stdout.lock());
        use sha2::{Digest, Sha256};
        writeln!(out, "{}", serde_json::json!({
            "probe_protocol": 1,
            "model_sha256": format!("{:x}", Sha256::digest(ML_MODEL_BYTES)),
            "ml_enabled": use_ml,
        })).unwrap();
        loop {
            match stdin.read(&mut raw[..1]) {
                Ok(0) => break,
                Ok(1) => stdin.read_exact(&mut raw[1..]).expect("truncated offline RGB frame"),
                Ok(_) => unreachable!(),
                Err(e) => panic!("reading offline RGB frame: {e}"),
            }
            tick += 1;
            let now = start + Duration::from_millis(tick * 333);
            let dets = vision.analyze(
                &Frame {
                    width: w,
                    height: h,
                    rgb: &raw,
                },
                now,
            );
            let events: Vec<serde_json::Value> = dets
                .iter()
                .map(|d| {
                    serde_json::json!({"k": d.kind.as_str(), "roi": d.roi, "c": d.confidence})
                })
                .collect();
            let line = serde_json::json!({
                "i": tick - 1,
                "events": events,
                "non_gameplay": vision.non_gameplay,
                "ml": vision.ml_verdict().map(|(s, sp, e, ep, health, gate)| serde_json::json!({
                    "state": s, "state_prob": sp, "event": e, "event_prob": ep,
                    "health_hud": health, "gate_open": gate,
                })),
            });
            writeln!(out, "{line}").unwrap();
        }
        out.flush().unwrap();
    }


    /// Offline-only exact input-tensor hash probe, with no model inference.
    #[test]
    #[ignore = "reads local RGB24 frames on stdin; used by verify_preprocess.py"]
    fn ml_preprocess_probe_stream() {
        use std::io::{Read, Write};
        use sha2::{Digest, Sha256};
        let mut raw = vec![0u8; FRAME_BYTES];
        let mut fb = vec![0.0f32; 3*ml::FRAME_IN_H*ml::FRAME_IN_W];
        let mut hb = vec![0.0f32; 3*ml::HUD_IN_H*ml::HUD_IN_W];
        let mut bb = vec![0.0f32; 3*ml::BANNER_IN_H*ml::BANNER_IN_W];
        let mut cb = vec![0.0f32; 3*ml::CENTER_IN_H*ml::CENTER_IN_W];
        let stdin = std::io::stdin();
        let mut input = stdin.lock();
        let stdout = std::io::stdout();
        let mut output = std::io::BufWriter::new(stdout.lock());
        let mut i = 0;
        loop {
            match input.read(&mut raw[..1]) {
                Ok(0) => break,
                Ok(1) => input.read_exact(&mut raw[1..]).expect("truncated offline RGB frame"),
                Ok(_) => unreachable!(),
                Err(e) => panic!("reading offline RGB frame: {e}"),
            }
            ml::preprocess(&Frame { width:FRAME_W, height:FRAME_H, rgb:&raw }, None,
                           &mut fb, &mut hb, &mut bb, &mut cb).unwrap();
            let hashes: Vec<String> = [&fb,&hb,&bb,&cb].iter().map(|buf| {
                let mut hash=Sha256::new();
                for v in buf.iter() { hash.update(v.to_le_bytes()); }
                format!("{:x}",hash.finalize())
            }).collect();
            writeln!(output,"{}",serde_json::json!({"input_i":i,"sha256":hashes})).unwrap();
            i += 1;
        }
        output.flush().unwrap();
    }

    // ── tract-onnx 2-head CNN lens (production detector) ──────────────────

    #[test]
    fn ml_lens_loads_embedded_onnx_model() {
        let lens = ml::MlLens::from_bytes(ML_MODEL_BYTES);
        assert!(lens.is_ready(), "embedded pubg_vision_cnn.onnx failed to load");
        assert!(!lens.load_error_is_fail_closed());
        // The embedded model must stay within the <= 5 MB budget.
        assert!(ML_MODEL_BYTES.len() <= 5 * 1024 * 1024,
                "embedded ONNX is {} bytes", ML_MODEL_BYTES.len());
    }

    #[test]
    fn ml_lens_fails_closed_on_malformed_model() {
        let mut lens = ml::MlLens::from_bytes(b"this is not an onnx model");
        assert!(!lens.is_ready());
        assert!(lens.load_error_is_fail_closed());
        let buf = vec![0u8; 64 * 36 * 3];
        let frame = Frame { width: 64, height: 36, rgb: &buf };
        assert!(lens.step(&frame, None, Instant::now()).is_none(),
                "a faulted lens must not return a verdict");
    }

    #[test]
    fn production_vision_is_ml_and_fails_closed_on_malformed_frame() {
        let mut vision = Vision::production();
        assert!(vision.ml.is_some(), "production detector must use the CNN lens");
        let short = [0u8; 10];
        let out = vision.analyze(&Frame { width: 640, height: 360, rgb: &short }, Instant::now());
        assert!(out.is_empty());
        assert!(vision.non_gameplay, "malformed frame must latch fail-closed");
        assert!(vision.ml_verdict().is_none());
    }

    #[test]
    fn production_vision_emits_nothing_on_flat_frames() {
        let mut vision = Vision::production();
        let buf = vec![0u8; FRAME_BYTES];
        let start = Instant::now();
        for i in 0..6u64 {
            let out = vision.analyze(
                &Frame { width: FRAME_W, height: FRAME_H, rgb: &buf },
                start + Duration::from_millis(i * 333),
            );
            assert!(out.is_empty(), "flat frame emitted {out:?}");
        }
        // A flat capture (black screen / capture fault) is not a game frame:
        // the lens must fail closed and report no verdict at all.
        assert!(vision.ml_verdict().is_none(), "flat frame produced a verdict");
        assert!(vision.non_gameplay, "flat frame must latch fail-closed");
    }

    #[test]
    fn ml_alive_hud_gate_requires_white_bottom_health_bar() {
        let len = 3 * ml::HUD_IN_H * ml::HUD_IN_W;
        let plane = ml::HUD_IN_H * ml::HUD_IN_W;
        let mut hud = vec![-1.0f32; len];
        assert!(!ml::alive_hud_present(&hud));

        // White strip across most of the bottom four rows of the ALIVE anchor.
        let top = ml::HUD_IN_H - 4;
        for y in top..ml::HUD_IN_H {
            for x in 20..108 {
                let idx = y * ml::HUD_IN_W + x;
                for c in 0..3 {
                    hud[c * plane + idx] = 1.0;
                }
            }
        }
        assert!(ml::alive_hud_present(&hud));

        // The same white strip in the upper part of the anchor is not the
        // bottom health bar.
        let mut upper = vec![-1.0f32; len];
        for y in 60..64 {
            for x in 20..108 {
                let idx = y * ml::HUD_IN_W + x;
                for c in 0..3 {
                    upper[c * plane + idx] = 1.0;
                }
            }
        }
        assert!(!ml::alive_hud_present(&upper));

        // A narrow bright patch (span < 20%) is not a health bar.
        let mut narrow = vec![-1.0f32; len];
        for y in top..ml::HUD_IN_H {
            for x in 0..10 {
                let idx = y * ml::HUD_IN_W + x;
                for c in 0..3 {
                    narrow[c * plane + idx] = 1.0;
                }
            }
        }
        assert!(!ml::alive_hud_present(&narrow));
    }

    #[test]
    fn ml_preprocess_respects_content_map() {
        // A 640x360 frame whose left half is white and right half is black:
        // without a content map the HUD feed ROI (right side) is dark; with a
        // content map that shifts the window content to the left half, the
        // same capture region must sample the bright pixels.
        let w = 640usize;
        let h = 360usize;
        let mut rgb = vec![0u8; w * h * 3];
        for y in 0..h {
            for x in 0..(w / 2) {
                let p = (y * w + x) * 3;
                rgb[p] = 255;
                rgb[p + 1] = 255;
                rgb[p + 2] = 255;
            }
        }
        let frame = Frame { width: w, height: h, rgb: &rgb };
        let mut fb = vec![0.0f32; 3 * ml::FRAME_IN_H * ml::FRAME_IN_W];
        let mut hb = vec![0.0f32; 3 * ml::HUD_IN_H * ml::HUD_IN_W];
        let mut bb = vec![0.0f32; 3 * ml::BANNER_IN_H * ml::BANNER_IN_W];
        let mut cb = vec![0.0f32; 3 * ml::CENTER_IN_H * ml::CENTER_IN_W];
        ml::preprocess(&frame, None, &mut fb, &mut hb, &mut bb, &mut cb).unwrap();
        // feed ROI sits in the dark right half
        let feed_row = 44 + 12;
        let dark = hb[feed_row * ml::HUD_IN_W + 100];
        assert!(dark < -0.9, "expected dark feed sample, got {dark}");
        // map the window's own canonical space onto the left half of the frame
        let content = ContentMap { x: 0, y: 0, w: 160, h: 180, rotation: 0, flipped: false };
        ml::preprocess(&frame, Some(content), &mut fb, &mut hb, &mut bb, &mut cb).unwrap();
        let bright = hb[feed_row * ml::HUD_IN_W + 100];
        assert!(bright > 0.9, "expected bright mapped feed sample, got {bright}");
    }


    #[test]
    fn ml_preprocess_matches_python_reference() {
        use sha2::{Digest, Sha256};
        let cases: serde_json::Value = serde_json::from_str(include_str!(
            "../../scripts/pubg_ml/preprocess_golden.json"
        )).unwrap();
        for case in cases.as_array().unwrap() {
            let (w, h) = (case["w"].as_u64().unwrap() as usize,
                          case["h"].as_u64().unwrap() as usize);
            let mut rgb = vec![0u8; w * h * 3];
            for y in 0..h {
                for x in 0..w {
                    let i = (y*w+x)*3;
                    rgb[i] = ((7*x+13*y)%256) as u8;
                    rgb[i+1] = ((3*x+29*y)%256) as u8;
                    rgb[i+2] = ((11*x+5*y)%256) as u8;
                }
            }
            let content = case["content"].as_array().map(|v| ContentMap {
                x: v[0].as_i64().unwrap() as i32, y: v[1].as_i64().unwrap() as i32,
                w: v[2].as_i64().unwrap() as i32, h: v[3].as_i64().unwrap() as i32,
                rotation: v[4].as_u64().unwrap() as u16, flipped: v[5].as_bool().unwrap(),
            });
            let mut fb = vec![0.0; 3*ml::FRAME_IN_H*ml::FRAME_IN_W];
            let mut hb = vec![0.0; 3*ml::HUD_IN_H*ml::HUD_IN_W];
            let mut bb = vec![0.0; 3*ml::BANNER_IN_H*ml::BANNER_IN_W];
            let mut cb = vec![0.0; 3*ml::CENTER_IN_H*ml::CENTER_IN_W];
            ml::preprocess(&Frame { width:w, height:h, rgb:&rgb }, content,
                           &mut fb, &mut hb, &mut bb, &mut cb).unwrap();
            for (i, buf) in [&fb, &hb, &bb, &cb].iter().enumerate() {
                let mut hash = Sha256::new();
                for value in buf.iter() { hash.update(value.to_le_bytes()); }
                assert_eq!(format!("{:x}",hash.finalize()), case["sha256"][i].as_str().unwrap(),
                           "{w}x{h} {content:?} tensor {i}");
            }
        }
    }


}
