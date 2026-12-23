"use strict";

const KEPT = "coldplate-password";
const PAGES = ["sensors", "fans", "profiles", "global"];
const HISTORY = 600;
const QUIET_FOR = 40000;
const STALE_FOR = 3000;
const AWAY_FOR = 10000;
const START = JSON.parse(document.getElementById("start").textContent);
const CURRENT_TOP = 2000;

const S = {
  password: "",
  session: { name: START.session, count: 0 },
  topics: {},
  history: [],
  page: "fans",
  fan: 0,
  point: 0,
  sensor: "",
  global: 0,
  renaming: 0,
  factors: false,
  auto: null,
  flowPick: null,
  dragging: null,
  asking: 0,
  answer: null,
  owed: false,
  online: false,
  lives: [],
  listening: 0,
  heard: 0,
  stop: null,
  retry: null,
};

function $(id) {
  return document.getElementById(id);
}

function fill(text, values) {
  let next = 0;
  return text.replace(/\{(\d*)\}/g, (whole, index) => {
    const value = values[index === "" ? next++ : Number(index)];
    return value === undefined ? whole : String(value);
  });
}

function tr(text) {
  return START.texts[text] || text;
}

function trf(text, ...values) {
  return fill(START.texts[text] || text, values);
}

function trc(context, text) {
  return START.contexts[context + "\u0004" + text] || text;
}

function h(tag, attributes, ...children) {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes || {})) {
    if (value === false || value === null || value === undefined) {
      continue;
    }
    if (name === "class") {
      element.className = value;
    } else if (name.startsWith("on")) {
      element.addEventListener(name.slice(2), value);
    } else if (name === "value" || name === "disabled" || name === "selected" || name === "hidden") {
      element[name] = value;
    } else {
      element.setAttribute(name, value === true ? "" : value);
    }
  }
  for (const child of children.flat(Infinity)) {
    if (child !== null && child !== undefined && child !== false) {
      element.append(child);
    }
  }
  return element;
}

function svg(tag, attributes, ...children) {
  const element = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [name, value] of Object.entries(attributes || {})) {
    if (name.startsWith("on")) {
      element.addEventListener(name.slice(2), value);
    } else if (value !== null && value !== undefined && value !== false) {
      element.setAttribute(name, value);
    }
  }
  for (const child of children.flat(Infinity)) {
    if (child !== null && child !== undefined && child !== false) {
      element.append(child);
    }
  }
  return element;
}

function icon(name, path) {
  const data = path || START.icons[name];
  if (!data) {
    return null;
  }
  return svg("svg", { class: "icon", viewBox: "0 0 24 24", "aria-hidden": "true" }, svg("path", { d: data, "fill-rule": "evenodd" }));
}

function fixed(raw, scale, decimals) {
  return (raw / scale).toFixed(decimals);
}

function live(get) {
  const element = h("span");
  const show = () => {
    const text = get();
    element.textContent = text === undefined || text === null ? "" : String(text);
  };
  S.lives.push(show);
  show();
  return element;
}

function toast(text, problem) {
  const element = h("div", { class: problem ? "toast problem" : "toast" }, text);
  $("toasts").append(element);
  setTimeout(() => element.remove(), problem ? 7000 : 3500);
}

function closeDialog(confirmed = false) {
  $("dialog").hidden = true;
  $("dialog").replaceChildren();
  if (S.answer) {
    S.answer(confirmed);
    S.answer = null;
  }
}

function question(title, lines, confirm) {
  closeDialog();
  const cancel = h("button", { class: "button", type: "button", onclick: () => closeDialog() }, tr("Cancel"));
  const go = h(
    "button",
    {
      class: "button accent",
      type: "button",
      onclick: () => closeDialog(true),
    },
    confirm,
  );
  const box = h(
    "div",
    { class: "dialog", role: "alertdialog", "aria-modal": "true", "aria-label": title },
    h("h2", null, title),
    h("ul", null, lines.map((line) => h("li", null, line))),
    h("div", { class: "buttons" }, cancel, go),
  );
  $("dialog").replaceChildren(box);
  $("dialog").hidden = false;
  cancel.focus();
  return new Promise((resolve) => {
    S.answer = resolve;
  });
}

const ROUND = new Uint32Array([
  0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
  0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
  0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
  0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
  0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
  0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
  0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
  0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

function sha256(bytes) {
  const turned = (word, by) => (word >>> by) | (word << (32 - by));
  const state = new Uint32Array([0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19]);
  const padded = new Uint8Array((((bytes.length + 8) >> 6) + 1) << 6);
  padded.set(bytes);
  padded[bytes.length] = 0x80;
  const view = new DataView(padded.buffer);
  view.setUint32(padded.length - 8, Math.floor(bytes.length / 0x20000000));
  view.setUint32(padded.length - 4, (bytes.length << 3) >>> 0);
  const words = new Uint32Array(64);
  for (let block = 0; block < padded.length; block += 64) {
    for (let at = 0; at < 16; at += 1) {
      words[at] = view.getUint32(block + 4 * at);
    }
    for (let at = 16; at < 64; at += 1) {
      const early = words[at - 15];
      const late = words[at - 2];
      words[at] =
        words[at - 16] +
        (turned(early, 7) ^ turned(early, 18) ^ (early >>> 3)) +
        words[at - 7] +
        (turned(late, 17) ^ turned(late, 19) ^ (late >>> 10));
    }
    let [a, b, c, d, e, f, g, h] = state;
    for (let at = 0; at < 64; at += 1) {
      const first = (h + (turned(e, 6) ^ turned(e, 11) ^ turned(e, 25)) + ((e & f) ^ (~e & g)) + ROUND[at] + words[at]) >>> 0;
      const second = ((turned(a, 2) ^ turned(a, 13) ^ turned(a, 22)) + ((a & b) ^ (a & c) ^ (b & c))) >>> 0;
      h = g;
      g = f;
      f = e;
      e = (d + first) >>> 0;
      d = c;
      c = b;
      b = a;
      a = (first + second) >>> 0;
    }
    [a, b, c, d, e, f, g, h].forEach((word, at) => {
      state[at] += word;
    });
  }
  const hash = new Uint8Array(32);
  state.forEach((word, at) => new DataView(hash.buffer).setUint32(4 * at, word));
  return hash;
}

function joined(first, second) {
  const both = new Uint8Array(first.length + second.length);
  both.set(first);
  both.set(second, first.length);
  return both;
}

function signature(password, message) {
  const text = new TextEncoder();
  let key = text.encode(password);
  if (key.length > 64) {
    key = sha256(key);
  }
  const inner = new Uint8Array(64).fill(0x36);
  const outer = new Uint8Array(64).fill(0x5c);
  key.forEach((byte, at) => {
    inner[at] ^= byte;
    outer[at] ^= byte;
  });
  const signed = sha256(joined(outer, sha256(joined(inner, text.encode(message)))));
  return [...signed].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

function session() {
  if (!S.session) {
    S.session = fetch("/begin", { method: "POST", cache: "no-store" })
      .then((response) => response.json())
      .then((begun) => ({ name: begun.session, count: 0 }));
    S.session.catch(() => {
      S.session = null;
    });
  }
  return S.session;
}

async function call(method, path, body, signal) {
  for (let turn = 0; ; turn += 1) {
    const now = await session();
    now.count += 1;
    const signed = signature(S.password, [now.name, now.count, method, path, body].join("\n"));
    const sent = { method, cache: "no-store", signal, headers: { Authorization: `Coldplate ${now.name}.${now.count}.${signed}` } };
    if (method !== "GET") {
      sent.body = body;
      sent.headers["Content-Type"] = "application/json";
    }
    const response = await fetch(path, sent);
    if (response.status !== 401 || turn > 0) {
      return response;
    }
    const refused = await response.json().catch(() => ({}));
    if (refused.session !== false) {
      return new Response("{}", { status: 401 });
    }
    S.session = null;
  }
}

async function ask(body) {
  S.asking += 1;
  let answer = null;
  try {
    const response = await call("POST", "/ask", JSON.stringify(body));
    if (response.status === 401) {
      signOut(tr("The password is no longer right."));
      return null;
    }
    answer = await response.json();
  } catch (error) {
    answer = { ok: false, error: tr("No connection to the Coldplate service.") };
  } finally {
    setTimeout(() => {
      S.asking -= 1;
      S.owed = true;
      render();
    }, 150);
  }
  if (answer.unmark && answer.question && answer.question.length) {
    const confirmed = await question(
      // i18n: the heading of a question before a fan output stops being taken for a pump; what loses protection follows
      tr("Stop protecting this output as a pump?"),
      answer.question,
      // i18n: a button: stop taking a fan output for a pump after the question named what loses protection
      tr("Stop Protecting"),
    );
    return confirmed ? ask({ ...body, unmark: answer.unmark }) : answer;
  }
  if (answer.review) {
    const confirmed = await question(
      answer.pump_edit ? tr("Review the Pump Change") : tr("This change would act on the signal output at once."),
      answer.review,
      tr("Change Anyway"),
    );
    if (!confirmed) {
      return answer;
    }
    return answer.pump_edit ? ask({ ...body, pump_edit: answer.pump_edit }) : ask({ ...body, alarm_edit: answer.alarm_edit });
  }
  if (answer.question && answer.question.length) {
    if (answer.switches === null || answer.switches === undefined) {
      toast(tr("Reload the web page and review the change again."), true);
      return answer;
    }
    const confirmed = await question(tr("This profile would act on the signal output at once."), answer.question, tr("Switch Anyway"));
    return confirmed ? ask({ ...body, "alarm-now": true }) : answer;
  }
  if (!answer.ok) {
    toast(answer.error || tr("Coldplate's service did not answer."), true);
  }
  return answer;
}

function busy() {
  const active = document.activeElement;
  const typing = active && $("main").contains(active) && /^(INPUT|SELECT)$/.test(active.tagName);
  return Boolean(S.dragging) || S.asking > 0 || typing;
}

function parse(text) {
  const number = Number(String(text).trim().replace(",", "."));
  return Number.isFinite(number) ? number : null;
}

function numberInput(options) {
  const { value, scale = 1, decimals = 0, min = 0, max, unit, label, send } = options;
  const input = h("input", {
    class: "num",
    type: "text",
    inputmode: min < 0 ? "text" : "decimal",
    autocomplete: "off",
    "aria-label": label,
    value: fixed(value, scale, decimals),
    onkeydown: (event) => {
      if (event.key === "Enter") {
        input.blur();
      }
    },
    onchange: () => {
      const typed = parse(input.value);
      if (typed === null) {
        input.value = fixed(value, scale, decimals);
        return;
      }
      const raw = Math.min(max, Math.max(min, Math.round(typed * scale)));
      input.value = fixed(raw, scale, decimals);
      send(raw);
    },
  });
  return h("span", { class: "number" }, input, unit ? h("span", { class: "unit" }, unit) : null);
}

function setting(label, control) {
  return [h("span", { class: "label" }, label), control];
}

function numberSetting(label, options) {
  return setting(label, numberInput({ ...options, label }));
}

function textSetting(label, value, most, send) {
  const input = h("input", {
    class: "name",
    type: "text",
    maxlength: most,
    autocomplete: "off",
    "aria-label": label,
    value,
    onkeydown: (event) => {
      if (event.key === "Enter") {
        input.blur();
      }
    },
    onchange: () => send(input.value.trim()),
  });
  return h("div", { class: "set wide" }, h("span", { class: "label small dim" }, label), input);
}

function select(label, options, chosen, send) {
  const element = h(
    "select",
    {
      class: "full",
      "aria-label": label,
      onchange: () => {
        const value = element.value;
        element.blur();
        send(value);
      },
    },
    options.map(([value, text]) => h("option", { value: String(value), selected: String(value) === String(chosen) }, text)),
  );
  return element;
}

function selectSetting(label, options, chosen, send) {
  return h("div", { class: "set wide" }, h("span", { class: "label small dim" }, label), select(label, options, chosen, send));
}

function toggle(label, on, send) {
  return h("button", { class: "switch", type: "button", role: "switch", "aria-checked": String(on), onclick: () => send(!on) }, label);
}

function note(text, kind) {
  return h("div", { class: "note" + (kind ? " " + kind : "") }, kind === "warning" ? icon("warning") : null, h("span", null, text));
}

function panel(title, ...body) {
  return h("section", { class: "panel" }, h("h2", null, title), h("div", { class: "panel-body" }, body));
}

function button(text, send, accent) {
  return h("button", { class: accent ? "button accent" : "button", type: "button", onclick: send }, text);
}

function banners() {
  const found = [];
  const { device, notice, service } = S.topics;
  if (!S.online) {
    found.push(note(tr("No connection to the Coldplate service."), "problem"));
  }
  if (service && service.maintenance) {
    found.push(note(tr("Coldplate is in maintenance mode.")));
  }
  if (notice && device && device.connected) {
    found.push(
      h(
        "div",
        { class: "banner" },
        h("p", null, notice.text),
        h(
          "div",
          { class: "buttons" },
          button(trf("Put Profile {0} Back", notice.profile), () => ask({ do: "put-back" })),
          button(tr("Keep"), () => ask({ do: "keep-settings" })),
        ),
      ),
    );
  }
  return found;
}

function missing() {
  const device = S.topics.device;
  return h("div", { class: "empty" }, (device && device.problem) || tr("No OCTO is connected."));
}

function ready(topic) {
  const device = S.topics.device;
  return device && device.connected && S.topics[topic];
}

function fanAsk(fan, key, value) {
  return ask({ do: "fan", fan: fan + 1, key, value });
}

function fanLive(index) {
  const now = S.topics.live;
  return (now && now.fans && now.fans[index]) || null;
}

function colour(name) {
  return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

function drawChart(canvas, index, top) {
  const box = canvas.getBoundingClientRect();
  if (!box.width) {
    return;
  }
  const ratio = window.devicePixelRatio || 1;
  canvas.width = Math.round(box.width * ratio);
  canvas.height = Math.round(box.height * ratio);
  const pen = canvas.getContext("2d");
  pen.scale(ratio, ratio);
  const [width, height] = [box.width, box.height];
  pen.clearRect(0, 0, width, height);
  pen.strokeStyle = colour("--grid");
  pen.lineWidth = 1;
  pen.beginPath();
  for (let line = 1; line < 4; line += 1) {
    const y = Math.round((height * line) / 4) + 0.5;
    pen.moveTo(0, y);
    pen.lineTo(width, y);
  }
  pen.stroke();
  const samples = S.history;
  if (samples.length < 2) {
    return;
  }
  const last = samples[samples.length - 1][0];
  const trace = (part, most, stroke) => {
    pen.strokeStyle = stroke;
    pen.lineWidth = 1.5;
    pen.lineJoin = "round";
    pen.beginPath();
    let drawing = false;
    for (const sample of samples) {
      const x = width - ((last - sample[0]) / HISTORY) * width;
      if (x < 0) {
        continue;
      }
      const y = height - 2 - (Math.min(sample[part][index], most) / most) * (height - 6);
      if (drawing) {
        pen.lineTo(x, y);
      } else {
        pen.moveTo(x, y);
        drawing = true;
      }
    }
    pen.stroke();
  };
  trace(3, CURRENT_TOP, colour("--line"));
  trace(1, top, colour("--accent-line"));
}

function speedScale(index) {
  return S.topics.scales && S.topics.scales[index];
}

function scaleControls(fan, index) {
  const scale = speedScale(index);
  if (!scale) {
    return null;
  }
  const send = (action) => ask({ do: "speed-scale", key: scale.key, action });
  const mode = tr("Speed scale");
  const choices = [["automatic", tr("Automatic")], ["manual", tr("Manual")]];
  const reset = button(tr("Reset Peak"), () => send("reset"));
  const update = () => {
    const current = speedScale(index);
    reset.disabled = !current || !current.peak;
  };
  S.lives.push(update);
  update();
  const peak = live(() => {
    const current = speedScale(index);
    if (current && current.peak) {
      return trf("Highest sustained: {} rpm", current.peak);
    }
    return current && current.automatic ? tr("Waiting for a sustained speed") : tr("No peak recorded");
  });
  return h(
    "div",
    { class: "set" },
    setting(mode, select(mode, choices, scale.automatic ? "automatic" : "manual", send)),
    scale.automatic ? null : numberSetting(tr("Top of the speed scale"), {
      value: fan.chart_max,
      min: 100,
      max: 20000,
      unit: "rpm",
      send: (raw) => {
        const current = speedScale(index);
        if (current && !current.automatic) {
          fanAsk(index, "chart-maximum-speed", raw);
        }
      },
    }),
    peak,
    reset,
  );
}

function statusPanel(fan, index) {
  const value = (get) => live(() => {
    const now = fanLive(index);
    return now ? get(now) : "- - -";
  });
  const fact = (name, get) => h("div", { class: "fact" }, h("span", null, name), value(get));
  const notes = h("div", { class: "rows" });
  const showNotes = () => {
    const now = fanLive(index);
    const found = [];
    if (now && now.boosting) {
      found.push(note(tr("Start boost: full power until the fan shows a speed signal")));
    }
    if (now && now.no_speed && !now.boosting) {
      found.push(note(tr("No speed signal although the fan has power"), "warning"));
    }
    notes.replaceChildren(...found);
    notes.hidden = !found.length;
  };
  const canvas = h("canvas", {
    class: "chart",
    role: "img",
    "aria-label": tr("Rotation speed") + ", " + tr("Current"),
  });
  const top = () => Math.max((speedScale(index) || {}).top || fan.chart_max, 100);
  const draw = () => drawChart(canvas, index, top());
  S.lives.push(showNotes, draw);
  showNotes();
  requestAnimationFrame(draw);
  return panel(
    [fan.pump ? icon("pump") : icon("fan"), h("span", null, fan.name)],
    h(
      "div",
      { class: "facts" },
      fact(tr("Rotation speed"), (now) => now.rpm + " rpm"),
      fact(tr("Output power"), (now) => fixed(now.output, 100, 0) + " %"),
      fact(tr("Voltage"), (now) => fixed(now.voltage, 100, 2) + " V"),
      fact(tr("Current"), (now) => fixed(now.current, 1000, 2) + " A"),
      fact(tr("Power consumption"), (now) => fixed(now.watts, 100, 1) + " W"),
      fan.mode < 3 ? fact(tr("Controller output"), (now) => fixed(now.controller, 100, 0) + " %") : null,
    ),
    notes,
    canvas,
    h("div", { class: "legend" }, live(() => tr("Rotation speed") + " · " + trf("0–{} rpm", top())), h("span", { class: "second" }, tr("Current"))),
    scaleControls(fan, index),
  );
}

function sourceSetting(fan, index) {
  const offered = S.topics.fans.sources.map((source) => [source.raw, source.name]);
  if (!offered.some(([raw]) => raw === fan.source)) {
    offered.push([fan.source, fan.source_name]);
  }
  const parts = [
    selectSetting(tr("Controller source"), offered, fan.source, (raw) => fanAsk(index, "source", Number(raw))),
    h("div", { class: "set" }, setting(tr("Temperature"), h("strong", null, live(() => (fanLive(index) || {}).source_value || "- - -")))),
  ];
  if (fan.source_unfed) {
    parts.push(note(tr("Not fed with a temperature: the fan runs at its fallback power"), "warning"));
  }
  if (fan.source === 4) {
    parts.push(
      note(
        tr("Not confirmed on a device: Coldplate assumes the flow is read as a temperature, 10 l/h as 1 °C. Coldplate offers the flow as a source only while a fan uses it."),
        "warning",
      ),
    );
  }
  return parts;
}

function presetPart(fan, index) {
  const shown = h("strong", null, fixed(fan.power, 100, 0) + " %");
  const slider = h("input", {
    type: "range",
    min: "0",
    max: "100",
    step: "1",
    value: String(Math.round(fan.power / 100)),
    "aria-label": tr("Output power"),
    oninput: () => {
      shown.textContent = slider.value + " %";
    },
    onchange: () => {
      const value = Number(slider.value) * 100;
      slider.blur();
      fanAsk(index, "power", value);
    },
  });
  return [h("div", { class: "set" }, setting(tr("Output power"), shown)), slider];
}

function targetPart(fan, index) {
  const speeds = [
    // i18n: the fastest of five speeds a controller reacts at; +2 counts the steps above normal
    tr("Fastest (+2)"),
    // i18n: a speed a controller reacts at, one step above normal
    tr("Faster (+1)"),
    tr("Normal speed"),
    // i18n: a speed a controller reacts at, one step below normal
    tr("Slower (−1)"),
    // i18n: the slowest of five speeds a controller reacts at
    tr("Slowest (−2)"),
    tr("User defined"),
  ];
  const own = fan.speed_choice >= 5 || S.factors;
  const parts = [
    ...sourceSetting(fan, index),
    h(
      "div",
      { class: "set" },
      numberSetting(tr("Target temperature"), {
        value: fan.target,
        scale: 100,
        decimals: 1,
        min: -4000,
        max: 12000,
        unit: "°C",
        send: (raw) => fanAsk(index, "target-temperature", raw),
      }),
    ),
    selectSetting(
      tr("Controller speed"),
      speeds.map((name, choice) => [choice, name]),
      own ? 5 : fan.speed_choice,
      (choice) => {
        S.factors = Number(choice) === 5;
        if (S.factors) {
          S.owed = true;
          render();
        } else {
          ask({ do: "controller-speed", fan: index + 1, speed: 2 - Number(choice) });
        }
      },
    ),
  ];
  if (own) {
    const factor = (label, key, value, most, more) =>
      numberSetting(label, { value, min: 0, max: most, send: (raw) => fanAsk(index, key, raw), ...more });
    parts.push(
      h(
        "div",
        { class: "set" },
        factor(tr("Factor P"), "factor-p", fan.p, 30000),
        factor(tr("Factor I"), "factor-i", fan.i, 30000),
        factor(tr("Factor D"), "factor-d", fan.d, 30000),
        factor(tr("D reset time"), "reset-time", fan.reset_time, 600, { scale: 10, decimals: 1, min: 1, unit: "s" }),
        // i18n: K is the unit kelvin
        factor(tr("Hysteresis, K"), "hysteresis", fan.hysteresis, 1000, { scale: 100, decimals: 1, unit: "K" }),
      ),
    );
  }
  if (fan.p > 3650) {
    parts.push(
      note(
        trf(
          "When the source is more than {0} K away from the target, the device's calculation overflows: the fan can then drop to 0 %.",
          (Math.floor(134217727 / fan.p / 10) / 10).toFixed(1),
        ),
        "warning",
      ),
    );
  }
  return parts;
}

const CURVE = { width: 360, height: 250, left: 30, right: 10, top: 10, bottom: 22 };

function curveEditor(fan, index) {
  const points = fan.curve.map(([temperature, power]) => [temperature, power]);
  const lowest = Math.min(0, Math.floor(Math.min(...points.map((point) => point[0])) / 1000) * 10);
  const highest = Math.max(100, Math.ceil(Math.max(...points.map((point) => point[0])) / 1000) * 10);
  const inner = { width: CURVE.width - CURVE.left - CURVE.right, height: CURVE.height - CURVE.top - CURVE.bottom };
  const x = (hundredths) => CURVE.left + ((hundredths / 100 - lowest) / (highest - lowest)) * inner.width;
  const y = (hundredths) => CURVE.top + (1 - hundredths / 10000) * inner.height;
  const chosen = Math.min(S.point, points.length - 1);

  const grid = [];
  for (let degrees = lowest; degrees <= highest; degrees += 10) {
    grid.push(svg("line", { class: "grid", x1: x(degrees * 100), x2: x(degrees * 100), y1: CURVE.top, y2: CURVE.top + inner.height }));
    if (degrees % 20 === 0) {
      grid.push(svg("text", { class: "axis", x: x(degrees * 100), y: CURVE.height - 7, "text-anchor": "middle" }, String(degrees)));
    }
  }
  for (let percent = 0; percent <= 100; percent += 25) {
    grid.push(svg("line", { class: "grid", x1: CURVE.left, x2: CURVE.left + inner.width, y1: y(percent * 100), y2: y(percent * 100) }));
    grid.push(svg("text", { class: "axis", x: CURVE.left - 5, y: y(percent * 100) + 3.5, "text-anchor": "end" }, String(percent)));
  }

  const area = svg("path", { class: "area" });
  const path = svg("polyline", { class: "path" });
  const start = svg("line", { class: "start", x1: x(fan.startup), x2: x(fan.startup), y1: CURVE.top, y2: CURVE.top + inner.height });
  const now = svg("line", { class: "now", y1: CURVE.top, y2: CURVE.top + inner.height });
  const dots = points.map((_, point) => svg("circle", { class: point === chosen ? "dot chosen" : "dot", r: 4.5 }));
  const hits = points.map((_, point) => svg("circle", { class: "hit", r: 14, "data-point": point }));
  const place = () => {
    const line = points.map((point) => x(point[0]).toFixed(1) + "," + y(point[1]).toFixed(1));
    path.setAttribute("points", line.join(" "));
    const floor = (CURVE.top + inner.height).toFixed(1);
    area.setAttribute("d", "M " + x(points[0][0]).toFixed(1) + " " + floor + " L " + line.join(" L ") + " L " + x(points[points.length - 1][0]).toFixed(1) + " " + floor + " Z");
    points.forEach((point, at) => {
      for (const circle of [dots[at], hits[at]]) {
        circle.setAttribute("cx", x(point[0]));
        circle.setAttribute("cy", y(point[1]));
      }
    });
  };
  place();
  const placeNow = () => {
    const text = (fanLive(index) || {}).source_value || "";
    const degrees = text.endsWith("°C") ? parseFloat(text) : NaN;
    const shown = Number.isFinite(degrees) && degrees >= lowest && degrees <= highest;
    now.setAttribute("visibility", shown ? "visible" : "hidden");
    if (shown) {
      now.setAttribute("x1", x(degrees * 100));
      now.setAttribute("x2", x(degrees * 100));
    }
  };
  S.lives.push(placeNow);
  placeNow();

  const picture = svg(
    "svg",
    {
      class: "curve",
      viewBox: "0 0 " + CURVE.width + " " + CURVE.height,
      role: "img",
      "aria-label": tr("Fan curve: controller output over the temperature of the source"),
    },
    grid,
    area,
    start,
    now,
    path,
    dots,
    hits,
  );
  const at = (event) => {
    const box = picture.getBoundingClientRect();
    const scale = CURVE.width / box.width;
    const px = (event.clientX - box.left) * scale;
    const py = (event.clientY - box.top) * scale;
    const degrees = lowest + ((px - CURVE.left) / inner.width) * (highest - lowest);
    const percent = (1 - (py - CURVE.top) / inner.height) * 100;
    return [Math.round(degrees * 2) * 50, Math.round(percent) * 100];
  };
  picture.addEventListener("pointerdown", (event) => {
    const point = event.target.getAttribute && event.target.getAttribute("data-point");
    if (point === null || point === undefined) {
      return;
    }
    event.preventDefault();
    S.dragging = { point: Number(point), moved: false };
    S.point = Number(point);
    dots.forEach((dot, other) => dot.setAttribute("class", other === S.point ? "dot chosen" : "dot"));
    picture.setPointerCapture(event.pointerId);
  });
  picture.addEventListener("pointermove", (event) => {
    if (!S.dragging) {
      return;
    }
    const point = S.dragging.point;
    const [temperature, power] = at(event);
    const low = point > 0 ? points[point - 1][0] : -2000;
    const high = point < points.length - 1 ? points[point + 1][0] : 11000;
    points[point] = [Math.min(high, Math.max(low, temperature)), Math.min(10000, Math.max(0, power))];
    S.dragging.moved = true;
    place();
  });
  const drop = () => {
    const dragged = S.dragging;
    S.dragging = null;
    if (!dragged) {
      return;
    }
    if (dragged.moved) {
      const [temperature, power] = points[dragged.point];
      movePoint(index, dragged.point, temperature, power);
    } else {
      S.owed = true;
      render();
    }
  };
  picture.addEventListener("pointerup", drop);
  picture.addEventListener("pointercancel", drop);

  const step = (by) => () => {
    S.point = Math.min(points.length - 1, Math.max(0, chosen + by));
    S.owed = true;
    render();
  };
  return [
    picture,
    h(
      "div",
      { class: "buttons" },
      h("button", { class: "button", type: "button", disabled: chosen === 0, onclick: step(-1) }, tr("Previous Point")),
      h("button", { class: "button", type: "button", disabled: chosen === points.length - 1, onclick: step(1) }, tr("Next Point")),
    ),
    h("h3", null, trf("Point {0} of {1}", chosen + 1, points.length)),
    h(
      "div",
      { class: "set" },
      numberSetting(tr("Temperature"), {
        value: points[chosen][0],
        scale: 100,
        decimals: 1,
        min: -2000,
        max: 11000,
        unit: "°C",
        send: (raw) => movePoint(index, chosen, raw, points[chosen][1]),
      }),
      numberSetting(tr("Output power"), {
        value: points[chosen][1],
        scale: 100,
        decimals: 0,
        min: 0,
        max: 10000,
        unit: "%",
        send: (raw) => movePoint(index, chosen, points[chosen][0], raw),
      }),
    ),
  ];
}

async function movePoint(fan, point, temperature, power) {
  const answer = await ask({ do: "curve-point", fan: fan + 1, point, temperature, power });
  if (answer && answer.ok && answer.point !== null && answer.point !== undefined) {
    S.point = answer.point;
  }
}

function automaticSetup(fan, index) {
  if (!S.auto || S.auto.fan !== index) {
    return [
      h(
        "div",
        { class: "buttons" },
        button(tr("Automatic Setup"), () => {
          const curve = fan.curve;
          S.auto = { fan: index, from: curve[0][0], to: curve[curve.length - 1][0], low: curve[0][1], high: curve[curve.length - 1][1], shape: 0 };
          S.owed = true;
          render();
        }),
      ),
    ];
  }
  const auto = S.auto;
  const keep = (key) => (raw) => {
    auto[key] = raw;
  };
  const degrees = { scale: 100, decimals: 1, min: -2000, max: 11000, unit: "°C" };
  const percent = { scale: 100, decimals: 0, min: 0, max: 10000, unit: "%" };
  return [
    h("h3", null, tr("Automatic Setup")),
    h(
      "div",
      { class: "set" },
      numberSetting(tr("Minimum temperature"), { ...degrees, value: auto.from, send: keep("from") }),
      numberSetting(tr("Maximum temperature"), { ...degrees, value: auto.to, send: keep("to") }),
      numberSetting(tr("Minimum power in %"), { ...percent, value: auto.low, send: keep("low") }),
      numberSetting(tr("Maximum power in %"), { ...percent, value: auto.high, send: keep("high") }),
      numberSetting(tr("Curve shape"), { value: auto.shape, min: -30, max: 30, send: keep("shape") }),
    ),
    h("div", { class: "small dim" }, tr("0 is a straight line. Above 0 the curve rises late and steeply, below 0 early.")),
    h(
      "div",
      { class: "buttons" },
      button(
        // i18n: a button: makes the curve from the values typed above it
        tr("Make the Curve"),
        async () => {
          const answer = await ask({ do: "make-curve", fan: index + 1, from: auto.from, to: auto.to, low: auto.low, high: auto.high, shape: auto.shape });
          if (answer && answer.ok) {
            S.auto = null;
          }
        },
        true,
      ),
      button(tr("Close"), () => {
        S.auto = null;
        S.owed = true;
        render();
      }),
    ),
  ];
}

function curvePart(fan, index) {
  return [
    ...sourceSetting(fan, index),
    ...curveEditor(fan, index),
    h(
      "div",
      { class: "set" },
      numberSetting(tr("Startup temperature"), {
        value: fan.startup,
        scale: 100,
        decimals: 1,
        min: -2000,
        max: 11000,
        unit: "°C",
        send: (raw) => fanAsk(index, "startup-temperature", raw),
      }),
    ),
    ...automaticSetup(fan, index),
  ];
}

function setupPanel(fan, index) {
  const fans = S.topics.fans.fans;
  const modes = [
    [0, tr("Power preset")],
    [1, tr("Target temperature")],
    [2, tr("Curve controller")],
  ];
  fans.forEach((other, at) => {
    if (at !== index) {
      // i18n: a mode of a fan output: it does what the fan named after the colon does
      modes.push([3 + at, tr("Follow") + ": " + other.name]);
    }
  });
  if (!modes.some(([mode]) => mode === fan.mode)) {
    modes.push([fan.mode, String(fan.mode)]);
  }
  let part = [];
  if (fan.mode === 0) {
    part = presetPart(fan, index);
  } else if (fan.mode === 1) {
    part = targetPart(fan, index);
  } else if (fan.mode === 2) {
    part = curvePart(fan, index);
  } else if (fans[fan.mode - 3]) {
    part = [h("div", { class: "dim" }, trf("This output does what {} does: it follows that fan's controller.", fans[fan.mode - 3].name))];
  }
  return panel(
    tr("Fan Setup"),
    textSetting(tr("Name"), fan.name, 23, (name) => ask({ do: "name", slot: "fan" + (index + 1), name })),
    toggle(tr("This output drives a pump"), fan.pump, (on) => ask({ do: "pump", fan: index + 1, on })),
    selectSetting(tr("Mode"), modes, fan.mode, (mode) => {
      S.factors = false;
      fanAsk(index, "mode", Number(mode));
    }),
    part,
  );
}

function outputPanel(fan, index) {
  const controlled = fan.mode === 1 || fan.mode === 2;
  const percent = { scale: 100, decimals: 0, unit: "%" };
  const parts = [
    controlled ? h("div", { class: "small dim" }, tr("The controller's 0 to 100 % is spread over the range between the minimum and the maximum power.")) : null,
    h(
      "div",
      { class: "set" },
      numberSetting(tr("Minimum power in %"), { ...percent, value: fan.min_power, min: 0, max: fan.max_power, send: (raw) => fanAsk(index, "minimum-power", raw) }),
      numberSetting(tr("Maximum power in %"), { ...percent, value: fan.max_power, min: fan.min_power, max: 10000, send: (raw) => fanAsk(index, "maximum-power", raw) }),
      numberSetting(tr("Fallback power in %"), { ...percent, value: fan.fallback, min: 0, max: 10000, send: (raw) => fanAsk(index, "fallback-power", raw) }),
    ),
    toggle(tr("Never go below the minimum"), fan.hold_min, (on) => fanAsk(index, "hold-minimum-power", on ? 1 : 0)),
    toggle(tr("Full power until it turns"), fan.start_boost, (on) => fanAsk(index, "start-boost", on ? 1 : 0)),
    h("div", { class: "small dim pre" }, tr("What the output is given while its source has no value:\na sensor that has failed, or a software sensor that is not being fed.")),
  ];
  if (fan.can_stop) {
    let text = tr("This output can get 0 %. At 0 % some fans and pumps stop and others run at full power.");
    if (fan.mode === 2 && !fan.hold_min) {
      // i18n: on the page of a fan output in curve mode; "Never go below the minimum" is the name of the switch below
      text = tr(
        "This output can get 0 %: Coldplate counts a curve as giving 0 % after the device starts, until its source reaches the startup temperature. At 0 % some fans and pumps stop and others run at full power.\nTo avoid 0 %, set a minimum, switch on \"Never go below the minimum\" and give the fallback power more than 0 %.",
      );
    } else if (controlled) {
      // i18n: on the page of a fan output in target temperature or curve mode; "Never go below the minimum" is the name of the switch below
      text = tr(
        "This output can get 0 %. At 0 % some fans and pumps stop and others run at full power.\nTo avoid 0 %, set a minimum, switch on \"Never go below the minimum\" and give the fallback power more than 0 %.",
      );
    }
    parts.push(note(text, "warning"));
  } else if (controlled && fan.min_power < 2000) {
    parts.push(
      fan.pump
        ? note(
            trf(
              "This minimum is below {0} %. At low powers it depends on the fan or pump what happens: some stop, others run at full power. A power is a PWM duty, not a pump speed.",
              20,
            ),
            "warning",
          )
        : note(trf("This minimum is below {0} %. At low powers it depends on the fan or pump what happens: some stop, others run at full power.", 20)),
    );
  }
  return panel(tr("Output"), parts);
}

function overridePanel(fan, index) {
  const topic = S.topics.overrides;
  if (!topic || !topic.allowed || fan.mode >= 3) {
    return null;
  }
  const held = topic.overrides[index];
  if (held.linked) {
    return panel(tr("Controller override"), h("div", { class: "dim" }, tr("This override follows values of the automation. Change it in the Coldplate window.")));
  }
  const send = (change) =>
    ask({
      do: "override",
      fan: index + 1,
      "input-offset": held.input_offset,
      "output-offset": held.output_offset,
      "output-scale": held.output_scale,
      ...change,
    });
  const none = held.input_offset === 0 && held.output_offset === 0 && held.output_scale === 1;
  return panel(
    tr("Controller override"),
    h(
      "div",
      { class: "set" },
      numberSetting(tr("Input offset"), {
        value: Math.round(held.input_offset * 10),
        scale: 10,
        decimals: 1,
        min: -1000,
        max: 1000,
        unit: "K",
        send: (raw) => send({ "input-offset": raw / 10 }),
      }),
      numberSetting(tr("Output offset"), {
        value: Math.round(held.output_offset * 10),
        scale: 10,
        decimals: 1,
        min: -1000,
        max: 1000,
        unit: "%",
        send: (raw) => send({ "output-offset": raw / 10 }),
      }),
      numberSetting(tr("Output scale factor"), {
        value: Math.round(held.output_scale * 1000),
        scale: 1000,
        decimals: 3,
        min: 0,
        max: 10000,
        send: (raw) => send({ "output-scale": raw / 1000 }),
      }),
    ),
    h("div", { class: "buttons" }, h("button", { class: "button", type: "button", disabled: none, onclick: () => ask({ do: "reset-override", fan: index + 1 }) }, tr("Reset the Override"))),
  );
}

function fansPage() {
  if (!ready("fans")) {
    return [missing()];
  }
  const fans = S.topics.fans.fans;
  S.fan = Math.min(S.fan, fans.length - 1);
  const tiles = fans.map((fan, index) =>
    h(
      "button",
      {
        class: "tile",
        type: "button",
        "aria-pressed": String(index === S.fan),
        onclick: () => {
          go("fans", index + 1);
          const detail = $("fan-detail");
          if (detail && window.matchMedia("(max-width: 819px)").matches) {
            detail.scrollIntoView({ behavior: "smooth", block: "start" });
          }
        },
      },
      h("span", { class: "tile-name" }, fan.pump ? icon("pump") : null, h("span", null, fan.name)),
      h("span", { class: "tile-value" }, live(() => (fanLive(index) ? fanLive(index).rpm : "- - -")), " ", h("small", null, "rpm")),
      h(
        "span",
        { class: "tile-more" },
        live(() => {
          const now = fanLive(index);
          if (!now) {
            return "";
          }
          return fixed(now.output, 100, 0) + " %" + (now.no_speed && !now.boosting ? " ⚠" : "");
        }),
      ),
    ),
  );
  const fan = fans[S.fan];
  return [
    panel(tr("Fan outputs"), h("div", { class: "tiles" }, tiles)),
    h("div", { id: "fan-detail", class: "anchor" }, statusPanel(fan, S.fan)),
    setupPanel(fan, S.fan),
    outputPanel(fan, S.fan),
    overridePanel(fan, S.fan),
  ];
}

function setAsk(name, value) {
  return ask({ do: "set", name, value });
}

function flowChoice(flow) {
  const matches = (pick) => {
    const sensor = flow.sensors[pick.sensor];
    return sensor && sensor.pulses[pick.coolant][sensor.minds_fittings ? pick.fittings : 0] === flow.pulses;
  };
  if (S.flowPick && matches(S.flowPick)) {
    return S.flowPick;
  }
  const kept = S.flowPick || { coolant: 1, fittings: 0 };
  for (const coolant of [kept.coolant, 1 - kept.coolant]) {
    for (const fittings of [kept.fittings, 1 - kept.fittings]) {
      for (let sensor = 0; sensor < flow.sensors.length; sensor += 1) {
        if (matches({ sensor, coolant, fittings })) {
          return { sensor, coolant, fittings };
        }
      }
    }
  }
  return { sensor: flow.sensors.length, coolant: kept.coolant, fittings: kept.fittings };
}

function flowEditor(flow) {
  const pick = flowChoice(flow);
  const choose = (change) => {
    const next = { ...pick, ...change };
    S.flowPick = next;
    const sensor = flow.sensors[next.sensor];
    if (sensor) {
      setAsk("flow.pulses-per-litre", sensor.pulses[next.coolant][sensor.minds_fittings ? next.fittings : 0]);
    } else {
      S.owed = true;
      render();
    }
  };
  const types = flow.sensors.map((sensor, at) => [at, sensor.name]);
  types.push([flow.sensors.length, tr("User defined")]);
  const known = flow.sensors[pick.sensor];
  return [
    selectSetting(tr("Sensor type"), types, pick.sensor, (sensor) => choose({ sensor: Number(sensor) })),
    known
      ? selectSetting(
          tr("Coolant"),
          [
            [0, "DP Ultra"],
            [1, tr("Water")],
          ],
          pick.coolant,
          (coolant) => choose({ coolant: Number(coolant) }),
        )
      : null,
    known && known.minds_fittings
      ? selectSetting(
          tr("Fittings"),
          [
            [0, tr("Inner diameter over 7 mm")],
            [1, tr("Inner diameter of 7 mm or less")],
          ],
          pick.fittings,
          (fittings) => choose({ fittings: Number(fittings) }),
        )
      : null,
    h(
      "div",
      { class: "set" },
      numberSetting(tr("Impulses per liter"), {
        value: flow.pulses,
        min: 10,
        max: 1000,
        send: (raw) => {
          S.flowPick = null;
          setAsk("flow.pulses-per-litre", raw);
        },
      }),
      numberSetting(tr("Correction"), { value: flow.correction, scale: 100, decimals: 2, min: -1000, max: 1000, unit: "%", send: (raw) => setAsk("flow.correction", raw) }),
    ),
  ];
}

function softwareEditor(sensor) {
  const sources = S.topics.sources ? S.topics.sources.sources : [];
  const options = [["", trc("data source", "None")]];
  sources.forEach((source, at) => {
    if (!source.offered) {
      return;
    }
    const value = S.topics.live && S.topics.live.host ? S.topics.live.host[at] : "";
    options.push([source.id, value ? source.title + " (" + value + ")" : source.title]);
  });
  if (sensor.host_id && !options.some(([id]) => id === sensor.host_id)) {
    options.push([sensor.host_id, sensor.host_name || sensor.host_id]);
  }
  const scale = (change) => ask({ do: "software-scale", sensor: sensor.number, scale: sensor.scale, offset: sensor.shift, ...change });
  const wide = { scale: 1000, decimals: 3, min: -1000000000, max: 1000000000 };
  return [
    selectSetting(tr("Data source"), options, sensor.host_id, (source) => ask({ do: "software-source", sensor: sensor.number, source: source || null })),
    h(
      "div",
      { class: "set" },
      numberSetting(tr("Multiplier"), { ...wide, value: Math.round(sensor.scale * 1000), send: (raw) => scale({ scale: raw / 1000 }) }),
      numberSetting(tr("Offset"), { ...wide, value: Math.round(sensor.shift * 1000), send: (raw) => scale({ offset: raw / 1000 }) }),
    ),
    h(
      "div",
      { class: "small dim" },
      tr("The device is sent the value times the multiplier, plus the offset. Temperatures and percentages keep two decimals; other values are sent as whole numbers."),
    ),
  ];
}

function sensorsPage() {
  if (!ready("sensors")) {
    return [missing()];
  }
  const { sensors, flow } = S.topics.sensors;
  const rows = [];
  sensors.forEach((sensor, index) => {
    const open = S.sensor === sensor.slot;
    rows.push(
      h(
        "button",
        {
          class: "row",
          type: "button",
          "aria-expanded": String(open),
          onclick: () => go("sensors", open ? "" : sensor.slot),
        },
        h("span", { class: "row-name" }, sensor.name, sensor.kind === 2 && sensor.host_name ? h("small", null, sensor.host_name) : null),
        h("span", { class: "row-value" }, live(() => (S.topics.live && S.topics.live.sensors ? S.topics.live.sensors[index] : "- - -"))),
      ),
    );
    if (!open) {
      return;
    }
    let editor = [];
    if (sensor.kind === 0) {
      editor = [
        h(
          "div",
          { class: "set" },
          numberSetting(tr("Offset"), {
            value: sensor.offset,
            scale: 100,
            decimals: 2,
            min: -1500,
            max: 1500,
            unit: "K",
            send: (raw) => setAsk("sensor" + sensor.number + ".offset", raw),
          }),
        ),
      ];
    } else if (sensor.kind === 1) {
      editor = flowEditor(flow);
    } else {
      editor = softwareEditor(sensor);
    }
    rows.push(h("div", { class: "opened" }, textSetting(tr("Name"), sensor.name, 23, (name) => ask({ do: "name", slot: sensor.slot, name })), editor));
  });
  return [panel(tr("Sensors"), h("div", { class: "rows" }, rows))];
}

function when(seconds) {
  if (!seconds) {
    // i18n: when a profile of the device was last saved: not yet
    return tr("never");
  }
  const time = new Date(seconds * 1000);
  try {
    return time.toLocaleString(START.language.replace("_", "-") || undefined, { dateStyle: "medium", timeStyle: "short" });
  } catch (error) {
    return time.toLocaleString();
  }
}

function profilesPage() {
  if (!ready("profiles")) {
    return [missing()];
  }
  const topic = S.topics.profiles;
  const rows = [];
  topic.profiles.forEach((profile, index) => {
    const number = index + 1;
    const active = topic.active === number;
    const open = S.renaming === number;
    rows.push(
      h(
        "div",
        { class: "row open" },
        h("span", { class: "row-name grow" }, profile.name, h("small", null, tr("Last update") + ": " + when(profile.saved))),
        active ? h("span", { class: "badge" }, tr("Active")) : null,
      ),
      h(
        "div",
        { class: "opened" },
        h(
          "div",
          { class: "buttons" },
          active ? null : button(tr("Make It the Active Profile"), () => ask({ do: "switch-profile", profile: number }), true),
          button(tr("Save Device Settings Into This Profile"), () => ask({ do: "save-profile", profile: number })),
          button(tr("Rename"), () => {
            S.renaming = open ? 0 : number;
            S.owed = true;
            render();
          }),
        ),
        open
          ? [
              textSetting(tr("Name"), profile.own_name, 40, async (name) => {
                const answer = await ask({ do: "rename-profile", profile: number, name });
                if (answer && answer.ok) {
                  S.renaming = 0;
                }
              }),
              h("div", { class: "small dim" }, tr("Without a name the profile is called by its number.")),
            ]
          : null,
      ),
    );
  });
  return [
    panel(
      tr("Profile Selection"),
      topic.modified
        ? note(
            trf(
              "The device's settings differ from what is stored as profile {}, so changes are not stored in it. Switching to another profile discards the difference unless it is saved into a profile first.",
              topic.active,
            ),
          )
        // i18n: below the buttons that choose one of the device's four profiles
        : h("div", { class: "small dim" }, tr("Changes to the device's settings are also stored in the active profile.")),
      h("div", { class: "rows" }, rows),
    ),
  ];
}

function globalPage() {
  const topic = S.topics.global;
  if (!topic) {
    return [h("div", { class: "empty" }, tr("No connection to the Coldplate service."))];
  }
  const device = S.topics.profiles ? S.topics.profiles.profiles : [];
  const loads = [[0, tr("None")]];
  for (let number = 1; number <= 4; number += 1) {
    loads.push([number, device[number - 1] ? device[number - 1].name : trf("Profile {0}", number)]);
  }
  const rows = [];
  topic.profiles.forEach((profile, index) => {
    const number = index + 1;
    const active = topic.active === number;
    const open = S.global === number;
    const swatch = h("span", { class: "swatch" });
    swatch.style.background = profile.colour;
    rows.push(
      h(
        "button",
        {
          class: "row",
          type: "button",
          "aria-expanded": String(open),
          onclick: () => go("global", open ? "" : number),
        },
        swatch,
        profile.icon ? icon("", profile.icon) : null,
        h("span", { class: "row-name grow" }, profile.name),
        active ? h("span", { class: "badge" }, tr("Active now")) : null,
      ),
    );
    if (!open) {
      return;
    }
    const edit = (change) => ask({ do: "edit-global", profile: number, ...change });
    const picker = h("input", {
      type: "color",
      value: profile.colour,
      "aria-label": tr("Colour"),
      onchange: () => {
        const value = parseInt(picker.value.slice(1), 16);
        picker.blur();
        edit({ colour: value });
      },
    });
    rows.push(
      h(
        "div",
        { class: "opened" },
        h(
          "div",
          { class: "buttons" },
          button(active ? tr("Load It Again") : tr("Make It the Active Profile"), () => ask({ do: "switch-global", profile: number }), !active),
        ),
        h("h3", null, tr("Profile Settings")),
        textSetting(tr("Name"), profile.name, 40, (name) => edit({ name })),
        h("div", { class: "set" }, setting(tr("Colour"), picker)),
        // i18n: label; the device profile that a global profile loads when it becomes active follows
        selectSetting(tr("Device profile it loads"), loads, profile.device_profile, (loaded) => edit({ "device-profile": Number(loaded) })),
      ),
    );
  });
  return [
    panel(
      tr("Global Profiles"),
      topic.running ? null : note(tr("The global profiles are switched off.")),
      topic.automatic ? note(tr("The rules choose the profile while they switch profiles.")) : null,
      h("div", { class: "rows" }, rows),
      // i18n: on the web page, below the list of global profiles
      h("div", { class: "small dim" }, tr("Rules, hotkeys and the other actions of a global profile are set up in the Coldplate window.")),
    ),
  ];
}

function renderNav() {
  const entries = [
    ["sensors", tr("Sensors"), "gauge"],
    ["fans", tr("Fans"), "fan"],
    ["profiles", tr("Profiles"), "layers"],
    ["global", tr("Global Profiles"), "layers"],
  ];
  $("nav").replaceChildren(
    ...entries.map(([page, name, picture]) =>
      h(
        "button",
        {
          type: "button",
          "aria-current": S.page === page ? "page" : null,
          onclick: () => {
            go(page);
            $("main").scrollTop = 0;
          },
        },
        icon(picture),
        h("span", null, name),
      ),
    ),
  );
}

function carried() {
  if (location.hash.length < 2 || location.hash.startsWith("#/")) {
    return "";
  }
  const password = tidy(decodeURIComponent(location.hash.slice(1)));
  history.replaceState(null, "", location.pathname);
  return password;
}

function route() {
  const password = carried();
  if (password) {
    S.listening += 1;
    enter(password);
    return;
  }
  const [page, part] = location.hash.slice(2).split("/");
  if (!PAGES.includes(page)) {
    return;
  }
  const fan = page === "fans" && Number(part) >= 1 ? Number(part) - 1 : S.fan;
  if (page !== S.page || fan !== S.fan) {
    S.point = 0;
    S.factors = false;
    S.auto = null;
  }
  S.page = page;
  S.fan = fan;
  S.sensor = page === "sensors" ? part || "" : S.sensor;
  S.global = page === "global" ? Number(part) || 0 : S.global;
  S.owed = true;
  render();
}

function go(page, part) {
  const next = "#/" + page + (part ? "/" + part : "");
  if (location.hash === next) {
    route();
  } else {
    location.hash = next;
  }
}

function render() {
  if (busy()) {
    S.owed = true;
    return;
  }
  S.owed = false;
  S.lives = [];
  const main = $("main");
  const scrolled = main.scrollTop;
  const pages = { sensors: sensorsPage, fans: fansPage, profiles: profilesPage, global: globalPage };
  main.replaceChildren(...banners(), ...pages[S.page]().filter(Boolean));
  main.scrollTop = scrolled;
  renderNav();
  const device = S.topics.device;
  $("device-name").textContent = device && device.connected ? device.name : "";
  const link = $("link");
  link.className = S.online ? "link on" : "link";
  // i18n: the state of the link between the web page and the Coldplate service
  link.textContent = S.online ? tr("connected") : tr("not connected");
}

function refresh() {
  for (const show of S.lives) {
    show();
  }
}

function take(topic, data) {
  if (topic === "devices" || topic === "inputs") {
    return;
  }
  if (topic === "history") {
    S.history = data.samples || [];
    refresh();
    return;
  }
  if (topic === "scales") {
    const previous = speedScale(S.fan);
    S.topics.scales = data;
    const current = speedScale(S.fan);
    if (S.page === "fans") {
      refresh();
      if (previous?.key !== current?.key || previous?.automatic !== current?.automatic) {
        render();
      }
    }
    return;
  }
  S.topics[topic] = data;
  if (topic === "live") {
    if (data && data.moment) {
      S.history.push(data.moment);
      while (S.history.length > HISTORY) {
        S.history.shift();
      }
    }
    refresh();
    return;
  }
  if (topic === "hello" && data && (data.language !== START.language || data.page !== START.version)) {
    location.reload();
    return;
  }
  render();
}

function frame(text) {
  let topic = "";
  let data = "";
  for (const line of text.split("\n")) {
    if (line.startsWith("event:")) {
      topic = line.slice(6).trim();
    } else if (line.startsWith("data:")) {
      data += line.slice(5).trim();
    }
  }
  if (!topic || !data) {
    return;
  }
  try {
    take(topic, JSON.parse(data));
  } catch (error) {
    console.error(error);
  }
}

function online(on) {
  if (S.online !== on) {
    S.online = on;
    render();
  }
}

function pause(time) {
  return new Promise((done) => {
    const timer = setTimeout(done, time);
    S.retry = () => {
      clearTimeout(timer);
      done();
    };
  });
}

function hurry() {
  if (document.hidden || !S.password) {
    return;
  }
  if (S.retry) {
    S.retry();
  } else if (S.stop && performance.now() - S.heard > STALE_FOR) {
    S.stop.abort();
  }
}

function leave() {
  setTimeout(() => {
    if (document.hidden && S.stop) {
      S.stop.abort();
    }
  }, AWAY_FOR);
}

async function listen(typed) {
  const turn = (S.listening += 1);
  let wait = 250;
  while (turn === S.listening) {
    const stop = new AbortController();
    S.stop = stop;
    S.heard = performance.now();
    let quiet = setTimeout(() => stop.abort(), QUIET_FOR);
    try {
      const response = await call("GET", "/events", "", stop.signal);
      if (turn !== S.listening) {
        clearTimeout(quiet);
        stop.abort();
        return;
      }
      if (response.status === 401) {
        clearTimeout(quiet);
        signOut(typed ? tr("That is not the password.") : tr("The password is no longer right."));
        return;
      }
      if (!response.ok || !response.body) {
        throw new Error(String(response.status));
      }
      typed = false;
      wait = 250;
      keep();
      showApp();
      online(true);
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      let buffer = "";
      for (;;) {
        const { done, value } = await reader.read();
        if (done || turn !== S.listening) {
          break;
        }
        clearTimeout(quiet);
        quiet = setTimeout(() => stop.abort(), QUIET_FOR);
        S.heard = performance.now();
        buffer += decoder.decode(value, { stream: true });
        let end = buffer.indexOf("\n\n");
        while (end >= 0) {
          frame(buffer.slice(0, end));
          buffer = buffer.slice(end + 2);
          end = buffer.indexOf("\n\n");
        }
      }
    } catch (error) {
      if (typed) {
        clearTimeout(quiet);
        signOut(tr("No connection to the Coldplate service."));
        return;
      }
      online(false);
    }
    clearTimeout(quiet);
    stop.abort();
    if (turn !== S.listening) {
      return;
    }
    online(false);
    S.stop = null;
    while (document.hidden && turn === S.listening) {
      await pause(60000);
    }
    if (performance.now() - S.heard < STALE_FOR) {
      await pause(wait);
      wait = Math.min(wait * 2, 2000);
    }
    S.retry = null;
  }
}

function tidy(typed) {
  const letters = typed.toUpperCase().replace(/[^A-Z0-9]/g, "");
  return (letters.match(/.{1,4}/g) || []).join("-");
}

function showGate(problem) {
  $("app").hidden = true;
  $("gate").hidden = false;
  $("gate-text").textContent = tr("Scan the code on the Remote page of the Coldplate window, or type the password shown there.");
  $("gate-label").textContent = tr("Password");
  // i18n: a button: opens the web page with the password typed above it
  $("gate-button").textContent = trc("web page", "Open");
  $("gate-problem").textContent = problem || "";
  $("gate-password").focus();
}

function signOut(problem) {
  S.listening += 1;
  S.password = "";
  S.topics = {};
  S.online = false;
  try {
    localStorage.removeItem(KEPT);
  } catch (error) {
    S.password = "";
  }
  showGate(problem);
}

function keep() {
  try {
    localStorage.setItem(KEPT, S.password);
  } catch (error) {
    return;
  }
}

function showApp() {
  if ($("app").hidden) {
    $("gate").hidden = true;
    $("app").hidden = false;
    render();
  }
}

function enter(password, typed) {
  S.password = password;
  if (!typed) {
    showApp();
  }
  listen(typed);
}

function begin() {
  document.documentElement.lang = START.language.replace("_", "-") || "en";
  let password = carried();
  try {
    password = password || localStorage.getItem(KEPT) || "";
  } catch (error) {
    password = password || "";
  }
  window.addEventListener("hashchange", route);
  route();
  $("gate").addEventListener("submit", (event) => {
    event.preventDefault();
    const typed = tidy($("gate-password").value);
    if (typed) {
      enter(typed, true);
    }
  });
  $("main").addEventListener("focusout", () => {
    setTimeout(() => {
      if (S.owed) {
        render();
      }
    }, 0);
  });
  $("dialog").addEventListener("click", (event) => {
    if (event.target === $("dialog")) {
      closeDialog();
    }
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && !$("dialog").hidden) {
      closeDialog();
    }
  });
  window.addEventListener("resize", refresh);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      leave();
    } else {
      refresh();
      hurry();
    }
  });
  window.addEventListener("online", hurry);
  window.addEventListener("pageshow", hurry);
  if (password) {
    enter(password);
  } else {
    showGate("");
  }
}

begin();
