// A gnosis client: speaks PROTOCOL.md over a WebSocket bridged to `gnosis rpc`.

const COLORS = [
  "black", "red", "green", "yellow", "blue", "magenta", "cyan", "gray",
  "darkgray", "lightred", "lightgreen", "lightyellow", "lightblue",
  "lightmagenta", "lightcyan", "white",
];
const ACCENTS = {
  black: "#555753", red: "#ef2929", green: "#8ae234", yellow: "#ffd73c",
  blue: "#729fcf", magenta: "#ad7fa8", cyan: "#34e2e2", gray: "#d3d7cf",
};
const GNOSIS_KEYS = [
  ["hjkl", "move"], ["1-9", "jump"], ["enter", "select"], ["s", "settings"],
  ["c", "config"], ["?", "help"],
];
const DIRECTIONS = {
  h: [-1, 0], j: [0, 1], k: [0, -1], l: [1, 0],
  ArrowLeft: [-1, 0], ArrowDown: [0, 1], ArrowUp: [0, -1], ArrowRight: [1, 0],
};
const PULSE_MILLIS = 1600;
const QUADRANTS = "▘▝▀▖▌▞▛▗▚▐▜▄▙▟█";
const MOSAIC = /([▀▄█▌▐▖-▟\u{1fb00}-\u{1fb3b}])/u;
const MAX_CHARS = 200;

const socket = new WebSocket(
  new URLSearchParams(location.search).get("ws") ?? "ws://127.0.0.1:7777",
);
const waiting = new Map();
let nextId = 1;
let state = null;
let focus = null;
let cursor = 0;
let queue = Promise.resolve();
let queued = 0;
let modals = 0;
let attached = null;
let picker = null;

function send(message) {
  socket.send(JSON.stringify({ jsonrpc: "2.0", ...message }));
}

function call(method, params = {}) {
  const id = nextId++;
  send({ id, method, params });
  return new Promise((resolve, reject) => waiting.set(id, { resolve, reject }));
}

// Requests wait their turn: the host takes one at a time.
function request(method, params) {
  queued++;
  queue = queue.then(() => perform(method, params)).finally(() => queued--);
  return queue;
}

async function perform(method, params) {
  try {
    const result = await call(method, params);
    if (result.outcome) report(result);
    state = result.state ?? result;
    render();
  } catch (error) {
    status(error.message);
  }
}

function report({ outcome, output, error }) {
  if (outcome === "failed") status(error.split("\n")[0]);
  else if (outcome === "cancelled") status("cancelled");
  else status(output.join(" · "));
}

function status(text) {
  document.getElementById("status").textContent = text;
}

socket.onopen = async () => {
  connected(true);
  await request("initialize", { protocol: 1 });
  await request("start");
  setInterval(() => {
    if (socket.readyState === WebSocket.OPEN && !queued && !modals && !document.hidden) {
      request("state");
    }
  }, 1000);
};

socket.onclose = () => {
  connected(false);
  status("disconnected");
};

function connected(up) {
  const light = document.getElementById("connection");
  light.classList.toggle("down", !up);
  light.title = up ? "connected" : "disconnected";
}

function savedTheme() {
  try {
    return localStorage.getItem("theme");
  } catch {
    return null;
  }
}

function applyTheme(theme) {
  document.documentElement.dataset.theme = theme;
  try {
    localStorage.setItem("theme", theme);
  } catch {}
}

applyTheme(savedTheme() ?? (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark"));
document.getElementById("theme").onclick = (event) => {
  event.currentTarget.blur();
  applyTheme(document.documentElement.dataset.theme === "light" ? "dark" : "light");
};
document.getElementById("date").textContent = new Date().toLocaleDateString(
  undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" },
);
addEventListener("resize", () => render());
document.fonts.ready.then(() => render());

socket.onmessage = async ({ data }) => {
  const message = JSON.parse(data);
  if (message.method && message.id !== undefined) return answer(message);
  if (message.method) return notified(message);
  const pending = waiting.get(message.id);
  waiting.delete(message.id);
  if (message.error) pending?.reject(message.error);
  else pending?.resolve(message.result);
};

async function answer({ id, method, params }) {
  const handler = { ask, choose, attach }[method];
  try {
    if (!handler) throw new Error(`no method ${method}`);
    send({ id, result: await handler(params) });
  } catch (error) {
    send({ id, error: { code: -32601, message: error.message } });
  }
}

function notified({ method, params }) {
  if (!attached) return;
  if (method === "output") attached.terminal.write(params.data);
  if (method === "exit") {
    attached.terminal.dispose();
    attached.close();
    attached = null;
  }
}

function element(tag, attributes = {}, ...children) {
  const node = document.createElement(tag);
  Object.assign(node, attributes);
  node.append(...children);
  return node;
}

function color(name) {
  if (!name) return undefined;
  if (/^#[0-9a-f]{6}$/i.test(name)) return name;
  const known = name.toLowerCase();
  return COLORS.includes(known) ? `var(--c-${known})` : undefined;
}

function focused() {
  return state?.plugins.find((plugin) => plugin.name === focus);
}

function render() {
  if (!state) return;
  const accent = state.theme.accent?.toLowerCase();
  document.documentElement.style.setProperty(
    "--accent", ACCENTS[accent] ?? (/^#[0-9a-f]{6}$/.test(accent) ? accent : "#ffd73c"),
  );
  const tiles = state.plugins.filter((plugin) => plugin.widget);
  if (!tiles.some((plugin) => plugin.name === focus)) {
    focus = tiles[0]?.name ?? null;
    cursor = 0;
  }
  const values = focused()?.widget.lines.flat().filter((span) => span.value);
  cursor = Math.min(cursor, Math.max((values?.length ?? 1) - 1, 0));
  const board = document.getElementById("board");
  board.replaceChildren(...tiles.map(tile));
  layout(board);
  for (const pre of document.querySelectorAll(".focused pre")) {
    const selected = pre.querySelector(".cursor");
    if (selected) {
      pre.scrollTop = Math.floor(selected.offsetTop / pre.clientHeight) * pre.clientHeight;
    }
  }
  const bound = bindings().map(([key, binding]) => [key, binding.command]);
  const keys = [...GNOSIS_KEYS.slice(0, 3), ...bound, ...GNOSIS_KEYS.slice(3)];
  document.getElementById("keys").replaceChildren(...keys.map(([key, desc]) =>
    element("span", {}, element("kbd", { textContent: key }), desc)));
}

// Masonry: the most columns that fit in MAX_CHARS, each as wide as
// its widest card, centered.
function layout(board) {
  const cards = [...board.children];
  if (!cards.length) return;
  const style = getComputedStyle(board);
  const gap = parseFloat(style.getPropertyValue("--gap"));
  const [left, right] = [parseFloat(style.paddingLeft), parseFloat(style.paddingRight)];
  const top = parseFloat(style.paddingTop);
  const room = board.clientWidth - left - right;
  const limit = Math.min(room, charWidth() * MAX_CHARS);
  const widths = cards.map((card) => card.offsetWidth);
  const heights = cards.map((card) => card.offsetHeight);
  let stack;
  for (let count = cards.length; count >= 1; count--) {
    stack = masonry(widths, heights, count, gap);
    if (totalWidth(stack.columns, gap) <= limit) break;
  }
  const width = Math.min(totalWidth(stack.columns, gap), room);
  document.documentElement.style.setProperty("--board-width", `${width}px`);
  const tallest = Math.max(...stack.columns.map((column) => column.height));
  const lefts = [];
  let x = left + (room - width) / 2;
  for (const column of stack.columns) {
    lefts.push(x);
    x += column.width + gap;
  }
  cards.forEach((card, index) => {
    const [column, y] = stack.placed[index];
    const { width } = stack.columns[column];
    card.style.width = `${Math.min(width, room)}px`;
    card.style.left = `${lefts[column]}px`;
    card.style.top = `${top + y}px`;
  });
  board.style.height = `${top + tallest - gap + parseFloat(style.paddingBottom)}px`;
}

// Each card, in order, drops into the shortest of `count` columns.
function masonry(widths, heights, count, gap) {
  const columns = Array.from({ length: count }, () => ({ width: 0, height: 0 }));
  const placed = widths.map((width, index) => {
    const shortest = columns.reduce((best, column) => column.height < best.height ? column : best);
    const y = shortest.height;
    shortest.height += heights[index] + gap;
    shortest.width = Math.max(shortest.width, width);
    return [columns.indexOf(shortest), y];
  });
  return { columns, placed };
}

function totalWidth(columns, gap) {
  return columns.reduce((sum, column) => sum + column.width, gap * (columns.length - 1));
}

function charWidth() {
  const probe = element("pre", { textContent: "0".repeat(10) });
  probe.style.cssText = "position:absolute;visibility:hidden;margin:0;font:inherit";
  document.body.append(probe);
  const width = probe.getBoundingClientRect().width / 10;
  probe.remove();
  return width;
}

function tile(plugin) {
  const { title, lines, height } = plugin.widget;
  const isFocused = plugin.name === focus;
  let index = 0;
  let cursorRow = 0;
  const rows = lines.map((line, row) => {
    const spans = (Array.isArray(line) ? line : [line]).map((span) => {
      const node = spanNode(typeof span === "string" ? { text: span } : span);
      if (span.value !== undefined) {
        const here = index++;
        node.dataset.index = here;
        if (isFocused && here === cursor) {
          node.classList.add("cursor");
          cursorRow = row;
        }
        node.onclick = (event) => {
          event.stopPropagation();
          if (isFocused && here === cursor) return activate();
          focus = plugin.name;
          cursor = here;
          render();
        };
      }
      return node;
    });
    return element("div", {}, ...spans);
  });
  const pages = height ? Math.ceil(rows.length / height) : 1;
  while (rows.length < pages * height) rows.push(element("div", {}, " "));
  const pre = element("pre", {}, ...rows);
  if (height) pre.style.maxHeight = `calc(var(--line) * ${height})`;
  const page = pages > 1
    ? [element("div", { className: "page", textContent: `${Math.floor(cursorRow / height) + 1}/${pages}` })]
    : [];
  const [name, ...meta] = title.split(" · ");
  const node = element(
    "section",
    { className: isFocused ? "tile focused" : "tile" },
    element(
      "header", {},
      element(
        "h2", {},
        ...(plugin.hotkey ? [element("span", { className: "hotkey", textContent: plugin.hotkey })] : []),
        name || plugin.name,
      ),
      element("span", { className: "meta", textContent: meta.join(" · ") }),
    ),
    pre,
    ...page,
  );
  node.dataset.plugin = plugin.name;
  node.onclick = () => {
    focus = plugin.name;
    cursor = 0;
    render();
  };
  return node;
}

function spanNode({ text, link, style, shade, fg, bg }) {
  const glyphs = (text || "").split(MOSAIC)
    .map((part, index) => index % 2 ? mosaic(part) : part)
    .filter((part) => part !== "");
  const node = link
    ? element("a", { href: link, target: "_blank" }, ...glyphs)
    : element("span", {}, ...glyphs);
  if (style) node.className = style;
  if (style === "attention") {
    node.style.animationDelay = `-${performance.now() % PULSE_MILLIS}ms`;
  }
  if (shade !== undefined) {
    const step = Math.ceil(Math.min(Math.max(shade, 0), 1) * 4);
    node.classList.add("shaded");
    node.style.background = `var(--shade-${step})`;
  }
  if (color(fg)) node.style.color = color(fg);
  if (color(bg)) node.style.background = color(bg);
  return node;
}

// Block and sextant characters, drawn as masks so they tile like a
// terminal's instead of falling back to a font with other metrics.
const masks = new Map();

function mosaic(char) {
  if (!masks.has(char)) masks.set(char, mask(...cells(char)));
  const node = element("span", { className: "mosaic" });
  node.style.maskImage = masks.get(char);
  return node;
}

function cells(char) {
  const quadrant = QUADRANTS.indexOf(char);
  if (quadrant >= 0) return [quadrant + 1, 2];
  const code = char.codePointAt(0) - 0x1fb00;
  return [code + 1 + (code >= 20) + (code >= 40), 3];
}

function mask(bits, rows) {
  const rects = [];
  for (let cell = 0; cell < rows * 2; cell++) {
    if (bits & (1 << cell)) {
      rects.push(`<rect x='${cell % 2}' y='${cell >> 1}' width='1' height='1'/>`);
    }
  }
  const svg = `<svg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 2 ${rows}' `
    + `preserveAspectRatio='none' shape-rendering='crispEdges'>${rects.join("")}</svg>`;
  return `url("data:image/svg+xml,${encodeURIComponent(svg)}")`;
}

function selectedValue() {
  const values = focused()?.widget.lines.flat()
    .filter((span) => typeof span === "object" && span.value !== undefined);
  return values?.[cursor]?.value;
}

// The focused plugin's keys, then every plugin's global ones.
function bindings() {
  const local = Object.entries(focused()?.keys ?? {}).filter(([, binding]) => !binding.global);
  const global = state.plugins.flatMap((plugin) =>
    Object.entries(plugin.keys).filter(([, binding]) => binding.global));
  return [...local, ...global];
}

function globalKey(key) {
  const plugin = state.plugins.find((plugin) => plugin.keys[key]?.global);
  return plugin && { plugin: plugin.name, command: plugin.keys[key].command };
}

function activate() {
  if (!focus) return;
  const item = selectedValue();
  request("launch", { plugin: focus, call: "activate", item });
}

function command(name) {
  const value = selectedValue();
  request("launch", {
    plugin: focus, call: "command", name, args: value === undefined ? [] : [value],
  });
}

// Nearest of `nodes` from `origin` heading `[dx, dy]`, favoring the
// line of travel.
function nearest(nodes, origin, [dx, dy]) {
  const middle = (rect) => [rect.left + rect.width / 2, rect.top + rect.height / 2];
  const [ox, oy] = middle(origin);
  let best = null;
  let bestScore = Infinity;
  for (const node of nodes) {
    const [x, y] = middle(node.getBoundingClientRect());
    const along = (x - ox) * dx + (y - oy) * dy;
    const across = Math.abs((x - ox) * dy + (y - oy) * dx);
    const score = along + 2 * across;
    if (along > 1 && score < bestScore) {
      best = node;
      bestScore = score;
    }
  }
  return best;
}

// The nodes not scrolled out of their tile's view.
function shown(nodes) {
  return [...nodes].filter((node) => {
    const view = node.closest("pre").getBoundingClientRect();
    const box = node.getBoundingClientRect();
    return box.top >= view.top && box.bottom <= view.bottom + 1;
  });
}

function move(direction) {
  const from = document.querySelector(".tile.focused");
  if (!from) return;
  const here = (from.querySelector(".cursor") ?? from).getBoundingClientRect();
  const sameRow = (node) => {
    const box = node.getBoundingClientRect();
    return box.top < here.bottom && here.top < box.bottom;
  };
  const spans = [...from.querySelectorAll("[data-index]")];
  const next = nearest(direction[0] ? spans.filter(sameRow) : spans, here, direction);
  if (next) {
    cursor = Number(next.dataset.index);
    return render();
  }
  const others = [...document.querySelectorAll(".tile")].filter((node) => node !== from);
  const to = nearest(others, from.getBoundingClientRect(), direction);
  if (!to) return;
  const arrival = nearest(shown(to.querySelectorAll("[data-index]")), here, direction);
  focus = to.dataset.plugin;
  cursor = arrival ? Number(arrival.dataset.index) : 0;
  render();
}

document.addEventListener("keydown", (event) => {
  if (modals || !state || event.ctrlKey || event.metaKey) return;
  const key = event.key;
  const binding = focused()?.keys[key];
  const global = globalKey(key);
  const jump = state.plugins.find((plugin) => plugin.hotkey === key && plugin.widget);
  if (DIRECTIONS[key]) move(DIRECTIONS[key]);
  else if (jump) {
    focus = jump.name;
    cursor = 0;
    render();
  }
  else if (key === "Enter") activate();
  else if (key === "s" && focus) request("settings", { plugin: focus });
  else if (key === "c") request("config");
  else if (key === "?") help();
  else if (global) request("launch", { plugin: global.plugin, call: "command", name: global.command, args: [] });
  else if (binding && !state.reserved_keys.includes(key)) command(binding.command);
  else return;
  event.preventDefault();
});

function modal(title, hint, ...body) {
  modals++;
  const box = element(
    "div",
    { className: "modal" },
    element(
      "section",
      {},
      element("h2", { textContent: title }),
      ...body,
      element("div", { className: "hint", textContent: hint }),
    ),
  );
  document.body.append(box);
  return () => {
    box.remove();
    modals--;
  };
}

function ask({ title, question }) {
  return new Promise((resolve) => {
    const input = element("input", { autocomplete: "off" });
    const close = modal(
      title, "enter answer · esc abort",
      element("pre", { textContent: question }), input,
    );
    input.onkeydown = (event) => {
      event.stopPropagation();
      if (event.key !== "Enter" && event.key !== "Escape") return;
      event.preventDefault();
      close();
      resolve(event.key === "Enter" ? input.value : null);
    };
    input.focus();
  });
}

// One picker stays open while the host answers each query with fresh
// options. Typing runs ahead of the host, which is asked again until
// it has caught up with the input.
function choose({ title, prompt, query, options }) {
  picker ??= openPicker(title, prompt);
  return new Promise((resolve) => {
    if (picker.cancelled) {
      picker = null;
      return resolve(null);
    }
    picker.resolve = resolve;
    if (picker.input.value !== query) picker.reply({ query: picker.input.value });
    else picker.show(options);
  });
}

function openPicker(title, prompt) {
  const input = element("input", { autocomplete: "off" });
  const list = element("ul");
  const close = modal(
    `${title} · ${prompt}`, "type to search · ↑↓ select · enter choose · esc abort",
    input, list,
  );
  let options = [];
  let selected = 0;
  const self = {
    input,
    resolve: null,
    cancelled: false,
    show(next) {
      options = next;
      selected = 0;
      draw();
    },
    reply(value) {
      const resolve = self.resolve;
      self.resolve = null;
      resolve(value);
    },
  };
  const draw = () => {
    list.replaceChildren(...options.map((option, index) => {
      const item = element("li", { textContent: option });
      item.classList.toggle("selected", index === selected);
      item.onclick = () => {
        selected = index;
        pick();
      };
      return item;
    }));
    list.children[selected]?.scrollIntoView({ block: "nearest" });
  };
  const pick = () => {
    if (!self.resolve || options[selected] === undefined) return;
    close();
    picker = null;
    self.reply(options[selected]);
  };
  input.oninput = () => {
    if (self.resolve) self.reply({ query: input.value });
  };
  input.onkeydown = (event) => {
    event.stopPropagation();
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key]
      ?? (event.ctrlKey ? { n: 1, j: 1, p: -1, k: -1 }[event.key] : undefined);
    if (step) {
      selected = Math.min(Math.max(selected + step, 0), Math.max(options.length - 1, 0));
      draw();
    } else if (event.key === "Enter") pick();
    else if (event.key === "Escape") {
      close();
      if (!self.resolve) self.cancelled = true;
      else {
        picker = null;
        self.reply(null);
      }
    } else return;
    event.preventDefault();
  };
  input.focus();
  return self;
}

function attach({ title, argv }) {
  if (!window.Terminal) throw new Error("no terminal emulator loaded");
  const host = element("div", { className: "terminal" });
  const close = modal(title, argv.join(" "), host);
  const style = getComputedStyle(document.documentElement);
  const terminal = new Terminal({
    fontFamily: getComputedStyle(document.body).fontFamily,
    theme: {
      background: style.getPropertyValue("--card"),
      foreground: style.getPropertyValue("--fg"),
      cursor: style.getPropertyValue("--accent"),
    },
  });
  const fit = new FitAddon.FitAddon();
  terminal.loadAddon(fit);
  terminal.open(host);
  fit.fit();
  terminal.onData((data) => send({ method: "input", params: { data } }));
  terminal.onResize(({ rows, cols }) => send({ method: "resize", params: { rows, cols } }));
  terminal.focus();
  attached = { terminal, close };
  return { rows: terminal.rows, cols: terminal.cols };
}

function help() {
  const plugin = bindings().map(([key, binding]) => [key, binding.desc]);
  const rows = [...plugin, ...(plugin.length ? [["", ""]] : []), ...GNOSIS_KEYS]
    .map(([key, desc]) => element(
      "tr", {},
      element("td", { textContent: key }),
      element("td", { textContent: desc }),
    ));
  const close = modal(
    focused()?.widget.title ?? "gnosis", "any key closes",
    element("table", { className: "keys" }, ...rows),
  );
  const dismiss = (event) => {
    event.preventDefault();
    event.stopPropagation();
    document.removeEventListener("keydown", dismiss, true);
    close();
  };
  document.addEventListener("keydown", dismiss, true);
}
