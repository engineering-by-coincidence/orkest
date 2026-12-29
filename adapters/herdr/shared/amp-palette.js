// Pure Winamp-look palette, design tokens, phosphor presets, and theme/layout recognition.
// Zero `gpui-kit` or `herdr` imports so this module runs directly in Node tests.

export const AMP_THEME_KEY = "ork-amp.theme";
export const AMP_PHOSPHOR_KEY = "ork-amp.phosphor";
export const AMP_PHOSPHOR_AT_KEY = "ork-amp.phosphorAt";
export const AMP_VIS_MODES_KEY = "ork-amp.visModes";
export const AMP_SHADE_AT_KEY = "ork-amp.shadeAt";
export const AMP_EXPAND_AT_KEY = "ork-amp.expandAt";
export const AMP_STREAMING_KEY = "ork-amp.streaming";
export const AMP_USAGE_DOCK_OPEN_KEY = "ork-amp.usageDockOpen";
export const AMP_AGENTS_SORT_KEY = "agents.sort";

export function rgbOf(hex) {
  const clean = typeof hex === "string" && /^#[0-9a-f]{6}/iu.test(hex) ? hex : "#1d222b";
  return [1, 3, 5].map((i) => Number.parseInt(clean.slice(i, i + 2), 16));
}

export function mix(a, b, weight) {
  const ca = rgbOf(a);
  const cb = rgbOf(b);
  return (
    "#" +
    ca.map((v, i) =>
        Math.max(0, Math.min(255, Math.round(v + (cb[i] - v) * weight))).toString(16)
          .padStart(2, "0"),
      ).join("")
  );
}

export function luma(hex) {
  const [r, g, b] = rgbOf(hex).map((c) => {
    const s = c / 255;
    return s <= 0.04045 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function inkOn(hex) {
  const lum = luma(hex);
  return (lum + 0.05) / 0.05 >= 1.05 / (lum + 0.05) ? "#000000" : "#ffffff";
}

export function ampMonoFont(cfg, readShared = null) {
  const raw = cfg?.font_family || cfg?.font;
  const fallback = typeof raw === "string" && raw.trim() ? raw.trim() : "JetBrains Mono";
  if (typeof readShared === "function") {
    const live = readShared(AMP_THEME_KEY);
    if (live?.mono && live.themeKey?.includes(`|${fallback}|`)) return live.mono;
  }
  return fallback;
}

export const AMP_TOKENS = Object.freeze({
  radius: Object.freeze({ sm: 1.5, md: 2 }),
  type: Object.freeze({
    micro: 8.5,
    badge: 9.5,
    section: 10,
    label: 10.5,
    item: 11,
    cardTitle: 11.5,
    heading: 12.5,
  }),
  header: Object.freeze({
    groupHeight: 23,
    usageBarHeight: 34,
    usageDockHeight: 44,
    usageDockExpandedHeight: 300,
    panelBarHeight: 35,
    grooveGap: 2.5,
  }),
  control: Object.freeze({
    compactHeight: 24,
    height: 28,
  }),
  gutter: Object.freeze({
    side: 8,
    panel: 10,
  }),
  row: Object.freeze({
    pxSide: 10,
    pxPanel: 12,
    railWidth: 3,
  }),
  agentRow: Object.freeze({
    iconSlot: 16,
    iconSize: 14,
    iconGap: 7,
    contentInset: 23,
    nameSize: 11,
    taskSize: 10.5,
    taskLineHeight: "15px",
    metaSize: 10,
    badgeSize: 9.5,
    actionHeight: 22,
  }),
  gap: Object.freeze({
    section: 6,
  }),
  badge: Object.freeze({
    px: 4,
  }),
  motion: Object.freeze({
    fast: 140,
    normal: 200,
    slow: 260,
    easing: "ease-out",
    easingInOut: "ease-in-out",
    dockFrames: 12,
    shadeFrames: 8,
  }),
  vis: Object.freeze({
    width: 34,
    height: 14,
    bands: 7,
    modes: Object.freeze(["spectrum", "wave", "vu", "spark", "off"]),
  }),
  phosphor: Object.freeze({
    presets: Object.freeze(["default", "amber", "cyan", "ice"]),
    labels: Object.freeze({ default: "GRN", amber: "GOLD", cyan: "CYAN", ice: "ICE" }),
    titles: Object.freeze({
      default: "Classic Emerald",
      amber: "Hi-Fi Amber",
      cyan: "Pioneer Cyan",
      ice: "Studio White",
    }),
  }),
});

export const AMP_PHOSPHOR_PRESETS = Object.freeze({
  default: null,
  amber: Object.freeze({ phosphor: "#f0a93a", peak: "#ff724c", done: "#f4c96b" }),
  cyan: Object.freeze({ phosphor: "#3be0d6", peak: "#f0b938", done: "#78f0e6" }),
  ice: Object.freeze({ phosphor: "#d6e4f0", peak: "#f0b938", done: "#b6d8e8" }),
});

export function ampThemeKey(t, cfg, phosphor = "default") {
  return [
    t?.chrome,
    t?.surface,
    t?.canvas,
    t?.raised,
    t?.border,
    t?.input,
    t?.working,
    t?.accent,
    t?.done,
    t?.blocked,
    t?.muted,
    t?.foreground,
    t?.selected,
    ampMonoFont(cfg),
    phosphor || "default",
  ].join("|");
}

export function ampPalette(t = {}, phosphorPreset = "default") {
  const chrome = t.chrome || "#1b2029";
  const surface = t.surface || "#202631";
  const raised = t.raised || "#272f3d";
  const canvas = t.canvas || "#151921";
  const border = t.border || "#2e3746";
  const input = t.input || "#090c0f";
  const working = t.working || "#32db82";
  const accent = t.accent || "#ebb336";
  const done = t.done || "#6be86b";
  const blocked = t.blocked || "#ff5d6c";
  const isLight = luma(chrome) > 0.35;
  const override = Object.hasOwn(AMP_PHOSPHOR_PRESETS, phosphorPreset)
    ? AMP_PHOSPHOR_PRESETS[phosphorPreset]
    : null;

  // Recessed VFD/LCD glass always stays deep dark (even on brushed silver receivers).
  const lcdBg = luma(input) < 0.08 ? input : "#080b0f";
  const lcdSlotBg = mix(lcdBg, "#000000", 0.45);
  const basePhosphor = luma(working) < 0.24 ? mix(working, "#80ffe8", 0.46) : working;
  const lcdPhosphor = override?.phosphor ?? basePhosphor;
  const lcdPeak = override?.peak ?? (luma(accent) < 0.24 ? "#f0b938" : accent);
  const lcdMid = mix(lcdPhosphor, lcdPeak, 0.52);
  const lcdDone = override?.done ?? (luma(done) < 0.24 ? mix(done, "#8effa8", 0.42) : done);
  const lcdInkFocus = mix("#eef5f2", lcdPhosphor, 0.16);
  const lcdUnitFocus = mix(lcdPhosphor, "#8ba0a8", 0.54);
  const lcdUnitIdle = mix(lcdUnitFocus, lcdBg, 0.32);

  const barTop = mix(chrome, "#ffffff", isLight ? 0.32 : 0.06);
  const barBot = mix(chrome, "#000000", isLight ? 0.06 : 0.08);
  const faceFocusTop = mix(raised, "#ffffff", isLight ? 0.36 : 0.04);
  const switchBg = isLight ? mix(raised, "#ffffff", 0.25) : mix(surface, chrome, 0.32);

  return {
    isLight,
    barTop,
    barBot,
    faceFocusTop,
    faceFocusBot: isLight ? mix(chrome, "#000000", 0.05) : mix(canvas, chrome, 0.45),
    shadeFocusTop: mix(faceFocusTop, barTop, 0.35),
    faceIdleTop: isLight ? mix(chrome, "#ffffff", 0.14) : mix(canvas, chrome, 0.55),
    faceIdleBot: isLight ? mix(chrome, "#000000", 0.08) : mix(canvas, "#000000", 0.12),
    sheenFocus: isLight ? "#ffffff" : mix(border, "#ffffff", 0.18),
    sheenIdle: isLight ? mix(chrome, "#ffffff", 0.5) : mix(border, chrome, 0.35),
    grooveHiFocus: isLight ? "#ffffff" : mix(border, chrome, 0.15),
    grooveLoFocus: isLight ? mix(border, "#000000", 0.14) : mix(chrome, "#000000", 0.34),
    grooveHiIdle: isLight ? mix(chrome, "#ffffff", 0.5) : mix(border, chrome, 0.48),
    grooveLoIdle: isLight ? mix(border, "#000000", 0.08) : mix(chrome, "#000000", 0.28),
    lcdBg,
    lcdSlotBg,
    vfdGlassTop: mix(lcdBg, lcdPhosphor, 0.025),
    vfdGlassBot: mix(lcdBg, "#000000", 0.22),
    vfdGlassSheen: mix(lcdBg, "#ffffff", 0.045),
    vfdGlassWarmGlow: mix(lcdBg, lcdPhosphor, 0.035),
    vfdCellTop: mix(lcdBg, lcdPhosphor, 0.02),
    vfdCellBot: mix(lcdBg, "#000000", 0.3),
    vfdCellBorder: mix(lcdBg, lcdPhosphor, 0.14),
    vfdCellHoverBorder: mix(lcdBg, lcdPhosphor, 0.34),
    vfdSegmentOff: mix(lcdBg, lcdPhosphor, 0.08),
    lcdInsetDark: isLight ? mix(border, "#000000", 0.34) : "#040608",
    lcdInsetLight: isLight ? "#ffffff" : mix(border, chrome, 0.08),
    lcdInkFocus,
    lcdInkIdle: mix("#8fa0b3", lcdPhosphor, 0.08),
    lcdPhosphor,
    lcdPhosphorDim: mix(lcdPhosphor, lcdBg, 0.42),
    lcdMid,
    lcdPeak,
    lcdDone,
    lcdBlocked: blocked,
    lcdOff: mix(lcdPhosphor, lcdBg, 0.82),
    lcdSlotBorder: mix(lcdPhosphor, lcdBg, 0.72),
    lcdSlotHover: mix(lcdBg, lcdPhosphor, 0.12),
    lcdUnitFocus,
    lcdUnitIdle,
    lcdUnitDim: mix(lcdUnitIdle, lcdBg, 0.25),
    lcdDivider: mix(lcdPhosphor, lcdBg, 0.78),
    lcdWarningBorder: mix(blocked, lcdBg, 0.58),
    lcdQuotaWarnText: mix(lcdPeak, lcdUnitFocus, 0.35),
    lcdQuotaOkText: mix(lcdInkFocus, lcdUnitFocus, 0.45),
    sectionLabel: isLight
      ? mix(t.foreground || "#171d26", t.muted || "#3c4656", 0.35)
      : mix(t.muted || "#b4c0d0", t.foreground || "#eef3f7", 0.22),
    countBg: lcdBg,
    countBorder: isLight ? mix(border, "#000000", 0.15) : mix(border, lcdBg, 0.35),
    rowActiveBg: isLight
      ? mix(t.selected || "#bcc7d6", "#ffffff", 0.3)
      : mix(t.selected || "#233440", canvas, 0.35),
    rowSelectedBg: isLight
      ? mix(t.selected || "#bcc7d6", "#ffffff", 0.16)
      : mix(t.selected || "#233440", "#000000", 0.16),
    rowBevelDark: isLight ? mix(border, "#000000", 0.24) : "#070a0e",
    rowBevelLight: isLight ? "#ffffff" : mix(border, "#ffffff", 0.16),
    rowSubtleBorder: mix(border, chrome, isLight ? 0.45 : 0.55),
    rowActiveBorder: isLight
      ? mix(border, "#000000", 0.1)
      : mix(border, t.selected || "#233440", 0.25),
    rowHoverBorder: isLight ? border : mix(border, chrome, 0.15),
    switchBg,
    switchOnBg: isLight ? mix(chrome, "#000000", 0.09) : mix(canvas, "#000000", 0.22),
    switchBorder: isLight ? border : mix(border, chrome, 0.25),
    groupHeaderBg: isLight ? mix(chrome, "#000000", 0.09) : mix(canvas, lcdBg, 0.42),
    groupHeaderHoverBg: isLight ? mix(chrome, "#000000", 0.14) : mix(canvas, chrome, 0.45),
    groupHeaderBorder: isLight ? mix(border, chrome, 0.2) : mix(border, canvas, 0.45),
    filterOnBg: {
      blocked: mix(lcdBg, blocked, 0.18),
      working: mix(lcdBg, lcdPhosphor, 0.18),
    },
    filterOnHoverBg: {
      blocked: mix(lcdBg, blocked, 0.24),
      working: mix(lcdBg, lcdPhosphor, 0.24),
    },
    stateTintBg: {
      idle: switchBg,
      unknown: switchBg,
      working: mix(lcdBg, working, 0.1),
      blocked: mix(lcdBg, blocked, 0.1),
      done: mix(lcdBg, done, 0.1),
    },
    effortTiers: isLight
      ? ["#576577", "#47586d", "#33455b", "#1b2430", "#08559e", "#924600", "#7120a1", "#00635c"]
      : ["#97a6ba", "#acbcd0", "#c1cfe0", "#d8e4f0", "#8bc5ff", lcdPeak, "#dda6ff", "#68e2cf"],
    ledOff: isLight ? mix(border, "#000000", 0.18) : mix(border, chrome, 0.15),
    cardBg: isLight ? mix(raised, "#ffffff", 0.18) : surface,
    cardBorder: isLight ? border : mix(border, canvas, 0.25),
    cardActiveBg: isLight
      ? mix(t.selected || "#bcc7d6", "#ffffff", 0.26)
      : mix(t.selected || "#233440", canvas, 0.4),
    cardActiveBorder: isLight ? mix(border, "#000000", 0.12) : mix(border, "#ffffff", 0.08),
  };
}

export function resolveAmpPhosphor(readShared) {
  const raw = typeof readShared === "function" ? readShared(AMP_PHOSPHOR_KEY) : null;
  return typeof raw === "string" && Object.hasOwn(AMP_PHOSPHOR_PRESETS, raw) ? raw : "default";
}

// Shared state survives a plugin reload even when the theme name and font stay the same.
function hasEffortColors(theme) {
  return theme?.palette?.effortTiers?.length === 8;
}

export function resolveAmpPalette(t, cfg, readShared = null) {
  const phosphor = resolveAmpPhosphor(readShared);
  if (typeof readShared === "function") {
    const live = readShared(AMP_THEME_KEY);
    if (hasEffortColors(live) && live.themeKey === ampThemeKey(t, cfg, phosphor)) return live.palette;
  }
  return ampPalette(t, phosphor);
}

export function resolveAmpTokens(readShared = null) {
  const live = typeof readShared === "function" ? readShared(AMP_THEME_KEY) : null;
  return live?.tokens || AMP_TOKENS;
}

const themeCache = new Map();
const AMP_TOKENS_SIG = JSON.stringify(AMP_TOKENS);

export function publishAmpTheme(t, cfg, readShared, writeShared) {
  const phosphor = resolveAmpPhosphor(readShared);
  const themeKey = ampThemeKey(t, cfg, phosphor);
  const current = readShared(AMP_THEME_KEY);
  const cached = themeCache.get(themeKey);
  if (cached && current?.sig === cached.sig && hasEffortColors(current)) {
    return cached.result;
  }
  const palette = ampPalette(t, phosphor);
  const mono = ampMonoFont(cfg);
  const tokens = AMP_TOKENS;
  const sig = `${themeKey}::${AMP_TOKENS_SIG}`;
  if (current?.sig !== sig || !hasEffortColors(current)) {
    writeShared(AMP_THEME_KEY, { sig, themeKey, mono, phosphor, palette, tokens });
  }
  const result = { palette, mono, phosphor, tokens };
  themeCache.clear();
  themeCache.set(themeKey, { sig, result });
  return result;
}

export function isAmpThemeName(name) {
  return (
    typeof name === "string" && (name.startsWith("ork-amp-") || name.startsWith("winamp-"))
  );
}

function isAmpModName(name) {
  return (
    typeof name === "string" &&
    (name === "ork-amp" || name.startsWith("ork-amp-") || name.startsWith("amp-"))
  );
}

export function isAmpLayoutActive(root) {
  if (!root || typeof root !== "object") return false;
  if (typeof root.theme === "string") {
    if (isAmpThemeName(root.theme)) return true;
  } else if (root.theme && typeof root.theme === "object") {
    if (isAmpThemeName(root.theme.dark) || isAmpThemeName(root.theme.light)) return true;
  }
  const hasAmp = (node) => {
    if (!node || typeof node !== "object") return false;
    if (
      isAmpModName(node.mod) ||
      isAmpModName(node.content?.mod) ||
      isAmpModName(node.content?.pane?.header?.mod) ||
      isAmpModName(node.content?.pane?.header?.content?.mod)
    ) {
      return true;
    }
    return Array.isArray(node.children) && node.children.some(hasAmp);
  };
  return hasAmp(root);
}
