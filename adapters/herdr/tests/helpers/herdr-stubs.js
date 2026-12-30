// Stand-ins for Herdr Desktop's bare `herdr`, `gpui-base`, and `gpui-kit` ESM modules.
// Uses `node:module` `registerHooks` (with `register` fallback) so every mod file loads
// directly in `node --test` without any npm packages or `package.json`.

import * as nodeModule from "node:module";

const DEFAULT_THEME = Object.freeze({
  background: "#111318",
  surface: "#171a21",
  canvas: "#13161c",
  chrome: "#0e1015",
  popover: "#1d212a",
  raised: "#1f2430",
  hover: "#262c3a",
  selected: "#2d3546",
  border: "#2a303d",
  input: "#151820",
  foreground: "#e6eaf2",
  muted: "#9aa3b5",
  dim: "#6e778a",
  accent: "#5aa9ff",
  accent_foreground: "#0b1220",
  solid: "#e6eaf2",
  solid_foreground: "#111318",
  selection: "#2d4f7c",
  working: "#5aa9ff",
  blocked: "#ff6b6b",
  done: "#4fd18b",
  idle: "#7f8799",
  unknown: "#6e778a",
  ansi1: "#ff6b6b",
  ansi2: "#4fd18b",
  ansi3: "#f5c26b",
  ansi4: "#5aa9ff",
  ansi5: "#c792ea",
  ansi6: "#5ce1e6",
});

const storageMap = new Map();
Object.defineProperty(globalThis, "localStorage", {
  value: {
    getItem: (k) => (storageMap.has(String(k)) ? storageMap.get(String(k)) : null),
    setItem: (k, v) => storageMap.set(String(k), String(v)),
    removeItem: (k) => storageMap.delete(String(k)),
    clear: () => storageMap.clear(),
  },
  configurable: true,
  writable: true,
});

const TOGGLE_TOOLTIP_ERROR =
  "`tooltip` is not wired on a Toggle: it needs an element the shell owns the hover listeners " +
  "of, which today is a plain `div`, `h_flex` or `v_flex` and a `Button`. Wrap it and write " +
  "`tooltip` on the wrapper";

function makeElement(tag, elementId = null) {
  const node = { __gpui: true, tag, elementId, attrs: {}, handlers: {}, childrenList: [] };
  const proxy = new Proxy(node, {
    get(target, prop) {
      if (tag === "toggle" && prop === "tooltip") {
        return () => {
          throw new Error(TOGGLE_TOOLTIP_ERROR);
        };
      }
      if (prop === "id") {
        return (nextId) => {
          target.elementId = nextId;
          return proxy;
        };
      }
      if (prop in target) return target[prop];
      if (prop === "then") return undefined;
      if (prop === "when") {
        return (cond, fn) => (cond && typeof fn === "function" ? fn(proxy) || proxy : proxy);
      }
      if (prop === "child") {
        return (item) => {
          if (item !== null && item !== undefined) target.childrenList.push(item);
          return proxy;
        };
      }
      if (prop === "children") {
        return (items) => {
          if (Array.isArray(items)) {
            for (const item of items) {
              if (item !== null && item !== undefined) target.childrenList.push(item);
            }
          }
          return proxy;
        };
      }
      if (String(prop).startsWith("on_")) {
        return (...args) => {
          const key = args.length > 1 ? `${String(prop)}:${args[0]}` : String(prop);
          target.handlers[key] = args.at(-1);
          return proxy;
        };
      }
      return (...args) => {
        target.attrs[String(prop)] = args.length <= 1 ? (args[0] ?? true) : args;
        return proxy;
      };
    },
  });
  return proxy;
}

Object.defineProperty(globalThis, "window", {
  value: {
    paint_path: (_path, bg) => makeElement("paint_path", bg),
  },
  configurable: true,
  writable: true,
});

class InputStateStub {
  constructor(opts = {}) {
    this.placeholder = opts.placeholder || "";
    this._value = "";
    this._listeners = new Map();
  }
  static new(opts) {
    return new InputStateStub(opts);
  }
  value() {
    return this._value;
  }
  set_value(next) {
    this._value = String(next ?? "");
  }
  on(event, fn) {
    const list = this._listeners.get(event) || [];
    list.push(fn);
    this._listeners.set(event, list);
  }
  focus() {}
  release() {}
}

class ScrollHandleStub {
  static new() {
    return new ScrollHandleStub();
  }
  offset() {
    return { x: 0, y: 0 };
  }
  viewport_size() {
    return { width: 640, height: 480 };
  }
  scroll_to_item() {}
  release() {}
}

class ViewStub {
  constructor(props) {
    if (props) this.init?.(props, createMockCx());
  }
}

function defaultLayout() {
  return {
    id: "root",
    traffic_lights: [12, 16],
    children: [
      { id: "sidebar", hidden: false, size: { px: 268 } },
      {
        id: "work",
        children: [
          { id: "sheet-left-margin", hidden: true },
          { id: "panel", hidden: false, children: [{ id: "panel-body", active: "ork" }] },
        ],
      },
    ],
  };
}

const state = {
  homeDir: "/tmp/herdr-test-home",
  appHomeDir: "/tmp/herdr-test-app-home",
  isChecking: true,
  propsValue: {},
  settingsValue: { zoom: 1, reduce_motion: true, font_family: "Menlo" },
  themeValue: { ...DEFAULT_THEME },
  windowValue: null,
  layoutValue: defaultLayout(),
  layoutOptionsValue: { sidebar_button: "rail", helpers: "show" },
  keysList: [],
  machinesList: [],
  updatesValue: { app: { ready: false, available: false, downloading: false }, mode: "auto" },
  spacesList: [],
  panesList: [],
  terminalsList: [],
  agentsList: [],
  focusedValue: null,
  terminalRowsHandler: () => null,
  readTextFileHandler: async () => null,
  execHandler: async () => ({ code: 0, stdout: "{}", stderr: "" }),
  hcHandler: async () => ({ code: 0, stdout: "{}", stderr: "" }),
  pickFolderResult: null,
  sharedMap: new Map(),
  calls: {
    exec: [],
    hc: [],
    run: [],
    notify: [],
    badge: [],
    overlays: [],
    closedOverlays: [],
    agentOrder: [],
    watchedFolders: [],
  },
};

export function setChecking(flag) {
  state.isChecking = Boolean(flag);
}

export function resetHerdrStubs(overrides = {}) {
  globalThis.localStorage.clear();
  state.isChecking = overrides.isChecking ?? true;
  state.propsValue = overrides.props ?? {};
  state.settingsValue = { zoom: 1, reduce_motion: true, font_family: "Menlo", ...overrides.settings };
  state.themeValue = { ...DEFAULT_THEME, ...overrides.theme };
  state.windowValue =
    overrides.window === null
      ? null
      : {
          platform: "macos",
          titlebar: "none",
          buttons: false,
          maximized: false,
          fullscreen: false,
          active: true,
          visible: true,
          ...overrides.window,
        };
  state.layoutValue = overrides.layout ?? defaultLayout();
  state.layoutOptionsValue = { sidebar_button: "rail", helpers: "show", ...overrides.layoutOptions };
  state.keysList = overrides.keys ?? [];
  state.machinesList = overrides.machines ?? [];
  state.updatesValue = overrides.updates ?? {
    app: { ready: false, available: false, downloading: false },
    mode: "auto",
  };
  state.spacesList = overrides.spaces ?? [];
  state.panesList = overrides.panes ?? [];
  state.terminalsList = overrides.terminals ?? [];
  state.agentsList = overrides.agents ?? [];
  state.focusedValue = overrides.focused ?? null;
  state.terminalRowsHandler = overrides.terminalRows ?? (() => null);
  state.readTextFileHandler = overrides.readTextFile ?? (async () => null);
  state.execHandler = overrides.exec ?? (async () => ({ code: 0, stdout: "{}", stderr: "" }));
  state.hcHandler = overrides.hc ?? (async () => ({ code: 0, stdout: "{}", stderr: "" }));
  state.pickFolderResult = overrides.pickFolderResult ?? null;
  state.sharedMap = new Map(Object.entries(overrides.shared || {}));
  state.calls = {
    exec: [],
    hc: [],
    run: [],
    notify: [],
    badge: [],
    overlays: [],
    closedOverlays: [],
    agentOrder: [],
    watchedFolders: [],
  };
}

export function getHerdrCalls() {
  return state.calls;
}

export function setLayout(nextLayout) {
  state.layoutValue = nextLayout;
}

export function getSharedValue(key) {
  return state.sharedMap.get(key);
}

export function createMockCx() {
  const spawned = [];
  const intervals = [];
  const cx = {
    notified: 0,
    stopped: 0,
    clipboard: [],
    openedUrls: [],
    spawned,
    intervals,
    notify() {
      this.notified += 1;
    },
    stop_propagation() {
      this.stopped += 1;
    },
    write_to_clipboard(text) {
      this.clipboard.push(text);
    },
    open_url(url) {
      this.openedUrls.push(url);
    },
    async sleep() {},
    focus_handle() {
      return {
        focused: false,
        focus() {
          this.focused = true;
        },
        is_focused() {
          return this.focused;
        },
        release() {
          this.focused = false;
        },
      };
    },
    spawn(fn) {
      const p = Promise.resolve().then(() => fn(cx));
      spawned.push(p);
      return p;
    },
    timer: {
      after: () => ({ cancel() {} }),
      every: (ms, fn) => {
        const entry = {
          ms,
          fn,
          cancelled: false,
          cancel() {
            this.cancelled = true;
          },
        };
        intervals.push(entry);
        return entry;
      },
    },
  };
  return cx;
}

export function collectElementTexts(root) {
  const out = [];
  const visit = (item) => {
    if (item == null) return;
    if (typeof item === "string" || typeof item === "number") out.push(String(item));
    else if (Array.isArray(item)) for (const sub of item) visit(sub);
    else if (typeof item === "object" && Array.isArray(item.childrenList)) {
      for (const sub of item.childrenList) visit(sub);
    }
  };
  visit(root);
  return out;
}

function makePathBuilder() {
  const b = {
    move_to: () => b,
    line_to: () => b,
    curve_to: () => b,
    close: () => b,
    build: () => ({}),
  };
  return b;
}

globalThis.__HERDR_STUBS__ = {
  herdr: {
    agents: () => state.agentsList,
    appHome: () => state.appHomeDir,
    checking: () => state.isChecking,
    closeOverlay: (id) => (state.calls.closedOverlays.push(id), null),
    exec: async (cmd, args = [], opts = {}) => (
      state.calls.exec.push({ cmd, args, opts }), state.execHandler(cmd, args, opts)
    ),
    focused: () => state.focusedValue,
    hc: async (args = []) => (state.calls.hc.push(args), state.hcHandler(args)),
    home: () => state.homeDir,
    keys: () => state.keysList,
    layout: () => state.layoutValue,
    layoutOptions: () => state.layoutOptionsValue,
    machines: () => state.machinesList,
    nextCommand: () => new Promise(() => {}),
    notify: (n) => (state.calls.notify.push(n), "note-1"),
    openOverlay: (spec) => (state.calls.overlays.push(spec), "overlay-1"),
    panes: () => state.panesList,
    pickFolder: async () => state.pickFolderResult,
    props: () => state.propsValue,
    readTextFile: async (p) => state.readTextFileHandler(p),
    run: (name, args) => (state.calls.run.push({ name, args }), null),
    setAgentOrder: (order) => (state.calls.agentOrder.push(order), null),
    setBadge: (text) => (state.calls.badge.push(text), null),
    setShared: (key, val) => (state.sharedMap.set(key, val), null),
    settings: () => state.settingsValue,
    shared: (key) => state.sharedMap.get(key),
    spaces: () => state.spacesList,
    terminalRows: (t, from, count) => state.terminalRowsHandler(t, from, count),
    terminals: () => state.terminalsList,
    theme: () => state.themeValue,
    updates: () => state.updatesValue,
    watchFolder: (folder) => {
      state.calls.watchedFolders.push(folder);
      return Object.assign(new Promise(() => {}), { cancel() {} });
    },
    window: () => state.windowValue,
  },
  gpuiBase: {
    Button: { new: (id) => makeElement("button", id) },
    Toggle: { new: (id) => makeElement("toggle", id) },
    Input: { new: (s) => makeElement("input", s?.placeholder || "input") },
    InputState: InputStateStub,
    ScrollHandle: ScrollHandleStub,
    h_flex: () => makeElement("h_flex"),
    v_flex: () => makeElement("v_flex"),
  },
  gpuiKit: {
    Background: {
      linear_gradient: (...args) => ({ gradient: args }),
      solid: (color) => ({ solid: color }),
    },
    PathBuilder: {
      fill: () => makePathBuilder(),
      stroke: () => makePathBuilder(),
    },
    View: ViewStub,
    div: () => makeElement("div"),
    image: (src) => makeElement("image", src),
    svg: (src) => makeElement("svg", src),
  },
};

const STUB_URLS = {
  herdr: "herdr-stub:herdr",
  "gpui-base": "herdr-stub:gpuiBase",
  "gpui-kit": "herdr-stub:gpuiKit",
};

const EXPORTS = {
  herdr: [
    "agents", "appHome", "checking", "closeOverlay", "exec", "focused", "hc",
    "home", "keys", "layout", "layoutOptions", "machines", "nextCommand",
    "notify", "openOverlay", "panes", "pickFolder", "props", "readTextFile",
    "run", "setAgentOrder", "setBadge", "setShared", "settings", "shared",
    "spaces", "terminalRows", "terminals", "theme", "updates", "watchFolder",
    "window",
  ],
  gpuiBase: ["Button", "Toggle", "Input", "InputState", "ScrollHandle", "h_flex", "v_flex"],
  gpuiKit: ["Background", "PathBuilder", "View", "div", "image", "svg"],
};

function buildSource(bucket) {
  if (bucket === "herdr") {
    return EXPORTS.herdr
      .map((n) => `export const ${n} = (...a) => globalThis.__HERDR_STUBS__.herdr.${n}(...a);`)
      .join("\n");
  }
  return EXPORTS[bucket]
    .map((n) => `export const ${n} = globalThis.__HERDR_STUBS__.${bucket}.${n};`)
    .join("\n");
}

if (typeof nodeModule.registerHooks === "function") {
  nodeModule.registerHooks({
    resolve(specifier, context, nextResolve) {
      if (Object.hasOwn(STUB_URLS, specifier)) {
        return { url: STUB_URLS[specifier], shortCircuit: true };
      }
      return nextResolve(specifier, context);
    },
    load(url, context, nextLoad) {
      if (url.startsWith("herdr-stub:")) {
        return {
          format: "module",
          shortCircuit: true,
          source: buildSource(url.slice("herdr-stub:".length)),
        };
      }
      return nextLoad(url, context);
    },
  });
} else {
  const code = `
    const STUB_URLS = ${JSON.stringify(STUB_URLS)};
    const EXPORTS = ${JSON.stringify(EXPORTS)};
    ${buildSource.toString()}
    export async function resolve(s, c, next) {
      return Object.hasOwn(STUB_URLS, s) ? { url: STUB_URLS[s], shortCircuit: true } : next(s, c);
    }
    export async function load(u, c, next) {
      return u.startsWith("herdr-stub:")
        ? { format: "module", shortCircuit: true, source: buildSource(u.slice(11)) }
        : next(u, c);
    }
  `;
  nodeModule.register(`data:text/javascript,${encodeURIComponent(code)}`);
}
