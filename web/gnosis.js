// A gnosis client: speaks PROTOCOL.md over a WebSocket bridged to `gnosis rpc`.

const COLORS = {
  black: "#000000", red: "#cc0000", green: "#4e9a06", yellow: "#c4a000",
  blue: "#3465a4", magenta: "#75507b", cyan: "#06989a", gray: "#d3d7cf",
  darkgray: "#555753", lightred: "#ef2929", lightgreen: "#8ae234",
  lightyellow: "#fce94f", lightblue: "#729fcf", lightmagenta: "#ad7fa8",
  lightcyan: "#34e2e2", white: "#eeeeec",
};
const SHADES = ["#555753", "#0e4429", "#006d32", "#26a641", "#39d353"];
const GNOSIS_KEYS = [
  ["hjkl", "move"], ["enter", "select"], ["s", "settings"],
  ["c", "config"], ["?", "help"],
];
const DIRECTIONS = {
  h: [-1, 0], j: [0, 1], k: [0, -1], l: [1, 0],
  ArrowLeft: [-1, 0], ArrowDown: [0, 1], ArrowUp: [0, -1], ArrowRight: [1, 0],
};
const PULSE_MILLIS = 1600;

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
  await request("initialize", { protocol: 1 });
  await request("start");
  setInterval(() => {
    if (socket.readyState === WebSocket.OPEN && !queued && !modals && !document.hidden) {
      request("state");
    }
  }, 1000);
};

socket.onclose = () => status("disconnected");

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
  return COLORS[name.toLowerCase()];
}

function focused() {
  return state?.plugins.find((plugin) => plugin.name === focus);
}

function render() {
  if (!state) return;
  document.documentElement.style.setProperty(
    "--accent", color(state.theme.accent) ?? "#ffd73c",
  );
  const tiles = state.plugins.filter((plugin) => plugin.widget);
  if (!tiles.some((plugin) => plugin.name === focus)) {
    focus = tiles[0]?.name ?? null;
    cursor = 0;
  }
  const values = focused()?.widget.lines.flat().filter((span) => span.value);
  cursor = Math.min(cursor, Math.max((values?.length ?? 1) - 1, 0));
  document.getElementById("board").replaceChildren(...tiles.map(tile));
  for (const pre of document.querySelectorAll(".focused pre")) {
    const selected = pre.querySelector(".cursor");
    if (selected) {
      pre.scrollTop = selected.offsetTop - (pre.clientHeight - selected.offsetHeight) / 2;
    }
  }
  const bound = Object.entries(focused()?.keys ?? {})
    .map(([key, binding]) => [key, binding.command]);
  const keys = [...GNOSIS_KEYS.slice(0, 2), ...bound, ...GNOSIS_KEYS.slice(2)];
  document.getElementById("keys").textContent =
    ["gnosis", ...keys.map(([key, desc]) => `${key} ${desc}`)].join(" · ");
}

function tile(plugin) {
  const { title, lines, height } = plugin.widget;
  const isFocused = plugin.name === focus;
  let index = 0;
  const rows = lines.map((line) => {
    const spans = (Array.isArray(line) ? line : [line]).map((span) => {
      const node = spanNode(typeof span === "string" ? { text: span } : span);
      if (span.value !== undefined) {
        const here = index++;
        node.dataset.index = here;
        if (isFocused && here === cursor) reverse(node);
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
  const pre = element("pre", {}, ...rows);
  if (height) pre.style.maxHeight = `calc(var(--line) * ${height})`;
  const node = element(
    "fieldset",
    { className: isFocused ? "tile focused" : "tile" },
    element("legend", { textContent: title }),
    pre,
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
  const node = link
    ? element("a", { href: link, target: "_blank", textContent: text })
    : element("span", { textContent: text || "" });
  if (style) node.className = style;
  if (style === "attention") {
    node.style.color = "var(--accent)";
    node.style.animationDelay = `-${performance.now() % PULSE_MILLIS}ms`;
  }
  if (shade !== undefined) {
    const step = Math.ceil(Math.min(Math.max(shade, 0), 1) * 4);
    node.style.background = SHADES[step];
  }
  if (color(fg)) node.style.color = color(fg);
  if (color(bg)) node.style.background = color(bg);
  return node;
}

function reverse(node) {
  node.classList.add("cursor");
  const { color: fg, background } = node.style;
  node.style.color = background || "var(--bg)";
  node.style.background = fg || "var(--fg)";
}

function selectedValue() {
  const values = focused()?.widget.lines.flat()
    .filter((span) => typeof span === "object" && span.value !== undefined);
  return values?.[cursor]?.value;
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

function move(direction) {
  const from = document.querySelector(".tile.focused");
  if (!from) return;
  const here = (from.querySelector(".cursor") ?? from).getBoundingClientRect();
  const next = nearest(from.querySelectorAll("[data-index]"), here, direction);
  if (next) {
    cursor = Number(next.dataset.index);
    return render();
  }
  const others = [...document.querySelectorAll(".tile")].filter((node) => node !== from);
  const to = nearest(others, from.getBoundingClientRect(), direction);
  if (!to) return;
  const arrival = nearest(to.querySelectorAll("[data-index]"), here, direction);
  focus = to.dataset.plugin;
  cursor = arrival ? Number(arrival.dataset.index) : 0;
  render();
}

document.addEventListener("keydown", (event) => {
  if (modals || !state || event.ctrlKey || event.metaKey) return;
  const key = event.key;
  const binding = focused()?.keys[key];
  if (DIRECTIONS[key]) move(DIRECTIONS[key]);
  else if (key === "Enter") activate();
  else if (key === "s" && focus) request("settings", { plugin: focus });
  else if (key === "c") request("config");
  else if (key === "?") help();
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
      "fieldset",
      {},
      element("legend", { textContent: title }),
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

function choose({ title, prompt, options }) {
  return new Promise((resolve) => {
    let selected = 0;
    const items = options.map((option, index) => {
      const item = element("li", { textContent: option });
      item.onclick = () => done(index);
      return item;
    });
    const draw = () => items.forEach((item, index) =>
      item.classList.toggle("selected", index === selected));
    const close = modal(
      `${title} · ${prompt}`, "jk select · enter choose · esc abort",
      element("ul", {}, ...items),
    );
    const keys = (event) => {
      event.preventDefault();
      event.stopPropagation();
      if (event.key === "Enter") done(selected);
      else if (event.key === "Escape" || event.key === "q") done(null);
      else if (event.key === "j" || event.key === "ArrowDown") selected = Math.min(selected + 1, options.length - 1);
      else if (event.key === "k" || event.key === "ArrowUp") selected = Math.max(selected - 1, 0);
      draw();
    };
    function done(index) {
      document.removeEventListener("keydown", keys, true);
      close();
      resolve(index === null ? null : options[index]);
    }
    document.addEventListener("keydown", keys, true);
    draw();
  });
}

function attach({ title, argv }) {
  if (!window.Terminal) throw new Error("no terminal emulator loaded");
  const host = element("div", { className: "terminal" });
  const close = modal(title, argv.join(" "), host);
  const terminal = new Terminal({
    fontFamily: getComputedStyle(document.body).fontFamily,
    theme: { background: "#101010" },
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
  const plugin = Object.entries(focused()?.keys ?? {})
    .map(([key, binding]) => [key, binding.desc]);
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
