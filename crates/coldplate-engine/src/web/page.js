"use strict";

const START = JSON.parse(document.getElementById("start").textContent);
const KEPT = "coldplate-password";
const KEPT_GLASS = "coldplate-glass";
const KEPT_PINS = "coldplate-pins";
const KEPT_DEVICE = "coldplate-device";
const HISTORY = 600;
const QUIET_FOR = 40000;
const STALE_FOR = 3000;
const AWAY_FOR = 10000;
const SLOW_AFTER = 1500;
const CONTROLS = "button, input, select, summary, [tabindex]";
const LOST_FOR = 10000;
const SETTLE = 150;
const TILES = 8;
const NOTHING = "– –";
const SVG = "http://www.w3.org/2000/svg";
const FOLLOW =
  "M 2 12 A 4 4 0 0 1 9.87 11 L 15 11 L 15 8.4 A 1 1 0 0 1 16.65 7.64 L 20.9 11.24 A 1 1 0 0 1 20.9 12.76 L 16.65 16.36 A 1 1 0 0 1 15 15.6 L 15 13 L 9.87 13 A 4 4 0 0 1 2 12 Z M 4 12 A 2 2 0 1 0 8 12 A 2 2 0 1 0 4 12 Z";
const wide = matchMedia("(min-width: 1100px)");
const calm = matchMedia("(prefers-reduced-motion: reduce)");

const S = {
  password: "",
  session: { name: START.session, count: 0 },
  told: {},
  topics: {},
  frozen: {},
  drafts: null,
  history: [],
  past: {},
  held: {},
  usual: {},
  unit: "",
  settled: false,
  seen: 0,
  running: null,
  sure: new Set(),
  page: "home",
  part: "",
  fan: 0,
  point: null,
  single: false,
  factors: false,
  choosing: null,
  auto: null,
  flowPick: null,
  find: "",
  opened: new Set(),
  undo: null,
  changed: "",
  dragging: false,
  pressed: false,
  asking: 0,
  answer: null,
  online: null,
  listening: 0,
  heard: 0,
  stop: null,
  retry: null,
  due: 0,
  entered: false,
};

function $(id) {
  return document.getElementById(id);
}

function kept(key) {
  try {
    return localStorage.getItem(key) || "";
  } catch (error) {
    return "";
  }
}

function keep(key, value) {
  try {
    if (value) {
      localStorage.setItem(key, value);
    } else {
      localStorage.removeItem(key);
    }
  } catch (error) {
    return;
  }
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

function clamp(value, low, high) {
  return Math.min(high, Math.max(low, value));
}

function dress(element, attributes, children) {
  for (const [name, value] of Object.entries(attributes || {})) {
    if (value === false || value === null || value === undefined) {
      continue;
    }
    if (name.startsWith("on")) {
      element.addEventListener(name.slice(2), value);
    } else if (name === "value" || name === "disabled" || name === "selected" || name === "hidden" || name === "open") {
      element[name] = value;
    } else {
      element.setAttribute(name, value === true ? "" : value);
    }
  }
  element.append(...children.flat(Infinity).filter((child) => child !== null && child !== undefined && child !== false));
  return element;
}

function h(tag, attributes, ...children) {
  return dress(document.createElement(tag), attributes, children);
}

function svg(tag, attributes, ...children) {
  return dress(document.createElementNS(SVG, tag), attributes, children);
}

function icon(name, path) {
  const data = path || (name === "follow" ? FOLLOW : START.icons[name]);
  return data ? svg("svg", { class: "icon", viewBox: "0 0 24 24", "aria-hidden": "true" }, svg("path", { d: data, "fill-rule": "evenodd" })) : null;
}

function say(element, text) {
  const wanted = text === null || text === undefined ? "" : String(text);
  if (element.textContent !== wanted) {
    element.textContent = wanted;
  }
}

function fixed(raw, scale, decimals) {
  return (raw / scale).toFixed(decimals);
}

function signed(value) {
  return (value > 0 ? "+" : value < 0 ? "−" : "") + Math.abs(value);
}

function degrees(text) {
  const value = text && text.endsWith("°C") ? parseFloat(text) : NaN;
  return Number.isFinite(value) ? value : null;
}

function others() {
  return (S.topics.devices && S.topics.devices.devices) || [];
}

function other(id) {
  return others().find((one) => one.id === id);
}

function devices() {
  const octo = S.topics.device;
  return octo && !octo.missing ? [{ id: "", title: octo.name, problem: octo.problem || alarms().length }, ...others()] : others();
}

function unit() {
  if (!S.unit) {
    return null;
  }
  const gone = { id: S.unit, title: "", fans: [], sensors: [], problem: tr("This device is no longer connected.") };
  return other(S.unit) || gone;
}

function here(body) {
  return S.unit ? { ...body, device: S.unit } : body;
}

function fans(id = S.unit) {
  return id ? (other(id) || { fans: [] }).fans : (S.topics.fans && S.topics.fans.fans) || [];
}

const listed = { topic: null, places: new Map(), units: new Map() };

function readings() {
  const topic = S.topics.sources;
  if (listed.topic !== topic) {
    Object.assign(listed, { topic, places: new Map(), units: new Map() });
    ((topic && topic.sources) || []).forEach((source, at) => {
      const cut = source.id.indexOf("/", source.id.indexOf("/") + 1) + 1;
      const [id, read] = [source.id.slice(0, cut), source.id.slice(cut)];
      listed.places.set(source.id, at);
      listed.units.set(id, [...(listed.units.get(id) || []), { read, at, name: source.name, group: source.group }]);
    });
  }
  return listed;
}

function parts(id) {
  return readings().units.get(id) || [];
}

function reading(id) {
  const at = readings().places.get(id);
  const values = S.topics.live && S.topics.live.host;
  return at !== undefined && values && /\d/.test(values[at]) ? values[at] : NOTHING;
}

function amount(text, scale = 1) {
  const value = parseFloat(text);
  return Number.isFinite(value) ? value * scale : null;
}

function fanNow(index) {
  const live = S.topics.live;
  if (!S.unit) {
    return (live && live.fans && live.fans[index]) || null;
  }
  const fan = fans()[index];
  if (!fan || !live) {
    return null;
  }
  const read = (part) => reading(S.unit + fan.read + "/" + part);
  return {
    rpm: amount(read("speed")),
    output: amount(read("output"), 100),
    controller: amount(read("controller"), 100),
    source_value: fan.source_read ? reading(S.unit + fan.source_read) : NOTHING,
    input_offset: 0,
    output_offset: 0,
  };
}

function record(live) {
  for (const one of others().filter((each) => each.fans.length)) {
    const all = (part, scale) => one.fans.map((fan) => amount(reading(one.id + fan.read + "/" + part), scale));
    const currents = one.fans.map((fan) => {
      const text = reading(one.id + fan.read + "/current");
      return amount(text, text.endsWith("mA") ? 1 : 1000);
    });
    const heats = {};
    for (const { read, at } of parts(one.id)) {
      const value = degrees(live.host[at]);
      if (value !== null) {
        heats[read] = value * 100;
      }
    }
    const order = one.fans.map((fan) => fan.read).join();
    if (!S.past[one.id] || S.past[one.id].order !== order) {
      S.past[one.id] = Object.assign([], { order });
    }
    const past = S.past[one.id];
    past.push([live.time, all("speed"), all("output", 100), currents, heats]);
    while (past.length > HISTORY) {
      past.shift();
    }
  }
}

function samples() {
  const all = (S.unit ? S.past[S.unit] : S.history) || [];
  return all.length ? all.filter(([time]) => time > all[all.length - 1][0] - HISTORY) : all;
}

function sourceOf(fan, id = S.unit) {
  return id ? fan.source_read : fan.source;
}

function unfed(fan, now) {
  const measured = now && (now.rpm !== null || now.output !== null);
  return Boolean(fan.source_unfed || (measured && fan.fallback !== undefined && (!S.unit || fan.source_read) && !/\d/.test(now.source_value)));
}

function ready(topic) {
  if (S.unit) {
    return topic === "fans" && fans().length;
  }
  const device = S.topics.device;
  return device && device.connected && S.topics[topic];
}

function edited(topic) {
  if (S.drafts) {
    S.drafts.add(topic);
  }
  if (S.topics[topic] === S.told[topic]) {
    S.topics[topic] = structuredClone(S.told[topic]);
  }
  return S.topics[topic];
}

function draft(index) {
  const own = S.unit ? edited("devices").devices.find((one) => one.id === S.unit) : edited("fans");
  return (own && own.fans[index]) || {};
}

const owed = { key: null, act: null, timer: 0 };

function pay() {
  const act = owed.act;
  clearTimeout(owed.timer);
  Object.assign(owed, { key: null, act: null });
  if (act) {
    act();
  }
}

function later(key, act, delay) {
  if (owed.key !== key) {
    pay();
  }
  clearTimeout(owed.timer);
  Object.assign(owed, { key, act, timer: setTimeout(pay, delay) });
}

function closeDialog(confirmed = false) {
  $("dialog").hidden = true;
  $("dialog").replaceChildren();
  $("app").inert = false;
  if (S.answer) {
    S.answer(confirmed);
    S.answer = null;
  }
}

let questions = Promise.resolve();

function question(...asked) {
  questions = questions.then(() => showQuestion(...asked));
  return questions;
}

function showQuestion(title, lines, confirm) {
  const back = document.activeElement;
  const place = [...$("panel-body").querySelectorAll(CONTROLS)].indexOf(back);
  const chose = $("panel-modes").contains(back);
  const cancel = h("button", { class: "button plate", type: "button", onclick: () => closeDialog() }, tr("Cancel"));
  const go = h("button", { class: "button plate strong", type: "button", onclick: () => closeDialog(true) }, confirm);
  $("dialog").replaceChildren(
    h(
      "div",
      { class: "dialog plate", role: "alertdialog", "aria-modal": "true", "aria-label": title },
      h("h2", null, title),
      h("ul", null, lines.map((line) => h("li", null, line))),
      h("div", { class: "buttons" }, cancel, go),
    ),
  );
  $("dialog").hidden = false;
  $("app").inert = true;
  $("flag").classList.remove("show");
  cancel.focus();
  return new Promise((resolve) => {
    S.answer = (confirmed) => {
      const rebuilt = chose ? $("panel-modes").querySelector("[aria-checked=true]") : $("panel-body").querySelectorAll(CONTROLS)[place];
      const next = back && back.isConnected ? back : rebuilt;
      if (next) {
        next.focus({ preventScroll: true });
        if (next !== back && typing()) {
          $("panel-body").focus({ preventScroll: true });
        }
      }
      resolve(confirmed);
    };
  });
}

let flagTimer = 0;

function tell(text, problem, time = problem ? 7000 : 3500) {
  const flag = $("flag");
  flag.textContent = text;
  flag.className = problem ? "flag show problem" : "flag show";
  const under = $(document.body.classList.contains("covered") ? "panel-foot" : "dock").getBoundingClientRect();
  flag.style.bottom = (under.height ? innerHeight - under.top + 8 : 16) + "px";
  flag.style.right = (under.height ? innerWidth - under.right : 0) + 12 + "px";
  clearTimeout(flagTimer);
  flagTimer = setTimeout(() => flag.classList.remove("show"), time);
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
    S.session = S.undo = null;
  }
}

function settle() {
  setTimeout(() => {
    S.asking -= 1;
    refresh();
  }, SETTLE);
}

async function ask(body) {
  S.asking += 1;
  if (body.device) {
    tell(tr("Saving…"), false, 120000);
  }
  let answer = null;
  try {
    const response = await call("POST", "/ask", JSON.stringify(body.device ? { ...body, confirm: [...S.sure, ...(body.confirm || [])] } : body));
    if (response.status === 401) {
      signOut(tr("The password is no longer right."));
      return null;
    }
    answer = await response.json();
  } catch (error) {
    answer = { ok: false, lost: true, error: tr("No connection to the Coldplate service.") };
  } finally {
    settle();
    if (body.device) {
      $("flag").classList.remove("show");
    }
  }
  if (answer.confirm) {
    // i18n: the heading of a question on the web page before a change that could slow or stop a fan or pump
    const confirmed = await question(tr("Review the Change"), answer.question, tr("Change Anyway"));
    if (!confirmed) {
      return answer;
    }
    answer.confirm.filter((token) => token.startsWith("once/")).forEach((token) => S.sure.add(token));
    return ask({ ...body, confirm: answer.confirm });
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
      tell(tr("Reload the web page and review the change again."), true);
      return answer;
    }
    const confirmed = await question(tr("This profile would act on the signal output at once."), answer.question, tr("Switch Anyway"));
    return confirmed ? ask({ ...body, "alarm-now": true }) : answer;
  }
  if (!answer.ok) {
    tell(answer.error || tr("Coldplate's service did not answer."), true);
  }
  return answer;
}

async function change(body, text, patch) {
  const topics = new Set();
  if (patch) {
    S.drafts = topics;
    patch();
    S.drafts = null;
    topics.forEach((topic) => {
      S.frozen[topic] = (S.frozen[topic] || 0) + 1;
    });
    refresh();
  }
  S.running = ask(body);
  const answer = await S.running;
  const ok = Boolean(answer && answer.ok);
  if (ok) {
    S.undo = answer.undo ? { id: answer.undo, device: body.device } : null;
    S.changed = text;
    if (text) {
      tell(text);
    }
  } else {
    S.held = {};
  }
  setTimeout(() => {
    topics.forEach((topic) => {
      S.frozen[topic] -= 1;
      if (!S.frozen[topic]) {
        S.topics[topic] = S.told[topic];
      }
    });
    if (!ok) {
      panel.key = "";
    }
    refresh();
  }, SETTLE);
  refresh();
  return answer;
}

async function undo() {
  pay();
  await S.running;
  const back = S.undo;
  if (!back) {
    return;
  }
  S.undo = null;
  S.held = {};
  sweep();
  // i18n: a short note on the web page after the button Undo took the last change back
  const answer = await change({ do: "undo", ...back }, tr("The last change is undone."));
  if (!answer || answer.lost || answer.review || answer.confirm) {
    S.undo ||= back;
    refresh();
  }
}

function take(topic, data) {
  if (topic === "history") {
    S.history = data.samples || [];
    refresh();
    return;
  }
  if (topic === "hello" && data && (data.language !== START.language || data.page !== START.version)) {
    location.reload();
    return;
  }
  S.told[topic] = data;
  if (!S.frozen[topic]) {
    S.topics[topic] = data;
  }
  if (topic === "live" && data) {
    if (data.moment) {
      S.history.push(data.moment);
      while (S.history.length > HISTORY) {
        S.history.shift();
      }
    }
    record(data);
  }
  refresh();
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
    refresh();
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
    const slow = setTimeout(() => online(false), SLOW_AFTER);
    try {
      const response = await call("GET", "/events", "", stop.signal);
      clearTimeout(slow);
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
      keep(KEPT, S.password);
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
        clearTimeout(slow);
        signOut(tr("No connection to the Coldplate service."));
        return;
      }
    }
    clearTimeout(slow);
    clearTimeout(quiet);
    stop.abort();
    if (turn !== S.listening) {
      return;
    }
    if (!document.hidden) {
      online(false);
    }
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
function parse(text) {
  const number = Number(String(text).trim().replace(",", ".").replace("−", "-"));
  return Number.isFinite(number) && String(text).trim() ? number : null;
}

function slider({ min, max, step = 1, cap = 0, label, value, written, middle, preview, send, tap }) {
  const input = h("input", { type: "range", min, max, step: "any", "aria-label": label });
  const knob = h("span", { class: "knob" });
  const half = cap ? cap / 2 : 13;
  const element = h(
    "span",
    { class: middle ? "slide middle" : "slide" },
    h("span", { class: "tube" }, h("i"), h("b")),
    middle ? h("span", { class: "zero" }) : null,
    h("span", { class: "run" }, knob),
    input,
  );
  element.style.setProperty("--half", half + "px");
  const bar = { element, held: false, value };
  const place = (next) => {
    bar.value = next;
    const part = clamp((next - min) / (max - min), 0, 1);
    element.style.setProperty("--part", part.toFixed(4));
    if (middle || !cap) {
      element.style.setProperty("--fill", (middle ? part * 2 - 1 : part).toFixed(4));
    }
    if (cap) {
      say(knob, middle ? signed(next) : next);
    }
    input.value = next;
    input.setAttribute("aria-valuetext", written(next));
  };
  const near = (next) => {
    const rounded = clamp(Math.round((next - min) / step) * step + min, min, max);
    return middle && Math.abs(rounded) < 3 ? 0 : Number(rounded.toFixed(4));
  };
  const move = (next) => {
    const wanted = near(next);
    if (wanted !== bar.value) {
      place(wanted);
      if (preview) {
        preview(wanted);
      }
    }
  };
  const commit = (delay) => {
    bar.held = true;
    const act = () => {
      bar.held = false;
      send(bar.value);
    };
    later(bar, act, delay);
  };
  input.addEventListener("keydown", (event) => {
    const by = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, PageUp: 10, PageDown: -10 }[event.key];
    const next = by ? bar.value + by * step : { Home: min, End: max }[event.key];
    if (next === undefined) {
      return;
    }
    event.preventDefault();
    place(clamp(Number(next.toFixed(4)), min, max));
    if (preview) {
      preview(bar.value);
    }
    commit(400);
  });
  input.addEventListener("input", () => {
    move(Number(input.value));
    commit(400);
  });
  let from = null;
  let tapped = false;
  const across = () => element.clientWidth - 2 * half;
  element.addEventListener("pointerdown", (event) => {
    if (event.button) {
      return;
    }
    const touch = event.pointerType === "touch";
    tapped = touch;
    from = { x: event.clientX, value: bar.value, start: bar.value, touch, moved: false };
    if (!touch) {
      element.setPointerCapture(event.pointerId);
      event.preventDefault();
      input.focus({ focusVisible: false });
      const at = min + ((event.clientX - element.getBoundingClientRect().left - half) / across()) * (max - min);
      bar.held = true;
      S.dragging = true;
      if (Math.abs(at - bar.value) > (max - min) * 0.06) {
        move(at);
        from.value = bar.value;
      }
    }
  });
  element.addEventListener("pointermove", (event) => {
    if (!from) {
      return;
    }
    const by = event.clientX - from.x;
    if (!from.moved) {
      if (Math.abs(by) < (from.touch ? 6 : 1)) {
        return;
      }
      from.moved = true;
      tapped = false;
      bar.held = true;
      S.dragging = true;
      if (from.touch) {
        element.setPointerCapture(event.pointerId);
        from.x += Math.sign(by) * 6;
        return;
      }
    }
    move(from.value + (by / across()) * (max - min));
  });
  const done = (event) => {
    if (!from) {
      return;
    }
    const { start, moved } = from;
    from = null;
    bar.held = false;
    S.dragging = false;
    if (event.type === "pointercancel" && moved) {
      place(start);
      if (preview) {
        preview(start);
      }
    }
    if (bar.value !== start) {
      commit(0);
    } else if (glass.aim) {
      letGo();
    }
    refresh();
  };
  element.addEventListener("click", () => {
    if (tapped && tap) {
      tap();
    }
  });
  element.addEventListener("pointerup", done);
  element.addEventListener("pointercancel", done);
  bar.set = (next, amount) => {
    if (!bar.held) {
      place(next);
    }
    if (amount !== undefined) {
      pour(element, amount, next);
    }
  };
  place(value);
  return bar;
}

function pour(element, output, base) {
  const [low, high] = [Math.min(output, base), Math.max(output, base)];
  const apart = high - low >= 1.5;
  element.classList.toggle("more", apart && output > base);
  element.classList.toggle("less", apart && output < base);
  for (const [name, percent] of [["--fill", apart ? low : output], ["--low", low], ["--span", high - low]]) {
    element.style.setProperty(name, clamp(percent / 100, 0, 1).toFixed(4));
  }
}

function level(tap, pull) {
  const element = h("span", { class: "slide shown", "aria-hidden": "true" }, h("span", { class: "tube" }, h("i"), h("b")));
  let from = null;
  element.addEventListener("pointerdown", (event) => {
    from = event.button ? null : event.clientX;
  });
  element.addEventListener("pointermove", (event) => {
    if (from !== null && Math.abs(event.clientX - from) > 12) {
      from = null;
      pull();
    }
  });
  element.addEventListener("pointercancel", () => {
    from = null;
  });
  element.addEventListener("click", () => {
    if (from !== null) {
      from = null;
      tap();
    }
  });
  return { element, set: (output, base = output) => pour(element, output, base) };
}

function stepper(less, more, act) {
  return h(
    "div",
    { class: "stepper" },
    h("button", { class: "step plate", type: "button", "aria-label": less, onclick: () => act(-1) }, icon("minus")),
    h("button", { class: "step plate", type: "button", "aria-label": more, onclick: () => act(1) }, icon("plus")),
  );
}

function radios(box) {
  box.addEventListener("keydown", (event) => {
    const by = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
    if (!by) {
      return;
    }
    event.preventDefault();
    const all = [...box.children].filter((one) => !one.disabled);
    const next = all[(all.indexOf(document.activeElement) + by + all.length) % all.length];
    if (next) {
      next.focus();
    }
  });
  return box;
}

function numberInput({ value, scale = 1, decimals = 0, min = 0, max, unit, label, send, big }) {
  const input = h("input", {
    class: big ? "number big" : "number",
    type: "text",
    inputmode: min < 0 ? "text" : "decimal",
    autocomplete: "off",
    "aria-label": label,
    value: fixed(value, scale, decimals),
    onfocus: () => input.select(),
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
      const raw = clamp(Math.round(typed * scale), min, max);
      input.value = fixed(raw, scale, decimals);
      send(raw);
    },
  });
  return h("span", { class: "typed" }, h("span", { class: big ? "field bare" : "field plate" }, input), unit ? h("span", { class: "unit" }, unit) : null);
}

function row(label, control) {
  return h("div", { class: "row" }, h("span", { class: "label" }, label), control);
}

function numberRow(label, options) {
  return row(label, numberInput({ ...options, label }));
}

function textRow(label, value, most, send) {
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
  return row(label, h("span", { class: "field plate" }, input));
}

function select(label, options, chosen, send) {
  const element = h(
    "select",
    {
      "aria-label": label,
      onchange: () => {
        const value = element.value;
        element.blur();
        send(value);
      },
    },
    options.map(([value, text]) => h("option", { value: String(value), selected: String(value) === String(chosen) }, text)),
  );
  return h("span", { class: "select plate" }, element, icon("chevron-down"));
}

function selectRow(label, options, chosen, send) {
  return row(label, select(label, options, chosen, send));
}

function toggle(label, on, send) {
  return h("button", { class: "switch", type: "button", role: "switch", "aria-checked": String(on), onclick: () => send(!on) }, h("span", null, label), h("i"));
}

function button(text, send, kind) {
  return h("button", { class: "button plate" + (kind ? " " + kind : ""), type: "button", onclick: send }, text);
}

function buttons(...all) {
  return h("div", { class: "buttons" }, all);
}

function note(text, warning) {
  return h("p", { class: warning ? "note warning" : "note" }, warning ? icon("warning-outline") : null, h("span", null, text));
}

function fold(name, title, body, warning) {
  const element = h(
    "details",
    {
      class: "fold",
      open: S.opened.has(name),
      ontoggle: () => {
        if (element.open) {
          S.opened.add(name);
        } else {
          S.opened.delete(name);
        }
      },
    },
    h(
      "summary",
      { onclick: () => requestAnimationFrame(() => element.open && element.scrollIntoView({ block: "nearest" })) },
      h("span", null, title),
      warning ? icon("warning-outline") : null,
      icon("chevron-down"),
    ),
    h("div", { class: "folded" }, body),
  );
  return element;
}
const TINTS = [
  [20, [44, 132, 186]],
  [29, [42, 157, 143]],
  [37, [42, 157, 143]],
  [41, [188, 160, 48]],
  [44, [196, 150, 44]],
  [46, [206, 58, 70]],
];
const SHAPES = {
  back: (at) => Math.sin(at) * 6 + Math.sin(2 * at + 1) * 2,
  water: (at) => Math.sin(at + 2.2) * 6.5 + Math.sin(3 * at) * 1.6,
  front: (at) => Math.sin(2 * at + 0.6) * 4 + Math.sin(at + 4) * 4,
};
const REST_AFTER = 60000;
const glass = { aim: null, amounts: [], facets: [], numbers: [], waves: [], movers: [], swell: -1, tint: "", key: "" };
const plates = [];
const dock = { key: "", trim: null };
const inputBars = { key: "", bars: [] };
const chips = { key: "", values: [] };
const tiles = { key: "", cells: [] };
let resting = false;
let restTimer = 0;

function mix(first, second, part) {
  return first.map((value, at) => value + (second[at] - value) * part);
}

function octagon(half, middle = 150) {
  const short = half * 0.41421;
  return [
    [-short, -half],
    [short, -half],
    [half, -short],
    [half, short],
    [short, half],
    [-short, half],
    [-half, short],
    [-half, -short],
  ].map(([x, y]) => [middle + x, middle + y]);
}

function line(points) {
  return "M" + points.map(([x, y]) => x.toFixed(2) + " " + y.toFixed(2)).join("L");
}

function metal(light) {
  const [dark, copper, bright] = [[104, 58, 34], [216, 142, 97], [251, 214, 186]];
  return `rgb(${(light < 0.5 ? mix(dark, copper, light * 2) : mix(copper, bright, light * 2 - 1)).map(Math.round)})`;
}

function band(ring, defs, outer, inner, name, turned, flat) {
  outer.forEach((from, at) => {
    const to = outer[(at + 1) % 8];
    const angle = -Math.PI / 2 + (at * Math.PI) / 4;
    const towards = 0.5 + 0.5 * Math.cos(angle + Math.PI * 0.66);
    const light = 0.16 + (turned ? 1 - towards : towards) * (flat ? 0.5 : 0.74);
    const id = `metal-${name}-${at}`;
    const stops = [[0, -0.05], [0.38, 0.09], [0.5, 0.04], [1, -0.08]];
    defs.append(
      svg(
        "linearGradient",
        { id, gradientUnits: "userSpaceOnUse", x1: from[0], y1: from[1], x2: to[0], y2: to[1] },
        stops.map(([offset, by]) => svg("stop", { offset, "stop-color": metal(clamp(light + by, 0, 1)) })),
      ),
    );
    ring.append(svg("path", { d: line([from, to, inner[(at + 1) % 8], inner[at]]) + "Z", fill: `url(#${id})` }));
  });
}

function waveLayer(name, parts) {
  const paths = parts.map(([kind, low]) => {
    const path = svg("path", { class: kind, fill: name === "water" && kind === "body" ? "url(#sea)" : null });
    glass.waves.push([SHAPES[name], path, low, kind === "body"]);
    return path;
  });
  const picture = svg("svg", { viewBox: "0 0 488 300", preserveAspectRatio: "none" });
  if (name === "water") {
    picture.append(
      svg(
        "defs",
        null,
        svg("linearGradient", { id: "sea", x1: 0, y1: 0, x2: 0, y2: 1 }, svg("stop", { offset: 0.03, class: "sea-top" }), svg("stop", { offset: 0.62, class: "sea-low" })),
      ),
    );
  }
  picture.append(...paths);
  return h("div", { class: `wave ${name}` }, picture);
}

function buildGlass() {
  const defs = svg("defs");
  const ring = svg("svg", { viewBox: "0 0 300 300", class: "ring", "aria-hidden": "true" }, defs);
  const [outside, lip, inside, bevel] = [octagon(148), octagon(144.5), octagon(120), octagon(115.5)];
  const corners = [[0, 0], [1, 0], [0, 1], [1, 1]].map(([right, low]) => {
    const [x, y] = [(at) => (right ? 300 - at : at), (at) => (low ? 300 - at : at)];
    return line([[x(28), y(28)], [x(64), y(28)], [x(28), y(64)]]) + "Z";
  });
  ring.append(svg("path", { class: "cover", d: corners.join("") }));
  for (let mark = 25; mark <= 45; mark += 1) {
    const y = 200 - (mark - 25) * 5;
    const long = mark % 5 === 0;
    ring.append(svg("line", { class: long ? "tick long" : "tick", x1: 265, x2: long ? 252 : 259, y1: y, y2: y }));
    if (mark % 10 === 0) {
      ring.append(svg("text", { class: "tick-text", x: 248, y: y + 4.2 }, String(mark)));
    }
  }
  glass.pointer = svg("path", { class: "pointer", d: "M266 0L256 -4.5L256 4.5Z" });
  ring.append(glass.pointer);
  ring.append(svg("path", { class: "gleam", d: "M103 39L118 39L39 118L39 103Z M126 39L131 39L39 131L39 126Z" }));
  band(ring, defs, outside, lip, "lip", false, false);
  band(ring, defs, lip, inside, "face", false, true);
  band(ring, defs, inside, bevel, "bevel", true, false);
  const fills = svg("svg", { viewBox: "0 0 300 300", class: "fills", "aria-hidden": "true" });
  const taps = svg("svg", { viewBox: "0 0 300 300", class: "taps", "aria-hidden": "true" });
  const [centre, edge, deep, far] = [octagon(132), octagon(114), octagon(100), octagon(149)];
  centre.forEach((from, at) => {
    const next = (at + 1) % 8;
    const to = centre[next];
    const [a, b, n] = [mix(from, to, 0.2), mix(from, to, 0.93), mix(from, to, 0.085)];
    ring.append(
      svg("line", { class: "groove low", x1: a[0], y1: a[1] + 0.9, x2: b[0], y2: b[1] + 0.9 }),
      svg("line", { class: "groove", x1: a[0], y1: a[1], x2: b[0], y2: b[1] }),
      (glass.numbers[at] = svg("text", { class: at === 3 || at === 4 ? "facet-number light" : "facet-number", x: n[0], y: n[1] + 4.5 })),
    );
    const amount = svg("path", { class: "amount", d: line([mix(from, to, 0.215), mix(from, to, 0.915)]), pathLength: 100, "stroke-dasharray": "0 300" });
    const facet = svg("path", { class: "facet", d: line([far[at], far[next], edge[next], edge[at]]) + "Z" });
    amount.style.setProperty("--at", at);
    fills.append(amount, facet);
    glass.amounts.push(amount);
    glass.facets.push(facet);
    taps.append(svg("path", { d: line([outside[at], outside[next], deep[next], deep[at]]) + "Z", onclick: () => fans()[at] && go("fans", at + 1) }));
  });
  const bubbles = svg("svg", { viewBox: "0 0 488 300" });
  for (const [x, y, r] of [[18, 60, 1.6], [47, 118, 2.4], [80, 42, 1.2], [96, 160, 1.7], [131, 84, 2], [150, 200, 2.6], [172, 52, 1.5], [199, 140, 1.3], [226, 98, 2.1]]) {
    bubbles.append(svg("circle", { class: "bubble", cx: x, cy: y, r }), svg("circle", { class: "bubble", cx: x + 244, cy: y, r }));
  }
  const back = waveLayer("back", [["body", 0], ["crest", 0]]);
  const water = waveLayer("water", [["body", 0], ["fine", 13], ["fine", 30], ["crest", 0]]);
  const front = waveLayer("front", [["body", 0], ["crest", 0]]);
  const drift = h("div", { class: "wave" }, bubbles);
  glass.seas = [h("div", { class: "sea" }, back, water, drift), h("div", { class: "sea" }, front)];
  glass.degrees = h("span", { "data-live": true });
  glass.tenths = h("span");
  glass.unit = h("small");
  glass.trend = h("p", { class: "trend" });
  glass.name = h("span");
  glass.choice = h("select", { onchange: () => chooseGlass(glass.choice.value) });
  glass.verdict = h("p", { class: "verdict", role: "status" });
  $("glass").append(
    h("div", { class: "pane" }, glass.seas[0]),
    h("div", { class: "reading" }, h("p", { class: "degrees" }, glass.degrees, h("span", { class: "beside" }, glass.unit, glass.tenths)), glass.trend),
    h("div", { class: "pane" }, glass.seas[1]),
    glass.verdict,
    ring,
    fills,
    taps,
    h("label", { class: "what" }, glass.name, icon("chevron-down"), glass.choice),
  );
  const across = [{ transform: "translateX(-50%)" }, { transform: "translateX(0)" }];
  for (const [element, time] of [[back, 15000], [water, 9500], [front, 7000], [drift, 8200]]) {
    glass.movers.push({ element, frames: across, time });
  }
  for (const element of document.querySelectorAll(".slot i")) {
    glass.movers.push({ element, frames: [{ transform: "translateX(0)" }, { transform: "translateX(24px)" }], time: 700 });
  }
  for (const [id, name] of [["corner-first", "first"], ["corner-second", "second"], ["corner-flow", "flow"], ["corner-pump", "pump"]]) {
    const parts = { box: $(id), name: h("small"), value: h("b"), unit: h("u") };
    parts.box.append(parts.name, parts.value, parts.unit);
    glass[name] = parts;
  }
}

function move(mover, rate) {
  if (calm.matches || resting) {
    if (mover.motion) {
      mover.motion.pause();
      mover.rate = 0;
    }
    return;
  }
  const next = Math.round(rate * 50) / 50;
  if (mover.rate === next) {
    return;
  }
  mover.rate = next;
  mover.motion ||= mover.element.animate(mover.frames, { duration: mover.time, iterations: Infinity });
  if (next === 0) {
    mover.motion.pause();
  } else {
    mover.motion.updatePlaybackRate(next);
    mover.motion.play();
  }
}

function stir() {
  clearTimeout(restTimer);
  restTimer = setTimeout(() => {
    resting = true;
    refresh();
  }, REST_AFTER);
  if (resting) {
    resting = false;
    refresh();
  }
}

function turner(pump) {
  const vane = Array.from({ length: 6 }, (_, at) => {
    const angle = (at * Math.PI) / 3;
    const point = (by, far) => (12 + Math.cos(angle + by) * far).toFixed(2) + " " + (12 + Math.sin(angle + by) * far).toFixed(2);
    return `M${point(0, 3.6)}Q${point(0.35, 6)} ${point(0.9, 7.6)}L${point(1.12, 7.3)}Q${point(0.62, 5.2)} ${point(0.5, 3.4)}Z`;
  });
  const drawn = pump
    ? svg(
        "svg",
        { viewBox: "0 0 24 24" },
        svg("path", {
          d: "M12 1.5A10.5 10.5 0 1 0 12 22.5A10.5 10.5 0 1 0 12 1.5ZM12 3.4A8.6 8.6 0 1 1 12 20.6A8.6 8.6 0 1 1 12 3.4Z",
          "fill-rule": "evenodd",
        }),
        svg("path", { d: vane.join("") }),
        svg("circle", { cx: 12, cy: 12, r: 2.4 }),
      )
    : icon("fan");
  const element = h("span", { class: "rotor", "aria-hidden": "true" }, drawn);
  return { element, frames: [{ transform: "rotate(0deg)" }, { transform: "rotate(360deg)" }], time: 1200 };
}

function named({ read, name }, id = S.unit) {
  const own = ((other(id) || {}).sensors || []).find((sensor) => sensor.read === read);
  return own ? own.name : name;
}

function gauge(id) {
  const first = parts(id)[0];
  return id && first && /^(pressure|power)$/.test(first.read) ? first : null;
}

function heats(id = S.unit) {
  const live = S.topics.live || {};
  const all = id
    ? (gauge(id) ? [] : parts(id)).map((part) => ({ raw: part.read, name: named(part, id), value: degrees((live.host || [])[part.at]) }))
    : ((S.topics.sensors && S.topics.sensors.sensors) || []).map((sensor, raw) => ({ raw, name: sensor.name, value: degrees((live.sources || {})[raw]) }));
  return all.filter((heat) => heat.value !== null);
}

function glassKey(id) {
  return id ? KEPT_GLASS + "/" + id : KEPT_GLASS;
}

function glassHeat(all, id = S.unit) {
  const wanted = [kept(glassKey(id)), S.usual[id]].map((raw) => all.find((heat) => String(heat.raw) === raw));
  const chosen = wanted.find(Boolean);
  if (chosen) {
    return chosen;
  }
  const uses = (raw) => {
    const measured = id ? !raw.startsWith("soft") : raw < 4;
    return (measured ? 100 : 0) + fans(id).filter((fan) => (fan.mode === 1 || fan.mode === 2) && sourceOf(fan, id) === raw).length;
  };
  const best = all.reduce((most, heat) => (most && uses(most.raw) >= uses(heat.raw) ? most : heat), null);
  if (best && (id ? (other(id) || {}).ready : fans(id).length)) {
    S.usual[id] ??= String(best.raw);
  }
  return best;
}

function chooseGlass(raw) {
  keep(glassKey(S.unit), raw);
  glass.choice.blur();
  refresh();
}

function flowNow() {
  if (!S.unit) {
    const sensors = S.topics.sensors && S.topics.sensors.sensors;
    const flow = S.topics.live && S.topics.live.moment ? S.topics.live.moment[5] / 10 : 0;
    return { name: sensors ? sensors[4].name : tr("Flow"), flow, metered: flow > 0 || S.history.some((moment) => moment[5] > 0) };
  }
  const part = parts(S.unit).find(({ read, at }) => read.startsWith("flow") && /\d/.test(((S.topics.live || {}).host || [])[at]));
  return part ? { read: part.read, name: named(part), flow: amount(reading(S.unit + part.read)), metered: true } : { flow: 0, metered: false };
}

function swell(size) {
  if (size === glass.swell) {
    return;
  }
  glass.swell = size;
  for (const [shape, path, low, body] of glass.waves) {
    const points = [];
    for (let x = 0; x <= 488; x += 4) {
      points.push([x, 14 + low + shape((x / 244) * 2 * Math.PI + low * 0.05) * size * (1 - low / 60)]);
    }
    path.setAttribute("d", body ? line(points) + "L488 300L0 300Z" : line(points));
  }
}

function tint(value) {
  const warmth = Math.round(value * 2) / 2;
  let colour = TINTS[0][1];
  for (let at = 1; at < TINTS.length; at += 1) {
    const [[from, first], [to, second]] = [TINTS[at - 1], TINTS[at]];
    if (warmth > from) {
      colour = mix(first, second, clamp((warmth - from) / (to - from), 0, 1));
    }
  }
  const text = `rgb(${colour.map(Math.round)})`;
  if (text !== glass.tint) {
    glass.tint = text;
    document.documentElement.style.setProperty("--liquid", text);
  }
}

function aim(name, value, before, unit, index = -1) {
  clearTimeout(glass.letting);
  // i18n: under a value that is being dragged: what it was before, with its unit
  glass.aim = { name, value, before: trf("was {0}", `${before} ${unit}`), unit, index };
  refresh();
}

function letGo() {
  clearTimeout(glass.letting);
  glass.letting = setTimeout(() => {
    glass.aim = null;
    refresh();
  }, 900);
}

function trend(heat) {
  const all = samples();
  const first = all[0];
  if (!heat || all.length < 60 || typeof first[4][heat.raw] !== "number") {
    return "";
  }
  const minutes = Math.round((all[all.length - 1][0] - first[0]) / 60);
  const change = Math.round(heat.value * 10 - first[4][heat.raw] / 10) / 10;
  // i18n: under a temperature: how much it changed, in kelvin with a sign, within the last minutes
  return trf("{0} K in {1} min", signed(change), minutes);
}

function corner(place, shown) {
  place.box.hidden = !shown;
  if (shown) {
    say(place.name, shown[0]);
    say(place.value, shown[1]);
    say(place.unit, shown[2]);
  }
}

function alarms() {
  const { device, live } = S.topics;
  return (device && device.connected && live && live.alarms) || [];
}

function trouble() {
  const device = S.topics.device;
  if (S.unit) {
    return unit().problem;
  }
  if (!device || device.connected) {
    return "";
  }
  return device.missing ? tr("No Aqua Computer device is connected.") : device.problem;
}

function verdict() {
  if (S.online === false || trouble()) {
    return ["off", tr("Not connected")];
  }
  if (!S.topics.live) {
    return ["off", ""];
  }
  if (!S.unit && alarms().length) {
    return ["alarm", tr("Alarm")];
  }
  return ["fine", S.unit ? tr("Connected") : tr("No alarms")];
}

function drawGlass() {
  const all = heats();
  const heat = glassHeat(all);
  const main = gauge(S.unit);
  const [state, words] = verdict();
  const value = heat ? heat.value : 25;
  tint(value);
  const level = main && amount(reading(S.unit + "level"));
  const surface = clamp(level ? 100 - level : ((200 - (value - 25) * 5 - 28.8) / 242.4) * 100, 6, 92);
  for (const sea of glass.seas) {
    sea.style.transform = `translateY(${(S.entered ? surface : 100).toFixed(2)}%)`;
  }
  const { name: flowName, flow, metered, read: flowRead } = flowNow();
  const pump = fans().findIndex((fan) => fan.pump);
  const pumping = pump >= 0 && fanNow(pump) ? fanNow(pump).rpm : null;
  glass.shown = [heat && heat.raw, main && main.read, flowRead];
  const drive = metered ? flow / 100 : (pumping || 0) / 2000;
  swell(Math.round(clamp(drive, 0, 1.4) * 8) / 8);
  glass.movers.forEach((mover) => move(mover, state === "off" ? 0 : clamp(drive, 0, 3)));
  const known = heat && state !== "off";
  const aimed = glass.aim;
  const [number, unitName] = main && state !== "off" ? reading(S.unit + main.read).split(" ") : [known ? heat.value.toFixed(1) : NOTHING, "°C"];
  const [whole, tenths] = number.split(".");
  $("glass").classList.toggle("aimed", Boolean(aimed));
  $("glass").classList.toggle("gauge", Boolean(main));
  say(glass.degrees, aimed ? aimed.value : whole);
  say(glass.tenths, aimed || !tenths ? "" : "." + tenths);
  say(glass.unit, aimed ? aimed.unit : unitName);
  say(glass.name, aimed ? aimed.name : heat ? heat.name : main ? main.name : tr("Temperature"));
  say(glass.trend, aimed ? aimed.before : known ? trend(heat) : "");
  glass.pointer.style.transform = `translateY(${clamp(200 - (value - 25) * 5, 96, 204).toFixed(1)}px)`;
  const key = JSON.stringify([all.map((one) => [one.raw, one.name]), heat && heat.raw]);
  if (key !== glass.key && document.activeElement !== glass.choice) {
    glass.key = key;
    // i18n: the choice of the temperature that the web page shows largest
    glass.choice.setAttribute("aria-label", tr("Temperature in the glass"));
    glass.choice.parentElement.classList.toggle("only", all.length < 2);
    glass.choice.replaceChildren(...all.map((one) => h("option", { value: one.raw, selected: one === heat }, one.name)));
  }
  const more = S.unit ? [] : all.filter((one) => one !== heat);
  corner(glass.first, more[0] && [more[0].name, more[0].value.toFixed(1), "°C"]);
  corner(glass.second, more[1] && [more[1].name, more[1].value.toFixed(1), "°C"]);
  corner(glass.flow, metered && [flowName, flow.toFixed(1), "l/h"]);
  corner(glass.pump, pump >= 0 && [fans()[pump].name, pumping === null ? NOTHING : pumping, "rpm"]);
  if (glass.verdict.dataset.state !== state || glass.verdict.textContent !== words) {
    glass.verdict.dataset.state = state;
    $("hero").dataset.state = state;
    glass.verdict.replaceChildren(...(words ? [icon(state === "fine" ? "check-circle" : "warning"), h("span", null, words)] : []));
  }
}

function reason(fan, now) {
  if (now && now.boosting) {
    return ["fan", tr("Start boost"), ""];
  }
  if (now && now.no_speed) {
    return ["warning", tr("No speed signal"), "bad"];
  }
  if (fan.mode === null) {
    const measured = ["voltage", "power"].map((part) => reading(S.unit + fan.read + "/" + part)).filter((text) => text !== NOTHING);
    return fan.control_name ? ["mode-target", fan.control_name, ""] : ["gauge", measured.join(" · "), ""];
  }
  if (fan.mode === 0) {
    return ["mode-preset", tr("Preset"), ""];
  }
  if (fan.mode < 3 && unfed(fan, now)) {
    return ["warning", tr("Fallback power"), "bad"];
  }
  if (fan.mode === 1) {
    // i18n: why a fan runs as it does: it keeps this temperature
    return ["mode-target", trf("Target {0} °C", fixed(fan.target, 100, 1)), ""];
  }
  if (fan.mode === 2) {
    // i18n: why a fan runs as it does: its curve is read at this temperature
    return ["mode-curve", trf("Curve at {0}", (now && now.source_value) || NOTHING), ""];
  }
  const leader = fans()[fan.mode - 3];
  // i18n: why a fan runs as it does: it does what the fan with this name does
  return ["follow", trf("Follows {0}", leader ? leader.name : fan.mode - 2), ""];
}

function trimOf(index) {
  const trim = S.topics.overrides && S.topics.overrides.trim;
  return trim && trim.fans.includes(index) ? trim.offset || 0 : 0;
}

function hold(key, value) {
  S.held[key] = { value, until: performance.now() + (S.unit ? 60000 : 2500) };
}

function holding(key, now) {
  const held = S.held[key];
  return held && held.until > performance.now() && now !== held.value ? held.value : now;
}

function sweep() {
  $("home").classList.add("sweep");
  clearTimeout(dock.sweeping);
  dock.sweeping = setTimeout(() => $("home").classList.remove("sweep"), 2500);
}

function gone(index) {
  if (!fans()[index]) {
    tell(tr("This device is no longer connected."), true);
  }
  return !fans()[index];
}

async function setPower(index, percent) {
  if (gone(index)) {
    return;
  }
  const key = "fan" + index;
  hold(key, percent);
  // i18n: a short note on the web page after a change: {0} is the name of a fan, {1} its power in percent
  await change(here({ do: "fan", fan: index + 1, key: "power", value: percent * 100 }), trf("{0}: {1} %", fans()[index].name, percent), () => {
    draft(index).power = percent * 100;
  });
  if (S.unit && S.held[key]) {
    S.held[key].until = performance.now() + 4000;
  }
}

function offer(index) {
  const now = fanNow(index);
  const plate = plates[index];
  if (!now || now.output === null || plate.offer) {
    return;
  }
  const percent = Math.round(now.output / 100);
  const close = () => {
    plate.offer.remove();
    plate.offer = null;
  };
  plate.offer = button(
    // i18n: a button on the card of a fan that a controller sets: gives it this fixed power instead
    trf("Hold at {0} %", percent),
    () => {
      close();
      change(here({ do: "hold", fan: index + 1, power: percent * 100 }), trf("{0}: {1} %", fans()[index].name, percent), () => {
        Object.assign(draft(index), { mode: 0, power: clamp(percent * 100 - now.input_offset - now.output_offset, 0, 10000) });
      });
    },
    "hold",
  );
  plate.element.append(plate.offer);
  setTimeout(() => plate.offer && close(), 6000);
}

function plug(fan, index) {
  return S.unit ? (/^fan(\d+)$/.exec(fan.read) || [])[1] : String(index + 1);
}

function numberOf(fan, index) {
  const number = plug(fan, index);
  return number && !(fan.name.endsWith(" " + number) && fan.name.length < 14) ? number : "";
}

function place(fan, index) {
  const number = numberOf(fan, index);
  return number ? h("span", { class: "place" }, number) : null;
}

function has(fan, part) {
  return !S.unit || readings().places.has(S.unit + fan.read + "/" + part);
}

function buildFan(index, fan) {
  const spin = turner(fan.pump);
  const plate = { spin, rpm: h("b"), percent: h("b"), why: h("p", { class: "why", id: `why-${index}` }), whyKey: "" };
  const drags = fan.mode === 0 && !fan.pump;
  const open = () => go("fans", index + 1);
  plate.bar = drags
    ? slider({
        min: 0,
        max: 100,
        label: trf("{0}: power", fan.name),
        value: fan.power / 100,
        written: (value) => value + " %",
        cap: 30,
        preview: (value) => {
          say(plate.percent, value);
          aim(fan.name, value, fans()[index].power / 100, "%", index);
        },
        send: (value) => {
          letGo();
          setPower(index, value);
        },
        tap: open,
      })
    : level(open, () => (fan.pump || !fan.modes ? open() : offer(index)));
  plate.element = h(
    "article",
    { class: has(fan, "output") ? "fan plate" : "fan plate dry" },
    h("button", { class: "open", type: "button", "aria-labelledby": `name-${index}`, "aria-describedby": `rpm-${index} why-${index}`, onclick: open }),
    h("h3", { class: "fan-name", id: `name-${index}` }, place(fan, index), fan.name),
    spin.element,
    h("p", { class: "rpm", id: `rpm-${index}` }, plate.rpm, "rpm"),
    h("p", { class: "percent" }, plate.percent, " %"),
    plate.bar.element,
    plate.why,
  );
  plate.element.style.setProperty("--at", index);
  for (const [name, on] of [["pointerenter", true], ["pointerleave", false]]) {
    plate.element.addEventListener(name, (event) => event.pointerType === "mouse" && glass.facets[index]?.classList.toggle("near", on));
  }
  return plate;
}

function shift(index) {
  const topic = S.topics.overrides;
  const fan = fans()[index];
  return S.unit || !topic || fan.mode > 2 ? 0 : topic.overrides[index].output_offset;
}

function drawFans() {
  const list = ready("fans") ? fans() : [];
  while (plates.length > list.length) {
    plates.pop().element.remove();
  }
  list.forEach((fan, index) => {
    const key = [S.unit, fan.name, fan.pump, fan.mode === 0, fan.modes, has(fan, "output")].join("\n");
    let plate = plates[index];
    if (!plate || (plate.key !== key && !plate.bar.held)) {
      const fresh = buildFan(index, fan);
      fresh.key = key;
      if (plate) {
        plate.spin.motion?.cancel();
        plate.element.replaceWith(fresh.element);
      } else {
        $("fans").insertBefore(fresh.element, $("fans").children[index] || null);
      }
      plates[index] = plate = fresh;
    }
    const now = fanNow(index);
    const drags = fan.mode === 0 && !fan.pump;
    const known = Boolean(now && now.output !== null);
    const output = known ? now.output / 100 : 0;
    const own = shift(index);
    if (drags) {
      plate.bar.set(fan.power / 100, output);
    } else {
      const added = fan.mode > 2 || output <= 0 || output >= 100 ? 0 : own + trimOf(index);
      plate.bar.set(output, clamp(output - added, 0, 100));
    }
    say(plate.rpm, now && now.rpm !== null ? now.rpm : NOTHING);
    if (!plate.bar.held) {
      const percent = known ? Math.round(output) : NOTHING;
      say(plate.percent, drags ? holding("fan" + index, percent) : percent);
    }
    const [picture, words, state] = reason(fan, now);
    const whyKey = [picture, words, own].join("\n");
    if (plate.whyKey !== whyKey) {
      plate.whyKey = whyKey;
      plate.why.replaceChildren(icon(picture), h("span", null, words), own ? h("b", null, signed(own) + " %") : "");
    }
    const chosen = glass.aim ? glass.aim.index === index : S.page === "fans" ? S.fan === index : wide.matches && S.page === "home" && S.fan === index;
    plate.element.classList.toggle("chosen", chosen && wide.matches);
    plate.element.classList.toggle("bad", state === "bad");
    move(plate.spin, now && S.online ? (now.rpm || 0) / 1000 : 0);
    if (index < TILES) {
      glass.facets[index].classList.toggle("chosen", chosen && (wide.matches || Boolean(glass.aim)));
      glass.amounts[index].setAttribute("stroke-dasharray", `${output.toFixed(1)} 300`);
      glass.amounts[index].classList.toggle("bad", state === "bad");
    }
  });
  glass.numbers.forEach((number, at) => {
    const fan = list[at];
    say(number, fan ? (S.unit ? (/\d+$/.exec(fan.read) || [""])[0] : at + 1) : "");
    if (!fan) {
      glass.amounts[at].setAttribute("stroke-dasharray", "0 300");
      glass.facets[at].classList.remove("chosen");
    }
  });
  drawTiles(list);
  $("fans").hidden = !list.length && !tiles.cells.length;
}

function drawTiles(list) {
  const values = (S.topics.live && S.topics.live.host) || [];
  const spare = ({ read, at }) =>
    !/^(firmware|profile|starts|alarms)$/.test(read) && !glass.shown.includes(read) && !list.some((fan) => read.startsWith(fan.read + "/")) && /\d/.test(values[at]);
  const shown = S.unit && !unit().problem ? parts(S.unit).filter(spare).slice(0, Math.max(0, TILES - list.length)) : [];
  const key = JSON.stringify([S.unit, shown.map((part) => [part.read, named(part)])]);
  if (key !== tiles.key) {
    tiles.key = key;
    tiles.cells.forEach((cell) => cell.element.remove());
    tiles.cells = shown.map((part) => {
      const cell = { value: h("b"), unit: h("small") };
      const lines = [h("span", { class: "fan-name" }, named(part)), h("span", { class: "rpm" }, cell.value, cell.unit)];
      cell.element = h("button", { class: "fan plate told", type: "button", onclick: () => go("readings") }, lines);
      return cell;
    });
    $("fans").append(...tiles.cells.map((cell) => cell.element));
  }
  shown.forEach(({ at }, which) => {
    const [value, ...rest] = values[at].split(" ");
    say(tiles.cells[which].value, value);
    say(tiles.cells[which].unit, rest.join(" "));
  });
}

function headline(id) {
  const heat = glassHeat(heats(id), id);
  const values = (S.topics.live && S.topics.live.host) || [];
  return heat ? heat.value.toFixed(1) + " °C" : parts(id).map(({ at }) => values[at]).find((text) => /\d/.test(text)) || NOTHING;
}

function reveal(cell) {
  const [strip, box] = [cell.parentElement.getBoundingClientRect(), cell.getBoundingClientRect()];
  cell.parentElement.scrollLeft += Math.min(0, box.left - strip.left - 8) + Math.max(0, box.right - strip.right + 8);
}

function useDevice(id) {
  Object.assign(S, { unit: id, fan: 0, point: null, auto: null, flowPick: null, factors: false, choosing: null, held: {} });
  glass.aim = null;
  const first = parts(id)[0];
  if (id && first) {
    S.opened.add("group " + first.group);
  }
}

function showDevice(id) {
  pay();
  useDevice(id);
  if (S.page === "fans" || S.part) {
    location.replace(S.part ? "#/readings" : "#/home");
  }
}

function chooseDevice(id) {
  keep(KEPT_DEVICE, id);
  if (id !== S.unit) {
    if (typing()) {
      document.activeElement.blur();
    }
    sweep();
    showDevice(id);
    refresh();
  }
}

function settleDevice() {
  const all = devices();
  if (!S.topics.device || !S.topics.devices || !all.length || S.dragging || typing()) {
    return;
  }
  const wanted = all.find((one) => one.id === kept(KEPT_DEVICE));
  if (!S.settled && wanted) {
    const fan = S.fan;
    useDevice(wanted.id);
    S.fan = fan;
  } else if (!all.some((one) => one.id === S.unit)) {
    if (S.settled && performance.now() - S.seen < LOST_FOR) {
      return;
    }
    showDevice((wanted || all[0]).id);
  }
  S.settled = true;
  S.seen = performance.now();
}

function drawDevices() {
  const all = devices();
  const several = all.length > 1;
  $("home").classList.toggle("several", several);
  $("devices").hidden = !several;
  const key = several ? JSON.stringify([S.unit, all.map((one) => [one.id, one.title, Boolean(one.problem)])]) : "";
  if (key !== chips.key) {
    chips.key = key;
    const had = $("devices").contains(document.activeElement);
    chips.values = [];
    $("devices").replaceChildren(
      ...(several ? all : []).map((one) => {
        const value = h("b");
        chips.values.push([one.id, value]);
        const chosen = one.id === S.unit;
        return h(
          "button",
          { class: "device plate", type: "button", role: "radio", "aria-checked": String(chosen), tabindex: chosen ? 0 : -1, onclick: () => chooseDevice(one.id) },
          h("span", null, one.problem ? icon("warning-outline") : null, one.title),
          value,
        );
      }),
    );
    chips.values.forEach(([id, value]) => say(value, headline(id)));
    const active = $("devices").querySelector("[aria-checked=true]");
    if (active) {
      reveal(active);
      if (had) {
        active.focus();
      }
    }
  }
  chips.values.forEach(([id, value]) => say(value, headline(id)));
}

function profileChoices() {
  const topic = S.topics.global;
  if (topic && topic.running && topic.profiles.length) {
    return topic.profiles.map((profile, index) => ({
      name: profile.name,
      colour: profile.colour,
      picture: icon("", profile.icon) || icon("dot"),
      active: topic.active === index + 1,
      choose: () => change({ do: "switch-global", profile: index + 1 }, "", () => {
        sweep();
        edited("global").active = index + 1;
      }),
    }));
  }
  const own = ready("profiles");
  return own
    ? own.profiles.map((profile, index) => ({
        name: profile.name,
        colour: "",
        picture: h("span", { class: "place" }, String(index + 1)),
        active: own.active === index + 1,
        choose: () => change({ do: "switch-profile", profile: index + 1 }, "", () => {
          sweep();
          edited("profiles").active = index + 1;
        }),
      }))
    : [];
}

function setTrim(value) {
  sweep();
  // i18n: a short note on the web page after all fans were made quieter or cooler; {0} is a signed number
  return change({ do: "trim", offset: value }, trf("All fans: {0} %", signed(value)), () => {
    edited("overrides").trim.offset = value;
  });
}

function drawDock() {
  const choices = profileChoices();
  const key = JSON.stringify(choices.map((choice) => [choice.name, choice.colour, choice.active]));
  if (dock.key !== key) {
    dock.key = key;
    const had = $("profiles").contains(document.activeElement);
    $("profiles").replaceChildren(
      ...choices.map((choice) => {
        const chip = h(
          "button",
          { class: "profile plate", type: "button", role: "radio", "aria-checked": String(choice.active), tabindex: choice.active ? 0 : -1, onclick: choice.choose },
          choice.picture,
          h("span", null, choice.name),
        );
        if (choice.colour) {
          chip.style.setProperty("--own", choice.colour);
        }
        return chip;
      }),
    );
    const active = $("profiles").querySelector("[aria-checked=true]") || $("profiles").firstChild;
    if (active) {
      active.tabIndex = 0;
      reveal(active);
      if (had) {
        active.focus();
      }
    }
  }
  const trim = S.topics.overrides && S.topics.overrides.trim;
  const usable = Boolean(ready("overrides") && trim && (trim.fans.length || trim.offset));
  $("trim").hidden = $("zero").hidden = !usable;
  if (usable) {
    dock.trim ||= buildTrim();
    dock.trim.set(trim.offset || 0);
    if (!dock.trim.held) {
      showTrim(trim.offset);
    }
  }
  $("undo").disabled = !S.undo;
  for (const id of ["undo", "panel-undo"]) {
    // i18n: the full name of the button Undo; {0} is the change it takes back
    dress($(id), { "aria-label": S.undo && S.changed ? trf("Undo: {0}", S.changed) : tr("Undo"), title: S.undo ? S.changed : "" }, []);
  }
  $("dock").hidden = !choices.length && !usable && !S.undo && !fans().some((fan) => fan.mode !== null);
}

function showTrim(offset) {
  say($("zero").firstChild, signed(offset) + " %");
  // i18n: a button: ends the common offset of all fans; keep it short
  say($("zero").lastChild, offset === 0 ? tr("All fans") : tr("Back to 0"));
  $("zero").disabled = offset === 0;
}

function buildTrim() {
  const bar = slider({
    min: -50,
    max: 50,
    middle: true,
    cap: 38,
    label: tr("Quieter or cooler: percent added to the power of all fans"),
    value: 0,
    written: (value) => signed(value) + " %",
    preview: (value) => {
      showTrim(value);
      aim(tr("All fans"), signed(value), signed(S.topics.overrides.trim.offset || 0), "%");
    },
    send: (value) => {
      letGo();
      setTrim(value);
    },
  });
  $("trim").append(bar.element);
  $("zero").append(h("b"), h("span"));
  $("zero").addEventListener("click", () => setTrim(0));
  return bar;
}

function buildInput(input, index) {
  const written = (value) => (value === null || value === undefined ? NOTHING : (value.toFixed(input.decimals) + " " + input.unit).trim());
  const shown = h("b");
  const slides = input.controls.some((control) => ["slider", "dial", "number"].includes(control.kind));
  const bar = slides
    ? slider({
        min: input.minimum,
        max: input.maximum,
        step: 10 ** -input.decimals,
        label: input.name,
        value: input.minimum,
        written,
        preview: (value) => say(shown, written(value)),
        send: (value) => {
          hold(input.id, value);
          change({ do: "input", id: input.id, value }, input.name + ": " + written(value));
        },
      })
    : null;
  const presses = input.controls.filter((control) => ["button", "action"].includes(control.kind));
  const element = h(
    "article",
    { class: "input plate" },
    h("header", null, h("h3", null, input.name), shown),
    bar && bar.element,
    presses.length
      ? buttons(presses.map((control) => button([control.icon ? icon("", control.icon) : null, control.name], () => {
          delete S.held[input.id];
          change({ do: "press", input: input.id, control: control.id }, "");
        })))
      : null,
  );
  const draw = () => {
    const values = (S.topics.live && S.topics.live.inputs) || [];
    const now = holding(input.id, values[index]);
    if (bar && now !== null && now !== undefined) {
      bar.set(now);
    }
    if (!bar || !bar.held) {
      say(shown, written(now));
    }
  };
  return { element, draw };
}

function drawInputs() {
  const inputs = S.topics.inputs || [];
  const key = JSON.stringify(inputs);
  if (key !== inputBars.key && !S.dragging) {
    inputBars.key = key;
    inputBars.bars = inputs.map(buildInput);
    $("inputs").replaceChildren(...inputBars.bars.map((bar) => bar.element));
    $("inputs-part").hidden = !inputs.length;
  }
  inputBars.bars.forEach((bar) => bar.draw());
}
const panel = { key: "", ticks: [], spin: null };
const MODES = [
  ["mode-preset", () => tr("Preset")],
  ["mode-target", () => tr("Target")],
  ["mode-curve", () => tr("Curve")],
  ["follow", () => tr("Follow")],
];

function tick(show) {
  panel.ticks.push(show);
  show();
}

function live(get, attributes) {
  const element = h("span", attributes);
  tick(() => say(element, get()));
  return element;
}

function fanAsk(index, key, value, text) {
  return change(here({ do: "fan", fan: index + 1, key, value }), text === undefined ? tr("Changed") : text, () => {
    const field = { "target-temperature": "target", "startup-temperature": "startup", "minimum-power": "min_power", "maximum-power": "max_power", "fallback-power": "fallback", power: "power", mode: "mode" }[key];
    if (field) {
      draft(index)[field] = value;
    }
  });
}

function lead(index, turns = 0) {
  const fan = fans()[index];
  return fan && fan.mode > 2 && turns < 8 && fans()[fan.mode - 3] ? lead(fan.mode - 3, turns + 1) : index;
}

function askedBy(leader, at) {
  if (unfed(leader, at)) {
    return null;
  }
  const heat = leader.mode === 2 && leader.curve ? degrees(at.source_value) : null;
  return heat === null ? at.controller : powerAt(leader.curve, heat * 100 + at.input_offset);
}

function scaleOf(at) {
  return at.output_scale === undefined ? 1 : at.output_scale / 1000;
}

function waits(leader, at, wanted) {
  const heat = leader.mode === 2 ? degrees(at.source_value) : null;
  return heat !== null && wanted > 0 && at.controller === 0 && !at.output_offset && scaleOf(at) > 0 && heat * 100 + at.input_offset < leader.startup;
}

function chainPart(index) {
  const chain = h("ol", { class: "chain", "aria-label": tr("Why it runs at this speed") });
  const words = h("p", { class: "because" });
  const idle = S.unit && unit().note ? note(unit().note, true) : null;
  let shape = "";
  tick(() => {
    const fan = fans()[index];
    const now = fanNow(index);
    if (!fan || !now) {
      chain.replaceChildren();
      shape = "";
      say(words, "");
      return;
    }
    const first = lead(index);
    const leader = fans()[first];
    const at = fanNow(first);
    const percent = (value) => fixed(value, 100, 0) + " %";
    const wanted = askedBy(leader, at);
    const links = [];
    if (leader.mode) {
      links.push([at.source_value || NOTHING, leader.source_name]);
      if (wanted !== null) {
        links.push([percent(wanted), leader.mode === 2 ? tr("Curve") : tr("Target")]);
      }
    } else if (leader.mode === 0) {
      links.push([percent(leader.power), first === index ? tr("Preset") : leader.name]);
    }
    const added = at.output_offset / 100;
    if (added && leader.mode !== 1) {
      // i18n: a step in the chain that explains a fan's speed: percent added on top of the controller
      links.push([signed(added) + " %", tr("Added")]);
    }
    if (scaleOf(at) !== 1 && leader.mode !== 1) {
      // i18n: a step in the chain that explains a fan's speed: the factor its power is multiplied by
      links.push(["×" + scaleOf(at), tr("Scale")]);
    }
    if (now.output !== null) {
      links.push([percent(now.output), tr("Output")]);
    }
    links.push([now.rpm === null ? NOTHING : String(now.rpm), "rpm"]);
    const next = links.map((link) => link[1]).join("\n");
    if (next !== shape) {
      shape = next;
      chain.replaceChildren(...links.map(([value, name]) => h("li", null, h("b", null, value), h("small", null, name))));
    } else {
      links.forEach(([value], place) => say(chain.children[place].firstChild, value));
    }
    say(words, leader.mode === null ? "" : because(fan, leader, first === index, now, at, wanted));
    if (idle) {
      const due = leader.mode ? fan.min_power + ((wanted || 0) * (fan.max_power - fan.min_power)) / 10000 : leader.power;
      idle.hidden = unfed(leader, at) || Math.abs(due - now.output) < 500;
    }
  });
  return [chain, words, idle];
}

function because(fan, leader, own, now, at, wanted) {
  const percent = (value) => fixed(value, 100, 0);
  const parts = [];
  if (now.boosting) {
    return tr("Start boost: full power until the fan shows a speed signal");
  }
  if (now.no_speed) {
    return tr("No speed signal although the fan has power");
  }
  if (!own) {
    // i18n: why a fan runs as it does; {0} is the name of another fan
    parts.push(trf("Does what {0} does.", fans()[fan.mode - 3].name));
  }
  if (leader.mode === 0) {
    // i18n: why a fan runs as it does
    parts.push(trf("Holds a fixed {0} %.", percent(leader.power)));
  } else if (unfed(leader, at)) {
    parts.push(tr("Not fed with a temperature: the fan runs at its fallback power"));
  } else if (leader.mode === 2) {
    if (wanted !== null) {
      // i18n: why a fan runs as it does: {0} is a temperature with its unit, {1} a power in percent
      parts.push(trf("At {0} the curve asks for {1} %.", at.source_value, percent(wanted)));
    }
    if (waits(leader, at, wanted)) {
      // i18n: why a fan stands still although its curve asks for power: {0} is a sensor's name, {1} the startup temperature
      parts.push(trf("The curve starts when {0} reaches {1} °C.", leader.source_name, fixed(leader.startup - at.input_offset, 100, 1)));
    }
  } else {
    const value = degrees(at.source_value);
    const apart = value === null ? null : value - leader.target / 100;
    if (apart === null) {
      parts.push(trf("Target {0} °C", fixed(leader.target, 100, 1)));
    } else if (apart < 0) {
      // i18n: why a fan runs as it does: {0} is a sensor's name, {1} the temperature to keep, {2} the distance in kelvin
      parts.push(trf("Keeps {0} at {1} °C. It is {2} K below that now.", leader.source_name, fixed(leader.target, 100, 1), (-apart).toFixed(1)));
    } else {
      // i18n: why a fan runs as it does: {0} is a sensor's name, {1} the temperature to keep, {2} the distance in kelvin
      parts.push(trf("Keeps {0} at {1} °C. It is {2} K above that now.", leader.source_name, fixed(leader.target, 100, 1), apart.toFixed(1)));
    }
  }
  const asked = leader.mode ? wanted : fan.control === undefined ? null : leader.power;
  const spread = fan.min_power + (asked * (fan.max_power - fan.min_power)) / 10000;
  if (asked !== null && now.output !== null && percent(asked) !== percent(now.output) && Math.abs(spread - now.output) < 300 && !at.output_offset && scaleOf(at) === 1 && !waits(leader, at, wanted)) {
    // i18n: why a fan runs as it does: the controller's percent is spread over the fan's range
    parts.push(trf("Its range of {0} to {1} % makes that {2} %.", percent(fan.min_power), percent(fan.max_power), percent(now.output)));
  }
  return parts.join(" ").replace(/(\d) (?=[%°K])/g, "$1\u00a0");
}

function modesPart(fan, index) {
  if (!fan.modes) {
    return null;
  }
  const mode = Math.min(fan.mode, 3);
  const pick = (next) => {
    const sourceless = S.unit && fan.source_read === null && (next === 1 || next === 2);
    S.factors = false;
    S.choosing = next !== mode && (next === 3 || sourceless) ? next : null;
    if (next === mode || S.choosing !== null) {
      drawPanel(true);
      return;
    }
    fanAsk(index, "mode", next, `${fan.name}: ${MODES[next][1]()}`);
  };
  const shown = S.choosing ?? mode;
  return radios(
    h(
      "div",
      { class: "modes", role: "radiogroup", "aria-label": tr("Mode") },
      MODES.slice(0, fan.modes).map(([picture, name], at) =>
        h("button", { class: "mode plate", type: "button", role: "radio", "aria-checked": String(at === shown), tabindex: at === shown ? 0 : -1, onclick: () => pick(at) }, icon(picture), h("span", null, name())),
      ),
    ),
  );
}

function sourcePart(fan, index) {
  const sources = S.unit ? unit().sources : S.topics.fans.sources;
  const starved = note(tr("Not fed with a temperature: the fan runs at its fallback power"), true);
  tick(() => {
    starved.hidden = !unfed(fan, fanNow(index));
  });
  if (!sources) {
    return [row(tr("Controller source"), h("span", { class: "fact" }, fan.source_name)), fan.source_note ? note(fan.source_note, true) : starved];
  }
  const offered = sources.map((source) => [source.raw, source.name]);
  if (!offered.some(([raw]) => raw === fan.source)) {
    offered.push([fan.source, fan.source_name]);
  }
  const parts = [selectRow(tr("Controller source"), offered, fan.source, (raw) => fanAsk(index, "source", Number(raw))), starved];
  if (fan.source === 4) {
    parts.push(
      note(
        tr("Not confirmed on a device: Coldplate assumes the flow is read as a temperature, 10 l/h as 1 °C. Coldplate offers the flow as a source only while a fan uses it."),
        true,
      ),
    );
  }
  return parts;
}

function valuePart({ label, value, scale, decimals, min, max, low, high, step, unit, less, more, send }) {
  let wanted = value;
  const settled = (raw) => {
    wanted = raw;
    send(raw);
  };
  const typed = numberInput({ value, scale, decimals, min, max, unit, label, send: settled, big: true });
  const input = typed.querySelector("input");
  const fit = () => {
    input.style.width = input.value.length + 0.5 + "ch";
  };
  const show = (next) => {
    input.value = next.toFixed(decimals);
    fit();
  };
  input.addEventListener("input", fit);
  fit();
  const bar = slider({
    min: low,
    max: high,
    step,
    label,
    value: value / scale,
    written: (next) => next.toFixed(decimals) + " " + unit,
    preview: show,
    send: (next) => settled(Math.round(next * scale)),
  });
  const nudge = (by) => {
    wanted = clamp(wanted + by * step * scale, min, max);
    show(wanted / scale);
    bar.set(wanted / scale);
    later(bar, () => send(wanted), 350);
  };
  return [h("div", { class: "value" }, typed, stepper(less, more, nudge)), bar.element];
}

function presetPart(fan, index) {
  return valuePart({
    label: tr("Output power"),
    value: fan.power,
    scale: 100,
    decimals: 0,
    min: 0,
    max: 10000,
    low: 0,
    high: 100,
    step: 1,
    unit: "%",
    less: tr("Less Power"),
    more: tr("More Power"),
    send: (raw) => setPower(index, Math.round(raw / 100)),
  });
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
  const goal = fan.target / 100;
  const parts = [
    ...valuePart({
      label: tr("Target temperature"),
      value: fan.target,
      scale: 100,
      decimals: 1,
      min: -4000,
      max: 12000,
      low: Math.min(20, Math.floor(goal)),
      high: Math.max(60, Math.ceil(goal)),
      step: 0.5,
      unit: "°C",
      less: tr("Lower Target"),
      more: tr("Higher Target"),
      send: (raw) => fanAsk(index, "target-temperature", raw, trf("{0}: target {1} °C", fan.name, fixed(raw, 100, 1))),
    }),
    ...sourcePart(fan, index),
    S.unit
      ? null
      : selectRow(
          tr("Controller speed"),
          speeds.map((name, choice) => [choice, name]),
          own ? 5 : fan.speed_choice,
          (choice) => {
            S.factors = Number(choice) === 5;
            if (S.factors) {
              drawPanel(true);
            } else {
              change({ do: "controller-speed", fan: index + 1, speed: 2 - Number(choice) }, tr("Changed"));
            }
          },
        ),
  ];
  if (own && fan.p !== undefined) {
    const factor = (label, key, value, most, more) => numberRow(label, { value, min: 0, max: most, send: (raw) => fanAsk(index, key, raw), ...more });
    parts.push(
      factor(tr("Factor P"), "factor-p", fan.p, 30000),
      factor(tr("Factor I"), "factor-i", fan.i, 30000),
      factor(tr("Factor D"), "factor-d", fan.d, 30000),
      factor(tr("D reset time"), "reset-time", fan.reset_time, 600, { scale: 10, decimals: 1, min: 1, unit: "s" }),
      // i18n: K is the unit kelvin
      factor(tr("Hysteresis, K"), "hysteresis", fan.hysteresis, 1000, { scale: 100, decimals: 1, unit: "K" }),
    );
  }
  if (fan.p > 3650) {
    parts.push(
      note(
        trf(
          "When the source is more than {0} K away from the target, the device's calculation overflows: the fan can then drop to 0 %.",
          (Math.floor(134217727 / fan.p / 10) / 10).toFixed(1),
        ),
        true,
      ),
    );
  }
  return parts;
}

function followPart(fan, index) {
  const loops = (other) => {
    for (let at = other, turns = 0; turns < 8; turns += 1) {
      if (at === index) {
        return true;
      }
      const next = fans()[at];
      if (!next || next.mode < 3) {
        return false;
      }
      at = next.mode - 3;
    }
    return true;
  };
  const chosen = fan.mode - 3;
  const picks = fans().map((other, at) => {
    if (at === index) {
      return null;
    }
    const pick = h(
      "button",
      {
        class: "pick plate",
        type: "button",
        role: "radio",
        "aria-checked": String(at === chosen),
        tabindex: at === chosen || (chosen < 0 && at === (index ? 0 : 1)) ? 0 : -1,
        onclick: () => {
          S.choosing = null;
          fanAsk(index, "mode", 3 + at, trf("Follows {0}", other.name));
        },
      },
      h("span", { class: "place" }, numberOf(other, at)),
      h("span", null, other.name),
      live(() => (fanNow(at) && fanNow(at).output !== null ? fixed(fanNow(at).output, 100, 0) + " %" : ""), { class: "dim" }),
    );
    pick.disabled = at !== chosen && loops(at);
    return pick;
  });
  // i18n: the heading of a list of fans; the chosen one is followed
  const title = tr("Fan to follow");
  return [h("p", { class: "row label" }, title), radios(h("div", { class: "picks", role: "radiogroup", "aria-label": title }, picks))];
}

function sourcePicks(fan, index) {
  const title = tr("Controller source");
  const picks = unit().sources.map(({ raw, name, read }, at) =>
    h(
      "button",
      {
        class: "pick plate",
        type: "button",
        role: "radio",
        "aria-checked": "false",
        tabindex: at ? -1 : 0,
        onclick: () => {
          const mode = S.choosing;
          S.choosing = null;
          change(here({ do: "source", fan: index + 1, mode, source: raw }), `${fan.name}: ${MODES[mode][1]()}`, () => {
            Object.assign(draft(index), { mode, source: raw, source_name: name, source_read: read });
          });
        },
      },
      icon("thermometer"),
      h("span", null, name),
      live(() => reading(S.unit + read), { class: "dim" }),
    ),
  );
  return [h("p", { class: "row label" }, title), radios(h("div", { class: "picks", role: "radiogroup", "aria-label": title }, picks))];
}

function movePoint(index, point, temperature, power) {
  if (gone(index)) {
    return null;
  }
  const fan = fans()[index];
  return change(
    here({ do: "curve-point", fan: index + 1, point, temperature, power }),
    // i18n: a short note on the web page after a point of a fan curve was moved: {0} °C now gives {1} % of power
    trf("{0} °C gives {1} %", fixed(temperature, 100, 1), fixed(power, 100, 0)),
    () => {
      const curve = fan.curve.map((each) => [...each]);
      curve[point] = [temperature, power];
      draft(index).curve = curve.sort(([first], [second]) => first - second);
    },
  );
}

function bendCurve(index, points, point) {
  const curve = points.map((each) => [...each]);
  return change(here({ do: "curve", fan: index + 1, points: curve }), trf("{0} °C gives {1} %", fixed(curve[point][0], 100, 1), fixed(curve[point][1], 100, 0)), () => {
    draft(index).curve = curve;
  });
}

function powerAt(curve, temperature) {
  if (temperature <= curve[0][0]) {
    return curve[0][1];
  }
  for (let at = 1; at < curve.length; at += 1) {
    const [from, to] = [curve[at - 1], curve[at]];
    if (temperature <= to[0]) {
      return from[1] + ((to[1] - from[1]) * (temperature - from[0])) / Math.max(1, to[0] - from[0]);
    }
  }
  return curve[curve.length - 1][1];
}

function panelWidth() {
  const inside = $("panel").clientWidth || innerWidth;
  return Math.max(280, Math.min(inside, innerWidth) - (wide.matches ? 44 : 28));
}

function curvePart(fan, index) {
  const count = fan.curve.length;
  const upright = fan.control !== undefined;
  let points = fan.curve.map((each) => [...each]);
  const ends = [points[0][0], points[count - 1][0]];
  const lowest = Math.min(20, Math.floor(ends[0] / 1000) * 10);
  const highest = Math.max(50, Math.ceil(ends[1] / 1000) * 10);
  const [width, height] = [panelWidth(), wide.matches ? clamp(innerHeight - 690, 200, 380) : clamp(innerHeight - 434, 180, 252)];
  const [left, right, top, bottom] = [33, 14, 24, 24];
  const x = (raw) => left + ((raw / 100 - lowest) / (highest - lowest)) * (width - left - right);
  const y = (raw) => top + (1 - raw / 10000) * (height - top - bottom);
  const fromX = (at) => (((at - left) / (width - left - right)) * (highest - lowest) + lowest) * 100;
  const fromY = (at) => (1 - (at - top) / (height - top - bottom)) * 10000;
  const nearest = (warmth) => points.reduce((best, each, which) => (Math.abs(each[0] - warmth) < Math.abs(points[best][0] - warmth) ? which : best), 0);
  const usual = () => {
    const now = degrees((fanNow(index) || {}).source_value);
    return now === null ? Math.floor(count / 2) : nearest(now * 100);
  };
  S.point = clamp(S.point ?? usual(), 0, count - 1);

  const picture = svg("svg", { class: "curve", viewBox: `0 0 ${width} ${height}`, role: "group", "aria-label": tr("Fan curve: controller output over the temperature of the source") });
  picture.style.height = height + "px";
  const names = { rows: [], columns: [] };
  for (let percent = 0; percent <= 100; percent += 25) {
    const at = Math.round(y(percent * 100));
    const name = svg("text", { class: "axis", x: left - 7, y: at + 4, "text-anchor": "end" }, String(percent));
    names.rows.push([at, name]);
    picture.append(svg("line", { class: "grid", x1: left, x2: width - right, y1: at, y2: at }), name);
  }
  const stride = highest - lowest > 60 ? 20 : 10;
  for (let degree = lowest; degree <= highest; degree += stride) {
    const at = Math.round(x(degree * 100));
    const last = degree + stride > highest;
    const name = svg("text", { class: "axis", x: last ? width : at, y: height - 7, "text-anchor": last ? "end" : "middle" }, last ? degree + " °C" : String(degree));
    names.columns.push([at, name]);
    picture.append(svg("line", { class: "grid", x1: at, x2: at, y1: top, y2: height - bottom }), name);
  }
  picture.append(svg("text", { class: "axis", x: left - 7, y: 11, "text-anchor": "end" }, "%"));
  const [under, dry, wet] = [svg("path", { class: "under" }), svg("path", { class: "graph" }), svg("path", { class: "graph wet" })];
  const start = svg("line", { class: "start", x1: x(fan.startup), x2: x(fan.startup), y1: top, y2: height - bottom });
  const [guide, hit] = [svg("path", { class: "guide" }), svg("path", { class: "hit" })];
  const handle = svg("circle", { class: "handle", r: 20 });
  const [ring, drop] = [svg("circle", { class: "now", r: 8 }), svg("circle", { class: "now-in", r: 4 })];
  const below = [svg("rect", { class: "tag", width: 54, height: 19, y: height - bottom + 3 }), svg("text", { class: "tag-text", y: height - bottom + 17 })];
  const beside = [svg("rect", { class: "tag", width: 34, height: 19, x: 0 }), svg("text", { class: "tag-text", x: 17 })];
  const nowParts = [guide, ring, drop, ...below, ...beside];
  const title = h("small");
  const temperature = numberInput({ value: points[S.point][0], scale: 100, decimals: 1, min: -2000, max: 11000, unit: "°C", label: tr("Temperature"), send: (raw) => finish(S.point, raw, points[S.point][1]) });
  const power = numberInput({ value: points[S.point][1], scale: 100, decimals: 0, min: 0, max: 10000, unit: "%", label: tr("Output power"), send: (raw) => finish(S.point, points[S.point][0], raw) });
  const between = (point, warmth, percent) => {
    const [below, above] = [points[point - 1], points[point + 1]];
    const apart = S.unit ? 10 : 0;
    return [
      clamp(warmth, below ? below[0] + apart : -2000, above ? above[0] - apart : 11000),
      upright ? clamp(percent, Math.max(100, below ? below[1] : 0), above ? above[1] : 10000) : clamp(percent, 0, 10000),
    ];
  };
  const finish = (point, warmth, percent, delay = 0) => {
    const moved = [warmth, percent];
    points[point] = moved;
    points.sort(([first], [second]) => first - second);
    S.point = points.indexOf(moved);
    place();
    if (String(moved) === String(fan.curve[point])) {
      return;
    }
    const send = async () => {
      const answer = await movePoint(index, point, ...moved);
      if (!answer || !answer.ok) {
        S.point = point;
      }
    };
    later("point " + point, send, delay);
  };
  const shove = (point, warmth, percent) => {
    points[point] = between(point, upright ? points[point][0] : Math.round(warmth / 10) * 10, Math.round(percent / 100) * 100);
    place();
  };
  const bend = (from, point, percent) => {
    const wanted = clamp(Math.round(percent / 100) * 100, 0, 10000);
    const by = wanted - from[point][1];
    const reach = Math.max(1, (from[count - 1][0] - from[0][0]) / 3);
    points = from.map(([warmth, power], which) => {
      const near = clamp(1 - Math.abs(warmth - from[point][0]) / reach, 0, 1);
      return [warmth, which === point ? wanted : clamp(Math.round((power + by * near * near * (3 - 2 * near)) / 10) * 10, 0, 10000)];
    });
    for (const side of [1, -1]) {
      for (let which = point + side; which >= 0 && which < count; which += side) {
        const [inner, was] = [points[which - side][1], (from[which][1] - from[which - side][1]) * side];
        if (was >= 0 && (points[which][1] - inner) * side < 0) {
          points[which][1] = inner;
        }
      }
    }
    place();
  };
  const choose = (point) => {
    const next = clamp(point, 0, count - 1);
    if (next !== S.point) {
      pay();
    }
    S.point = next;
    place();
  };
  const keys = (event) => {
    const [warmth, percent] = points[S.point];
    const lift = { ArrowUp: 100, ArrowDown: -100, PageUp: 1000, PageDown: -1000 }[event.key];
    const side = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
    if (lift) {
      shove(S.point, warmth, percent + lift);
      finish(S.point, ...points[S.point], 400);
    } else if (side && event.shiftKey) {
      shove(S.point, warmth + side * 50, percent);
      finish(S.point, ...points[S.point], 400);
    } else if (side) {
      choose(S.point + side);
      dots[S.point].focus();
    } else {
      return;
    }
    event.preventDefault();
  };
  const dots = points.map((_, point) =>
    svg("path", { class: "dot", role: "slider", "aria-label": trf("Point {0} of {1}", point + 1, count), "aria-valuemin": 0, "aria-valuemax": 100, onfocus: () => choose(point), onkeydown: keys }),
  );
  picture.append(under, start, guide, dry, wet, ring, drop, hit, handle, ...dots, ...below, ...beside);

  const place = () => {
    S.point ??= usual();
    const spots = points.map(([warmth, percent]) => [x(warmth), y(percent)]);
    const whole = [[x(lowest * 100), y(points[0][1])], ...spots, [x(highest * 100), y(points[count - 1][1])]];
    const now = degrees((fanNow(index) || {}).source_value);
    const shown = now !== null && now >= lowest && now <= highest;
    nowParts.forEach((part) => part.setAttribute("visibility", shown ? "visible" : "hidden"));
    const at = shown ? [x(now * 100), y(powerAt(points, now * 100))] : whole[0];
    const before = [...whole.filter((spot) => spot[0] < at[0]), at];
    dry.setAttribute("d", line([at, ...whole.filter((spot) => spot[0] > at[0])]));
    wet.setAttribute("d", line(before));
    hit.setAttribute("d", line(spots));
    under.setAttribute("d", line([[whole[0][0], y(0)], ...before, [at[0], y(0)]]) + "Z");
    dots.forEach((dot, point) => {
      const chosen = point === S.point;
      const [px, py] = spots[point];
      dot.setAttribute("d", line(octagon(chosen ? 10 : 5, 0).map(([a, b]) => [px + a, py + b])) + "Z");
      dot.setAttribute("class", chosen ? "dot chosen" : "dot");
      dot.setAttribute("tabindex", chosen ? 0 : -1);
      if (chosen) {
        handle.setAttribute("cx", px);
        handle.setAttribute("cy", py);
      }
      dot.setAttribute("aria-valuenow", points[point][1] / 100);
      dot.setAttribute("aria-valuetext", trf("{0} °C gives {1} %", fixed(points[point][0], 100, 1), fixed(points[point][1], 100, 0)));
    });
    if (shown) {
      ring.setAttribute("cx", at[0]);
      ring.setAttribute("cy", at[1]);
      drop.setAttribute("cx", at[0]);
      drop.setAttribute("cy", at[1]);
      const bend = Math.min(10, (height - bottom - at[1]) / 2, Math.max(0, at[0] - left) / 2);
      guide.setAttribute("d", `M${at[0]} ${height - bottom}V${at[1] + bend}Q${at[0]} ${at[1]} ${at[0] - bend} ${at[1]}H${left}`);
      const tagAt = clamp(at[0], left + 27, width - 27);
      below[0].setAttribute("x", tagAt - 27);
      below[1].setAttribute("x", tagAt);
      say(below[1], now.toFixed(1) + " °C");
      beside[0].setAttribute("y", at[1] - 9.5);
      beside[1].setAttribute("y", at[1] + 4.5);
      say(beside[1], fixed(powerAt(points, now * 100), 100, 0));
      names.columns.forEach(([spot, name]) => name.setAttribute("visibility", Math.abs(spot - tagAt) < 42 ? "hidden" : "visible"));
      names.rows.forEach(([spot, name]) => name.setAttribute("visibility", Math.abs(spot - at[1]) < 16 ? "hidden" : "visible"));
    }
    say(title, trf("Point {0} of {1}", S.point + 1, count));
    for (const [field, value, decimals] of [[temperature.querySelector("input"), points[S.point][0], 1], [power.querySelector("input"), points[S.point][1], 0]]) {
      if (document.activeElement !== field) {
        field.value = fixed(value, 100, decimals);
      }
    }
  };
  let drag = null;
  const at = (event) => {
    const box = picture.getBoundingClientRect();
    return [((event.clientX - box.left) * width) / box.width, ((event.clientY - box.top) * height) / box.height];
  };
  const closest = ([px, py]) => {
    const far = ([warmth, percent]) => Math.hypot(x(warmth) - px, (y(percent) - py) * 0.5);
    return points.reduce((best, each, which) => (far(each) < far(points[best]) ? which : best), 0);
  };
  const grab = (event, point) => {
    const [px, py] = at(event);
    drag = { point, dx: x(points[point][0]) - px, dy: y(points[point][1]) - py, px, py, moved: false, from: points };
    choose(point);
    picture.setPointerCapture(event.pointerId);
    event.preventDefault();
    dots[point].focus({ preventScroll: true, focusVisible: false });
  };
  hit.addEventListener("pointerdown", (event) => {
    if (event.pointerType === "touch") {
      choose(closest(at(event)));
    } else if (!event.button) {
      grab(event, closest(at(event)));
    }
  });
  handle.addEventListener("pointerdown", (event) => {
    if (!event.button) {
      grab(event, event.pointerType === "touch" ? S.point : closest(at(event)));
    }
  });
  handle.addEventListener("touchstart", (event) => event.preventDefault(), { passive: false });
  picture.addEventListener("pointermove", (event) => {
    if (!drag) {
      return;
    }
    const [px, py] = at(event);
    if (!drag.moved && Math.hypot(px - drag.px, py - drag.py) < 4) {
      return;
    }
    drag.moved = true;
    S.dragging = true;
    if (S.single || upright) {
      shove(drag.point, fromX(px + drag.dx), fromY(py + drag.dy));
    } else {
      bend(drag.from, drag.point, fromY(py + drag.dy));
    }
  });
  const release = () => {
    if (drag && drag.moved) {
      if (S.single || upright) {
        finish(drag.point, ...points[drag.point]);
      } else {
        bendCurve(index, points, drag.point);
      }
    }
    drag = null;
    S.dragging = false;
  };
  picture.addEventListener("pointerup", release);
  picture.addEventListener("pointercancel", release);
  // i18n: a choice under a fan curve: dragging a point takes the points beside it along
  const ways = [tr("Bend Curve"), tr("Move Point")];
  const way = radios(
    h(
      "div",
      // i18n: the name of the choice between bending a fan curve and moving one of its points
      { class: "ways", role: "radiogroup", "aria-label": tr("Dragging a point") },
      ways.map((name, single) =>
        h(
          "button",
          {
            class: "way-pick plate",
            type: "button",
            role: "radio",
            "aria-checked": String(Boolean(single) === S.single),
            tabindex: Boolean(single) === S.single ? 0 : -1,
            onclick: () => {
              S.single = Boolean(single);
              [...way.children].forEach((other, which) => dress(other, { "aria-checked": String(which === single), tabindex: which === single ? 0 : -1 }, []));
            },
          },
          name,
        ),
      ),
    ),
  );
  tick(place);
  const step = (label, picture_, by) => h("button", { class: "step plate", type: "button", "aria-label": label, onclick: () => choose(S.point + by) }, icon(picture_));
  return [
    picture,
    upright ? null : way,
    h("div", { class: "point" }, step(tr("Previous Point"), "chevron-left", -1), h("div", { class: "point-values" }, title, h("div", null, temperature, power)), step(tr("Next Point"), "chevron-right", 1)),
    ...sourcePart(fan, index),
    upright ? null : fold("curve", tr("Automatic Setup"), automaticPart(fan, index)),
  ];
}

function automaticPart(fan, index) {
  const curve = fan.curve;
  if (!S.auto || S.auto.fan !== index || !S.opened.has("curve")) {
    S.auto = { fan: index, from: curve[0][0], to: curve[curve.length - 1][0], low: curve[0][1], high: curve[curve.length - 1][1], shape: 0 };
  }
  const auto = S.auto;
  const kept = (key) => (raw) => {
    auto[key] = raw;
  };
  const warmth = { scale: 100, decimals: 1, min: -2000, max: 11000, unit: "°C" };
  const percent = { scale: 100, decimals: 0, min: 0, max: 10000, unit: "%" };
  return [
    numberRow(tr("Minimum temperature"), { ...warmth, value: auto.from, send: kept("from") }),
    numberRow(tr("Maximum temperature"), { ...warmth, value: auto.to, send: kept("to") }),
    numberRow(tr("Minimum power in %"), { ...percent, value: auto.low, send: kept("low") }),
    numberRow(tr("Maximum power in %"), { ...percent, value: auto.high, send: kept("high") }),
    numberRow(tr("Curve shape"), { value: auto.shape, min: -30, max: 30, send: kept("shape") }),
    note(tr("0 is a straight line. Above 0 the curve rises late and steeply, below 0 early.")),
    buttons(
      button(
        // i18n: a button: makes the curve from the values typed above it
        tr("Make the Curve"),
        async () => {
          const answer = await change(here({ do: "make-curve", fan: index + 1, from: auto.from, to: auto.to, low: auto.low, high: auto.high, shape: auto.shape }), tr("Changed"));
          if (answer && answer.ok) {
            S.auto = null;
            S.opened.delete("curve");
          }
        },
        "strong",
      ),
    ),
    numberRow(tr("Startup temperature"), { ...warmth, value: fan.startup, send: (raw) => fanAsk(index, "startup-temperature", raw) }),
  ];
}

function scaled(value, by) {
  return typeof value === "number" ? value / by : null;
}

function lanesPart(fan, index) {
  const source = fans()[lead(index)];
  const heat = source.mode === 1 || source.mode === 2 ? sourceOf(source) : null;
  const scale = !S.unit && S.topics.scales && S.topics.scales[index];
  const lanes = [
    { name: tr("Speed"), unit: "rpm", decimals: 0, get: (moment) => moment[1][index], top: Math.max((scale && scale.top) || fan.chart_max || 0, 100) },
    has(fan, "output") ? { name: tr("Output"), unit: "%", decimals: 0, get: (moment) => scaled(moment[2][index], 100), top: 100 } : null,
    heat !== null && (S.unit || heat < 4) ? { name: source.source_name, unit: "°C", decimals: 1, least: 4, get: (moment) => scaled(moment[4][heat], 100) } : null,
    has(fan, "current") ? { name: tr("Current"), unit: "A", decimals: 2, least: 0.2, get: (moment) => scaled(moment[3][index], 1000) } : null,
  ].filter(Boolean);
  const [width, height] = [panelWidth(), 46];
  const cursor = h("div", { class: "cursor", hidden: true });
  const when = h("small", { class: "dim" });
  let at = null;
  const rows = lanes.map((lane) => {
    const path = svg("path", { class: "trace" });
    const picture = svg("svg", { viewBox: `0 0 ${width} ${height}`, preserveAspectRatio: "none", "aria-hidden": "true" }, svg("line", { class: "grid", x1: 0, x2: width, y1: height - 0.5, y2: height - 0.5 }), path);
    const value = h("b");
    const range = h("small", { class: "dim" });
    return { lane, path, value, range, element: h("div", { class: "lane" }, h("header", null, h("span", null, lane.name), range, value), picture) };
  });
  const box = h("div", { class: "lanes", tabindex: 0, role: "group", "aria-label": tr("Last ten minutes") }, rows.map((each) => each.element), cursor);
  const draw = () => {
    const all = samples();
    if (all.length < 2) {
      return;
    }
    const last = all[all.length - 1][0];
    const place = (time) => (1 - (last - time) / HISTORY) * width;
    const picked = at === null ? all[all.length - 1] : all[clamp(Math.round(all.length - 1 - (1 - at) * HISTORY), 0, all.length - 1)];
    for (const { lane, path, value, range } of rows) {
      const values = all.map(lane.get);
      const known = values.filter((each) => each !== null);
      if (!known.length) {
        path.setAttribute("d", "");
        say(value, NOTHING);
        continue;
      }
      const [low, high] = [Math.min(...known), Math.max(...known)];
      let [from, to] = lane.top ? [0, Math.max(lane.top, high)] : [low, high];
      if (!lane.top && to - from < lane.least) {
        const middle = (from + to) / 2;
        [from, to] = [Math.max(0, middle - lane.least / 2), Math.max(0, middle - lane.least / 2) + lane.least];
      }
      const spots = [];
      all.forEach((moment, which) => {
        if (values[which] !== null && (which % 2 === 0 || which === all.length - 1)) {
          spots.push([place(moment[0]), height - 3 - clamp((values[which] - from) / (to - from || 1), 0, 1) * (height - 7)]);
        }
      });
      path.setAttribute("d", spots.length > 1 ? line(spots) : "");
      const now = lane.get(picked);
      say(value, (now === null ? NOTHING : now.toFixed(lane.decimals)) + " " + lane.unit);
      say(range, low.toFixed(lane.decimals) + "–" + high.toFixed(lane.decimals));
    }
    cursor.hidden = at === null;
    if (at !== null) {
      cursor.style.transform = `translateX(${place(picked[0])}px)`;
      const seconds = last - picked[0];
      // i18n: how long ago the marked point of a chart is: minutes and seconds
      say(when, trf("{0} min {1} s ago", Math.floor(seconds / 60), seconds % 60));
    } else {
      say(when, "");
    }
  };
  const look = (event) => {
    const area = box.getBoundingClientRect();
    at = clamp((event.clientX - area.left) / area.width, 0, 1);
    draw();
  };
  const off = () => {
    at = null;
    draw();
  };
  box.addEventListener("pointerdown", look);
  box.addEventListener("pointermove", look);
  box.addEventListener("pointerleave", off);
  box.addEventListener("pointercancel", off);
  box.addEventListener("blur", off);
  box.addEventListener("keydown", (event) => {
    const by = { ArrowLeft: -0.02, ArrowRight: 0.02 }[event.key];
    if (by) {
      event.preventDefault();
      at = clamp((at === null ? 1 : at) + by, 0, 1);
      draw();
    }
  });
  tick(draw);
  // i18n: the heading above small charts of one fan
  return h("section", { class: "past" }, h("h3", null, tr("Last Ten Minutes"), when), box);
}

function rangePart(fan, index) {
  if (fan.fallback === undefined) {
    return null;
  }
  const switched = fan.hold_min !== undefined;
  const controlled = fan.mode === 1 || fan.mode === 2;
  const percent = { scale: 100, decimals: 0, unit: "%" };
  const parts = [
    controlled ? note(tr("The controller's 0 to 100 % is spread over the range between the minimum and the maximum power.")) : null,
    numberRow(tr("Minimum power in %"), { ...percent, value: fan.min_power, min: 0, max: fan.max_power, send: (raw) => fanAsk(index, "minimum-power", raw) }),
    numberRow(tr("Maximum power in %"), { ...percent, value: fan.max_power, min: fan.min_power, max: 10000, send: (raw) => fanAsk(index, "maximum-power", raw) }),
    numberRow(tr("Fallback power in %"), { ...percent, decimals: 1, value: fan.fallback, min: 0, max: 10000, send: (raw) => fanAsk(index, "fallback-power", raw) }),
    switched ? toggle(tr("Never go below the minimum"), fan.hold_min, (on) => fanAsk(index, "hold-minimum-power", on ? 1 : 0)) : null,
    switched ? toggle(tr("Full power until it turns"), fan.start_boost, (on) => fanAsk(index, "start-boost", on ? 1 : 0)) : null,
    note(tr("What the output is given while its source has no value:\na sensor that has failed, or a software sensor that is not being fed.")),
  ];
  let warning = "";
  if (fan.can_stop) {
    warning = tr("This output can get 0 %. At 0 % some fans and pumps stop and others run at full power.");
    if (fan.mode === 2 && switched && !fan.hold_min) {
      // i18n: on the page of a fan output in curve mode; "Never go below the minimum" is the name of the switch below
      warning = tr(
        "This output can get 0 %: Coldplate counts a curve as giving 0 % after the device starts, until its source reaches the startup temperature. At 0 % some fans and pumps stop and others run at full power.\nTo avoid 0 %, set a minimum, switch on \"Never go below the minimum\" and give the fallback power more than 0 %.",
      );
    } else if (controlled && switched) {
      // i18n: on the page of a fan output in target temperature or curve mode; "Never go below the minimum" is the name of the switch below
      warning = tr(
        "This output can get 0 %. At 0 % some fans and pumps stop and others run at full power.\nTo avoid 0 %, set a minimum, switch on \"Never go below the minimum\" and give the fallback power more than 0 %.",
      );
    }
    parts.push(note(warning, true));
  } else if (controlled && fan.min_power < 2000) {
    warning = fan.pump
      ? trf(
          "This minimum is below {0} %. At low powers it depends on the fan or pump what happens: some stop, others run at full power. A power is a PWM duty, not a pump speed.",
          20,
        )
      : "";
    parts.push(
      note(warning || trf("This minimum is below {0} %. At low powers it depends on the fan or pump what happens: some stop, others run at full power.", 20), fan.pump),
    );
  }
  return fold("range", tr("Output Range"), parts, Boolean(warning));
}

function scalePart(fan, index) {
  const scale = !S.unit && S.topics.scales && S.topics.scales[index];
  if (!scale) {
    return null;
  }
  const send = (action) => change({ do: "speed-scale", key: scale.key, action }, tr("Changed"));
  return fold("scale", tr("Speed scale"), [
    selectRow(tr("Speed scale"), [["automatic", tr("Automatic")], ["manual", tr("Manual")]], scale.automatic ? "automatic" : "manual", send),
    scale.automatic
      ? null
      : numberRow(tr("Top of the speed scale"), { value: fan.chart_max, min: 100, max: 20000, unit: "rpm", send: (raw) => fanAsk(index, "chart-maximum-speed", raw) }),
    h(
      "div",
      { class: "row" },
      live(
        () => {
          const now = S.topics.scales && S.topics.scales[index];
          if (now && now.peak) {
            return trf("Highest sustained: {} rpm", now.peak);
          }
          return now && now.automatic ? tr("Waiting for a sustained speed") : tr("No peak recorded");
        },
        { class: "label" },
      ),
      button(tr("Reset Peak"), () => send("reset")),
    ),
  ]);
}

function overridePart(fan, index) {
  const topic = S.topics.overrides;
  if (S.unit || !topic || !topic.allowed || fan.mode >= 3) {
    return null;
  }
  const held = topic.overrides[index];
  if (held.linked) {
    return fold("override", tr("Controller override"), note(tr("This override follows values of the automation. Change it in the Coldplate window.")));
  }
  const send = (more) => {
    const now = S.told.overrides.overrides[index];
    return change({ do: "override", fan: index + 1, "input-offset": now.input_offset, "output-offset": now.output_offset, "output-scale": now.output_scale, ...more }, tr("Changed"));
  };
  const none = held.input_offset === 0 && held.output_offset === 0 && held.output_scale === 1;
  const tenths = { scale: 10, decimals: 1, min: -1000, max: 1000 };
  const reset = button(tr("Reset the Override"), () => change({ do: "reset-override", fan: index + 1 }, tr("Changed")));
  reset.disabled = none;
  return fold("override", tr("Controller override"), [
    numberRow(tr("Input offset"), { ...tenths, value: Math.round(held.input_offset * 10), unit: "K", send: (raw) => send({ "input-offset": raw / 10 }) }),
    numberRow(tr("Output offset"), { ...tenths, value: Math.round(held.output_offset * 10), unit: "%", send: (raw) => send({ "output-offset": raw / 10 }) }),
    numberRow(tr("Output scale factor"), { value: Math.round(held.output_scale * 1000), scale: 1000, decimals: 3, min: 0, max: 10000, send: (raw) => send({ "output-scale": raw / 1000 }) }),
    buttons(reset),
  ]);
}

function electricPart(fan, index) {
  const own = (part, get) => () => (S.unit ? reading(S.unit + fan.read + "/" + part) : fanNow(index) ? get(fanNow(index)) : NOTHING);
  const facts = [
    ["voltage", tr("Voltage"), (now) => fixed(now.voltage, 100, 2) + " V"],
    ["current", tr("Current"), (now) => fixed(now.current, 1000, 2) + " A"],
    ["power", tr("Power consumption"), (now) => fixed(now.watts, 100, 1) + " W"],
    fan.mode < 3 ? ["controller", tr("Controller output"), (now) => fixed(now.controller, 100, 0) + " %"] : null,
  ].filter((fact) => fact && has(fan, fact[0]));
  return facts.length ? fold("electric", tr("Measured values"), facts.map(([part, name, get]) => row(name, live(own(part, get), { class: "fact" })))) : null;
}

function namePart(fan, index) {
  const name = (text) => change(here({ do: "name", slot: "fan" + (index + 1), name: text }), tr("Changed"));
  if (S.unit) {
    return unit().names && fan.modes ? fold("name", tr("Name"), textRow(tr("Name"), fan.name, 23, name)) : null;
  }
  return fold("name", tr("Name and Pump"), [
    textRow(tr("Name"), fan.name, 23, name),
    toggle(tr("This output drives a pump"), fan.pump, (on) => change({ do: "pump", fan: index + 1, on }, tr("Changed"))),
  ]);
}

function bridgePart(index) {
  const all = fans();
  if (all.length < 2) {
    return null;
  }
  return h(
    "nav",
    { class: "bridge" },
    all.map((fan, at) => {
      const tube = level(() => {}, () => {});
      const cell = h(
        "button",
        { class: "cell-fan", type: "button", "aria-label": fan.name, "aria-current": String(at === index), onclick: () => location.replace("#/fans/" + (at + 1)) },
        plug(fan, at) || (all.length < 5 ? fan.name : icon("pump")),
        tube.element,
      );
      tick(() => tube.set(((fanNow(at) || {}).output || 0) / 100));
      return cell;
    }),
  );
}

function controllerPart(fan, index) {
  if (fan.control === undefined) {
    return [];
  }
  const offered = [...fan.choices];
  if (!offered.some(({ raw }) => raw === fan.control)) {
    offered.unshift({ raw: fan.control, name: fan.control_name });
  }
  const choices = offered.map(({ raw, name }) => [raw, name]);
  const choose = (to) => change(here({ do: "controller", fan: index + 1, to: Number(to) }), tr("Changed"));
  return [
    fan.choices.length ? selectRow(tr("Controller"), choices, fan.control, choose) : row(tr("Controller"), h("span", { class: "fact" }, fan.control_name)),
    // i18n: on the web page, below the controller of an aquaero output; {0} are the names of other outputs
    fan.shared.length ? note(trf("Changes here also apply to: {0}", fan.shared.join(", "))) : null,
  ];
}

function editPart(fan, index) {
  const parts = controllerPart(fan, index);
  if (fan.locked) {
    return [...parts, note(fan.locked)];
  }
  if (fan.mode === null) {
    // i18n: on the web page, for a fan or pump whose settings Coldplate cannot change
    return [...parts, note(tr("Coldplate can only read this output."))];
  }
  if (S.choosing === 1 || S.choosing === 2) {
    return [...parts, sourcePicks(fan, index)];
  }
  return [...parts, [presetPart, targetPart, curvePart, followPart][S.choosing ?? Math.min(fan.mode, 3)](fan, index)];
}

function fanPanel(index) {
  const fan = fans()[index];
  panel.spin = turner(fan.pump);
  tick(() => move(panel.spin, fanNow(index) && S.online ? (fanNow(index).rpm || 0) / 1000 : 0));
  const head = h("div", { class: "panel-head" }, panel.spin.element, h("h2", null, place(fan, index), fan.name));
  const modes = modesPart(fan, index);
  $("panel-modes").replaceChildren(...(modes && !wide.matches ? [modes] : []));
  return [
    wide.matches && fans().length <= TILES ? null : bridgePart(index),
    head,
    ...chainPart(index),
    wide.matches ? modes : null,
    h("div", { class: "edit" }, editPart(fan, index)),
    lanesPart(fan, index),
    rangePart(fan, index),
    overridePart(fan, index),
    scalePart(fan, index),
    electricPart(fan, index),
    namePart(fan, index),
  ];
}
function setAsk(name, value) {
  return change(here({ do: "set", name, value }), tr("Changed"));
}

function flowChoice(flow) {
  const matches = (pick) => {
    const sensor = flow.sensors[pick.sensor];
    return sensor && sensor.pulses[pick.coolant][sensor.minds_fittings ? pick.fittings : 0] === flow.pulses;
  };
  if (S.flowPick && matches(S.flowPick)) {
    return S.flowPick;
  }
  const last = S.flowPick || { coolant: 1, fittings: 0 };
  for (const coolant of [last.coolant, 1 - last.coolant]) {
    for (const fittings of [last.fittings, 1 - last.fittings]) {
      for (let sensor = 0; sensor < flow.sensors.length; sensor += 1) {
        if (matches({ sensor, coolant, fittings })) {
          return { sensor, coolant, fittings };
        }
      }
    }
  }
  return { sensor: flow.sensors.length, coolant: last.coolant, fittings: last.fittings };
}

function flowEditor(flow) {
  const pick = flowChoice(flow);
  const choose = (more) => {
    const next = { ...pick, ...more };
    S.flowPick = next;
    const sensor = flow.sensors[next.sensor];
    if (sensor) {
      setAsk("flow.pulses-per-litre", sensor.pulses[next.coolant][sensor.minds_fittings ? next.fittings : 0]);
    } else {
      drawPanel(true);
    }
  };
  const types = flow.sensors.map((sensor, at) => [at, sensor.name]);
  types.push([flow.sensors.length, tr("User defined")]);
  const known = flow.sensors[pick.sensor];
  return [
    selectRow(tr("Sensor type"), types, pick.sensor, (sensor) => choose({ sensor: Number(sensor) })),
    known ? selectRow(tr("Coolant"), [[0, "DP Ultra"], [1, tr("Water")]], pick.coolant, (coolant) => choose({ coolant: Number(coolant) })) : null,
    known && known.minds_fittings
      ? selectRow(tr("Fittings"), [[0, tr("Inner diameter over 7 mm")], [1, tr("Inner diameter of 7 mm or less")]], pick.fittings, (fittings) => choose({ fittings: Number(fittings) }))
      : null,
    numberRow(tr("Impulses per liter"), {
      value: flow.pulses,
      min: 10,
      max: 1000,
      send: (raw) => {
        S.flowPick = null;
        setAsk("flow.pulses-per-litre", raw);
      },
    }),
    numberRow(tr("Correction"), { value: flow.correction, scale: 100, decimals: 2, min: -1000, max: 1000, unit: "%", send: (raw) => setAsk("flow.correction", raw) }),
  ];
}

function softwareEditor(sensor) {
  const all = S.topics.sources ? S.topics.sources.sources : [];
  const values = (S.topics.live && S.topics.live.host) || [];
  const options = [["", trc("data source", "None")]];
  all.forEach((source, at) => {
    if (source.offered) {
      options.push([source.id, values[at] ? source.title + " (" + values[at] + ")" : source.title]);
    }
  });
  if (sensor.host_id && !options.some(([id]) => id === sensor.host_id)) {
    options.push([sensor.host_id, sensor.host_name || sensor.host_id]);
  }
  const scale = (more) => {
    const now = S.told.sensors.sensors.find((one) => one.slot === sensor.slot) || sensor;
    return change({ do: "software-scale", sensor: sensor.number, scale: now.scale, offset: now.shift, ...more }, tr("Changed"));
  };
  const far = { scale: 1000, decimals: 3, min: -1000000000, max: 1000000000 };
  return [
    selectRow(tr("Data source"), options, sensor.host_id, (source) => change({ do: "software-source", sensor: sensor.number, source: source || null }, tr("Changed"))),
    numberRow(tr("Multiplier"), { ...far, value: Math.round(sensor.scale * 1000), send: (raw) => scale({ scale: raw / 1000 }) }),
    numberRow(tr("Offset"), { ...far, value: Math.round(sensor.shift * 1000), send: (raw) => scale({ offset: raw / 1000 }) }),
    note(tr("The device is sent the value times the multiplier, plus the offset. Temperatures and percentages keep two decimals; other values are sent as whole numbers.")),
  ];
}

function pins() {
  try {
    return JSON.parse(kept(KEPT_PINS));
  } catch (error) {
    return null;
  }
}

function pinned() {
  const all = S.topics.sources ? S.topics.sources.sources : [];
  const chosen = pins();
  if (chosen) {
    return all.map((source, at) => [source, at]).filter(([source]) => chosen.includes(source.id));
  }
  const values = (S.topics.live && S.topics.live.host) || [];
  const groups = new Set();
  const first = [];
  all.forEach((source, at) => {
    if (degrees(values[at]) !== null && first.length < 3 && (source.group === all[0].group || !groups.has(source.group))) {
      groups.add(source.group);
      first.push([source, at]);
    }
  });
  return first;
}

function pin(id, on) {
  const now = pins() || pinned().map(([source]) => source.id);
  const next = on ? [...now, id] : now.filter((each) => each !== id);
  keep(KEPT_PINS, JSON.stringify(next));
  glance.key = "";
  refresh();
}

const glance = { key: "", cells: [] };

function drawGlance() {
  const shown = pinned();
  const values = (S.topics.live && S.topics.live.host) || [];
  const key = JSON.stringify(shown.map(([source]) => [source.id, source.name]));
  if (key !== glance.key) {
    glance.key = key;
    glance.cells = shown.map(([source]) => ({ value: h("b"), name: source.name, title: source.title }));
    $("glance").replaceChildren(...glance.cells.map((cell) => h("div", { class: "cell plate", title: cell.title }, h("small", null, cell.name), cell.value)));
    $("glance-part").hidden = !shown.length;
  }
  shown.forEach(([, at], place) => say(glance.cells[place].value, values[at] || NOTHING));
}

function sensorsHere() {
  if (!S.unit) {
    const values = () => (S.topics.live && S.topics.live.sensors) || [];
    return (ready("sensors") ? S.topics.sensors.sensors : []).map((sensor, at) => ({ ...sensor, renamed: true, value: () => values()[at] || NOTHING }));
  }
  const { sensors, names } = unit();
  return (sensors || []).map((sensor) => ({ ...sensor, kind: sensor.offset === null ? (sensor.slot === "flow" ? 1 : 3) : 0, renamed: names, value: () => reading(S.unit + sensor.read) }));
}

function sensorPart(sensor) {
  const flow = S.unit ? unit().flow : S.topics.sensors.flow;
  const editor = {
    0: () => numberRow(tr("Offset"), { value: sensor.offset, scale: 100, decimals: 2, min: -1500, max: 1500, unit: "K", send: (raw) => setAsk(sensor.slot + ".offset", raw) }),
    1: () => flowEditor(flow),
    2: () => softwareEditor(sensor),
  }[sensor.kind];
  return h(
    "div",
    { class: "opened" },
    sensor.renamed ? textRow(tr("Name"), sensor.name, 23, (name) => change(here({ do: "name", slot: sensor.slot, name }), tr("Changed"))) : null,
    editor ? editor() : null,
  );
}

function unreadPart() {
  const unread = (S.topics.devices && S.topics.devices.unread) || [];
  // i18n: on the web page, the heading of the connected devices that it cannot show, each with the reason
  return unread.length ? h("section", { class: "own" }, h("h3", null, tr("Devices Without Readings")), unread.map(({ name, why }) => note(name + ": " + why))) : null;
}

function readingsPanel(open) {
  const cells = [];
  const find = h("input", {
    type: "search",
    value: S.find,
    placeholder: tr("Search"),
    "aria-label": tr("Search"),
    enterkeyhint: "search",
    autocomplete: "off",
    oninput: () => {
      S.find = find.value;
      sift();
    },
  });
  const idle = [];
  const rows = sensorsHere().flatMap((sensor) => {
    const chosen = open === sensor.slot;
    const line_ = h(
      "button",
      { class: "sensor", type: "button", "data-row": true, "aria-expanded": String(chosen), onclick: () => go("readings", chosen ? "" : sensor.slot, true) },
      h("span", { class: "row-name" }, sensor.name, sensor.kind === 2 && sensor.host_name ? h("small", { class: "dim" }, sensor.host_name) : null),
      live(sensor.value, { class: "row-value" }),
      icon("chevron-down"),
    );
    cells.push({ element: line_, text: (sensor.name + " " + (sensor.host_name || "")).toLowerCase() });
    if (!chosen) {
      if (sensor.kind !== 1 && !sensor.host_id && !/\d/.test(sensor.value())) {
        idle.push(line_);
        return [];
      }
      return [line_];
    }
    return [line_, sensorPart(sensor)];
  });
  const all = S.topics.sources ? S.topics.sources.sources : [];
  const shown = new Set(pinned().map(([source]) => source.id));
  const groups = new Map();
  all.forEach((source) => {
    if (source.id.startsWith("input/") || source.id.startsWith("state/")) {
      return;
    }
    if (!groups.has(source.group)) {
      groups.set(source.group, []);
    }
    const star = h(
      "button",
      {
        class: "star",
        type: "button",
        "aria-pressed": String(shown.has(source.id)),
        // i18n: a button beside a reading: shows it on the first page, or no longer does
        "aria-label": trf("Show {0} on the first page", source.name),
        onclick: () => {
          const on = star.getAttribute("aria-pressed") !== "true";
          star.setAttribute("aria-pressed", String(on));
          pin(source.id, on);
        },
      },
      icon("star"),
    );
    const element = h(
      "div",
      { class: "reading-row", "data-row": true },
      star,
      h("span", { class: "row-name" }, source.name),
      live(() => reading(source.id), { class: "row-value" }),
    );
    cells.push({ element, text: (source.group + " " + source.name).toLowerCase() });
    groups.get(source.group).push(element);
  });
  const none = h("p", { class: "note", hidden: true }, tr("No reading has this name."));
  const [first] = S.unit ? parts(S.unit) : [];
  const order = [...groups].sort(([one], [two]) => (first ? (two === first.group) - (one === first.group) : 0));
  const folds = order.map(([group, elements]) => {
    const box = fold("group " + group, group, elements);
    box.querySelector("summary").children[0].append(h("small", { class: "dim" }, String(elements.length)));
    return box;
  });
  if (idle.length) {
    // i18n: the heading of the sensors that have no value now
    rows.push(fold("idle", tr("No value"), idle));
  }
  const own = rows.length ? h("section", { class: "own" }, h("h3", null, S.unit ? unit().title : S.topics.device.name), rows) : null;
  const sift = () => {
    const wanted = S.find.trim().toLowerCase();
    let hits = 0;
    for (const cell of cells) {
      cell.element.hidden = !cell.text.includes(wanted);
      hits += cell.element.hidden ? 0 : 1;
    }
    for (const box of [...folds, ...(own ? own.querySelectorAll(".fold") : [])]) {
      const any = box.querySelector("[data-row]:not([hidden])");
      box.hidden = !any;
      if (wanted) {
        box.open = Boolean(any);
      }
    }
    if (own) {
      own.hidden = Boolean(wanted) && !own.querySelector("[data-row]:not([hidden])");
    }
    none.hidden = hits > 0;
  };
  sift();
  return [h("div", { class: "panel-head" }, h("h2", null, tr("Readings"))), h("div", { class: "search plate" }, icon("search"), find), none, own, folds, unreadPart()];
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

function globalPart() {
  const topic = S.topics.global;
  if (!topic) {
    return null;
  }
  const own = S.topics.profiles ? S.topics.profiles.profiles : [];
  const loads = [[0, tr("None")]];
  for (let number = 1; number <= 4; number += 1) {
    loads.push([number, own[number - 1] ? own[number - 1].name : trf("Profile {0}", number)]);
  }
  const rows = topic.profiles.map((profile, index) => {
    const number = index + 1;
    const active = topic.active === number;
    const edit = (more) => change({ do: "edit-global", profile: number, ...more }, tr("Changed"));
    const picker = h("input", {
      type: "color",
      value: profile.colour,
      "aria-label": tr("Colour"),
      onchange: () => {
        picker.blur();
        edit({ colour: parseInt(picker.value.slice(1), 16) });
      },
    });
    const swatch = h("span", { class: "swatch" }, icon("", profile.icon) || icon("dot"));
    swatch.style.color = profile.colour;
    const box = fold("global " + number, [swatch, profile.name, active ? h("small", { class: "badge" }, tr("Active now")) : null], [
      buttons(button(active ? tr("Load It Again") : tr("Make It the Active Profile"), () => change({ do: "switch-global", profile: number }, ""), active ? "" : "strong")),
      textRow(tr("Name"), profile.name, 40, (name) => edit({ name })),
      row(tr("Colour"), h("span", { class: "field plate" }, picker)),
      // i18n: label; the device profile that a global profile loads when it becomes active follows
      own.length ? selectRow(tr("Device profile it loads"), loads, profile.device_profile, (loaded) => edit({ "device-profile": Number(loaded) })) : null,
    ]);
    return box;
  });
  return h(
    "section",
    { class: "own" },
    h("h3", null, tr("Global Profiles")),
    topic.running ? null : note(tr("The global profiles are switched off.")),
    topic.automatic ? note(tr("The rules choose the profile while they switch profiles.")) : null,
    rows,
    // i18n: on the web page, below the list of global profiles
    note(tr("Rules, hotkeys and the other actions of a global profile are set up in the Coldplate window.")),
  );
}

function deviceProfilesPart() {
  const topic = ready("profiles");
  if (!topic) {
    return null;
  }
  const differs = trf(
    "The device's settings differ from what is stored as profile {}, so changes are not stored in it. Switching to another profile discards the difference unless it is saved into a profile first.",
    topic.active,
  );
  // i18n: below the buttons that choose one of the device's four profiles
  const same = tr("Changes to the device's settings are also stored in the active profile.");
  const rows = topic.profiles.map((profile, index) => {
    const number = index + 1;
    const active = topic.active === number;
    return fold(
      "profile " + number,
      [h("span", { class: "place" }, String(number)), profile.name, active ? h("small", { class: "badge" }, tr("Active")) : null],
      [
        note(tr("Last update") + ": " + when(profile.saved)),
        buttons(
          active ? null : button(tr("Make It the Active Profile"), () => change({ do: "switch-profile", profile: number }, ""), "strong"),
          button(tr("Save Device Settings Into This Profile"), () => change({ do: "save-profile", profile: number }, tr("Saved"))),
        ),
        textRow(tr("Name"), profile.own_name, 40, (name) => change({ do: "rename-profile", profile: number, name }, tr("Changed"))),
        note(tr("Without a name the profile is called by its number.")),
      ],
    );
  });
  return h(
    "section",
    { class: "own" },
    h("h3", null, tr("Profile Selection")),
    note(topic.modified ? differs : same, topic.modified),
    rows,
  );
}

function profilesPanel() {
  return [h("div", { class: "panel-head" }, h("h2", null, tr("Profiles"))), globalPart(), deviceProfilesPart()];
}

function typing() {
  const active = document.activeElement;
  return Boolean(active && $("panel").contains(active) && /^(INPUT|SELECT)$/.test(active.tagName) && active.type !== "range");
}

function panelState() {
  const asked = S.page === "home" && wide.matches ? "fans" : S.page;
  const page = asked === "fans" && S.unit && !fans().length ? "readings" : asked;
  const { fans: told, sensors, sources, profiles, global, overrides, scales, device, devices: rest } = S.topics;
  const index = clamp(S.fan, 0, Math.max(0, fans().length - 1));
  if (page === "fans" && S.unit) {
    return [page, index, S.unit, S.choosing, unit()];
  }
  if (page === "fans") {
    const plain = scales && scales[index] ? [scales[index].key, scales[index].automatic, scales[index].top] : null;
    return [page, index, S.choosing, S.factors, told, overrides && overrides.allowed && overrides.overrides[index], plain, device && device.connected];
  }
  if (page === "readings") {
    return [page, S.part, S.unit, S.unit ? unit() : [sensors, device && device.connected], sources, rest && rest.unread];
  }
  return page === "profiles" ? [page, profiles, global] : [page];
}

function drawPanel(now) {
  const state = panelState();
  const [page] = state;
  const shown = page !== "home";
  const key = shown ? JSON.stringify([innerWidth, wide.matches, ...state], (name, value) => (name === "saving" ? undefined : value)) : "";
  if (key !== panel.key && (now || !(typing() || S.dragging || S.pressed || owed.act))) {
    const box = $("panel-body");
    const same = panel.page === page;
    const moved = same && panel.index !== state[1];
    const scrolled = same && !(moved && page === "fans") ? box.scrollTop : 0;
    const focused = box.contains(document.activeElement) ? [...box.querySelectorAll(CONTROLS)].indexOf(document.activeElement) : -1;
    const chose = $("panel-modes").contains(document.activeElement);
    const slid = (box.querySelector(".bridge") || {}).scrollLeft || 0;
    panel.spin?.motion?.cancel();
    Object.assign(panel, { key, page, index: state[1], ticks: [], spin: null });
    if (!shown) {
      showSheet(false);
      return;
    }
    if (page !== "fans") {
      $("panel-modes").replaceChildren();
    }
    let body = [];
    if (page === "fans") {
      body = ready("fans") && fans().length ? fanPanel(state[1]) : [note(trouble() || (S.online === false ? tr("not connected") : ""))];
    } else if (page === "readings") {
      body = readingsPanel(S.part);
    } else if (page === "profiles") {
      body = profilesPanel();
    }
    box.replaceChildren(...body.flat(Infinity).filter(Boolean));
    box.scrollTop = scrolled;
    const cell = box.querySelector(".cell-fan[aria-current=true]");
    if (cell) {
      cell.parentElement.scrollLeft = slid;
      reveal(cell);
    }
    const opened = moved && page === "readings" ? box.querySelector(".sensor[aria-expanded=true]") : null;
    const again = opened || (chose ? $("panel-modes").querySelector("[aria-checked=true]") : same && focused >= 0 ? box.querySelectorAll(CONTROLS)[focused] : null);
    if (again) {
      again.focus({ preventScroll: true });
    }
    if (opened) {
      opened.nextElementSibling.scrollIntoView({ block: "nearest" });
      opened.scrollIntoView({ block: "nearest" });
    }
    for (const tab of $("tabs").children) {
      tab.setAttribute("aria-current", tab.dataset.page === page ? "page" : "false");
      tab.hidden = tab.dataset.page === "fans" && Boolean(S.unit) && !fans().length;
    }
  } else {
    panel.ticks.forEach((show) => show());
  }
  showSheet(S.page !== "home" && !wide.matches);
  $("panel-undo").disabled = !S.undo;
}

function showSheet(open) {
  const sheet = $("panel");
  if (sheet.classList.contains("open") === open) {
    return;
  }
  sheet.classList.toggle("open", open);
  document.body.classList.toggle("covered", open);
  $("home").inert = open;
  if (open) {
    S.backTo = document.activeElement;
    sheet.setAttribute("role", "dialog");
    sheet.setAttribute("aria-modal", "true");
    $("panel-body").focus({ preventScroll: true });
  } else {
    sheet.removeAttribute("role");
    sheet.removeAttribute("aria-modal");
    if (S.backTo && S.backTo.isConnected) {
      S.backTo.focus({ preventScroll: true });
    }
  }
}

function drawBanners() {
  const { device, notice, service } = S.topics;
  const found = [];
  if (S.online === false) {
    found.push(["problem", tr("No connection to the Coldplate service."), []]);
  } else if (trouble()) {
    found.push(["problem", trouble(), []]);
  } else if (S.unit && unit().trouble) {
    found.push(["", unit().title + ": " + unit().trouble, []]);
  }
  if (S.online !== false && alarms().length) {
    const list = alarms().join(", ");
    // i18n: on the web page while the device reports alarms; {0} are the names of fans and sensors
    let text = trf("Alarm: {0}", list);
    if (S.unit) {
      // i18n: on the web page while another device than the one shown reports alarms; {0} is its name, {1} are the names of fans and sensors
      text = trf("Alarm on the {0}: {1}", device.name, list);
    }
    found.push(["problem", text, []]);
  }
  if (service && service.maintenance) {
    found.push(["", tr("Coldplate is in maintenance mode."), []]);
  }
  if (notice && device && device.connected) {
    found.push([
      "",
      (S.unit ? device.name + ": " : "") + notice.text,
      [
        [trf("Put Profile {0} Back", notice.profile), () => change({ do: "put-back" }, "")],
        [tr("Keep"), () => change({ do: "keep-settings" }, "")],
      ],
    ]);
  }
  const key = JSON.stringify(found);
  if ($("banners").dataset.key !== key) {
    $("banners").dataset.key = key;
    $("banners").replaceChildren(
      ...found.map(([kind, text, choices]) => h("div", { class: "banner " + kind }, h("p", null, text), choices.length ? buttons(choices.map(([name, act]) => button(name, act))) : null)),
    );
  }
}

function draw() {
  if ($("app").hidden) {
    return;
  }
  settleDevice();
  const shown = devices().find((one) => one.id === S.unit);
  // i18n: the state of the link between the web page and the Coldplate service
  say($("state"), S.online === false ? tr("not connected") : shown && !trouble() ? shown.title : "");
  $("app").dataset.online = String(S.online !== false);
  drawDevices();
  drawBanners();
  drawGlass();
  drawFans();
  drawDock();
  drawInputs();
  drawGlance();
  drawPanel();
  if (!S.entered && S.topics.live) {
    S.entered = true;
    requestAnimationFrame(() => {
      $("glass").classList.add("filled");
      refresh();
    });
  }
}

function refresh() {
  if (!S.due) {
    S.due = requestAnimationFrame(() => {
      S.due = 0;
      draw();
    });
  }
}

function tidy(typed) {
  const letters = typed.toUpperCase().replace(/[^A-Z0-9]/g, "");
  return (letters.match(/.{1,4}/g) || []).join("-");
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
  pay();
  const password = carried();
  if (password) {
    S.listening += 1;
    enter(password);
    return;
  }
  const [page, part] = location.hash.slice(2).split("/");
  const before = S.fan;
  S.page = ["fans", "readings", "profiles"].includes(page) ? page : "home";
  S.part = S.page === "readings" ? part || "" : "";
  if (S.page === "fans") {
    S.fan = Math.max(0, (parseInt(part, 10) || 1) - 1);
  }
  if (S.fan !== before || S.page !== "fans") {
    S.point = null;
    S.factors = false;
    S.choosing = null;
    S.auto = null;
  }
  refresh();
}

function go(page, part, replace) {
  const next = "#/" + page + (part ? "/" + part : "");
  if (location.hash === next) {
    return;
  }
  if (replace || S.page !== "home") {
    location.replace(next);
  } else {
    S.deep = true;
    location.hash = next;
  }
}

function home() {
  if (S.deep) {
    S.deep = false;
    history.back();
  } else {
    location.replace("#/home");
  }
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
  closeDialog();
  S.listening += 1;
  S.password = "";
  S.told = {};
  S.topics = {};
  S.undo = null;
  owed.act = null;
  S.online = null;
  keep(KEPT, "");
  showGate(problem);
}

function showApp() {
  if ($("app").hidden) {
    $("gate").hidden = true;
    $("app").hidden = false;
    draw();
  }
}

function enter(password, typed) {
  S.password = password;
  if (!typed) {
    showApp();
  }
  listen(typed);
}

function label(id, text, picture) {
  $(id).replaceChildren(picture ? icon(picture) : "", h("span", null, text));
}

function begin() {
  document.documentElement.lang = START.language.replace("_", "-") || "en";
  buildGlass();
  // i18n: at one end of a slider that lowers the power of all fans; a comparison: less noise
  say($("trim-low"), tr("Quieter"));
  // i18n: at one end of a slider that raises the power of all fans; a comparison: lower temperatures
  say($("trim-high"), tr("Cooler"));
  // i18n: a button that takes the last change back
  label("undo", tr("Undo"), "reset");
  label("panel-undo", tr("Undo"), "reset");
  label("panel-done", tr("Back"), "chevron-left");
  label("to-readings", tr("Readings"), "gauge");
  label("more-readings", tr("Readings"), "chevron-right");
  label("more-profiles", tr("Profiles"), "chevron-right");
  say($("inputs-title"), tr("Input Values"));
  for (const [page, name, picture] of [["fans", tr("Fan"), "fan"], ["readings", tr("Readings"), "gauge"], ["profiles", tr("Profiles"), "layers"]]) {
    $("tabs").append(h("button", { class: "tab", type: "button", "data-page": page, onclick: () => go(page, page === "fans" ? S.fan + 1 : "") }, icon(picture), h("span", null, name)));
  }
  for (const [id, page] of [["to-readings", "readings"], ["more-readings", "readings"], ["more-profiles", "profiles"]]) {
    $(id).addEventListener("click", () => go(page));
  }
  radios($("profiles"));
  radios($("devices"));
  // i18n: the name of the row of buttons that choose which connected device the web page shows
  $("devices").setAttribute("aria-label", tr("Device shown"));
  $("undo").addEventListener("click", undo);
  $("panel-undo").addEventListener("click", undo);
  $("panel-done").addEventListener("click", home);
  $("gate").addEventListener("submit", (event) => {
    event.preventDefault();
    const typed = tidy($("gate-password").value);
    if (typed) {
      enter(typed, true);
    }
  });
  $("panel").addEventListener("focusout", refresh);
  $("panel").addEventListener("pointerdown", (event) => {
    S.pressed = Boolean(event.target.closest("button, summary"));
  });
  for (const name of ["pointerup", "pointercancel"]) {
    document.addEventListener(name, () => {
      setTimeout(() => {
        S.pressed = S.dragging = false;
        refresh();
      }, 50);
    });
  }
  $("dialog").addEventListener("click", (event) => {
    if (event.target === $("dialog")) {
      closeDialog();
    }
  });
  document.addEventListener("keydown", (event) => {
    const writes = /^(text|search)$/.test((document.activeElement && document.activeElement.type) || "");
    if (event.key === "Escape" && !$("dialog").hidden) {
      closeDialog();
    } else if (event.key === "Escape" && S.page !== "home" && !wide.matches) {
      home();
    } else if (event.key === "z" && (event.ctrlKey || event.metaKey) && !writes) {
      event.preventDefault();
      undo();
    }
  });
  for (const name of ["pointerdown", "pointermove", "keydown", "scroll"]) {
    document.addEventListener(name, stir, { passive: true, capture: true });
  }
  for (const [target, name] of [[window, "resize"], [wide, "change"], [calm, "change"]]) {
    target.addEventListener(name, refresh);
  }
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      leave();
    } else {
      stir();
      refresh();
      hurry();
    }
  });
  window.addEventListener("online", hurry);
  window.addEventListener("pageshow", hurry);
  window.addEventListener("hashchange", route);
  stir();
  const password = carried() || kept(KEPT);
  route();
  if (password) {
    enter(password);
  } else {
    showGate("");
  }
}

begin();
