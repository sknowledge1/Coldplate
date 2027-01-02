"use strict";

const START = JSON.parse(document.getElementById("start").textContent);
const KEPT = "coldplate-password";
const HISTORY = 600;
const QUIET_FOR = 40000;
const STALE_FOR = 3000;
const AWAY_FOR = 10000;
const SLOW_AFTER = 1500;
const SAVING_AFTER = 700;
const FIRST_LOOK = 500;
const CATCHES_UP = 1500;
const MOST_UNDO = 20;
const SVG = "http://www.w3.org/2000/svg";
const FOLLOW =
  "M 2 12 A 4 4 0 0 1 9.87 11 L 15 11 L 15 8.4 A 1 1 0 0 1 16.65 7.64 L 20.9 11.24 A 1 1 0 0 1 20.9 12.76 L 16.65 16.36 A 1 1 0 0 1 15 15.6 L 15 13 L 9.87 13 A 4 4 0 0 1 2 12 Z M 4 12 A 2 2 0 1 0 8 12 A 2 2 0 1 0 4 12 Z";
const UNDO = "M 9 4 L 4 9 L 9 14 L 9 11 L 14 11 A 4 4 0 0 1 14 19 L 9 19 L 9 21 L 14 21 A 6 6 0 0 0 14 9 L 9 9 Z";
const COLOURS = ["#4a90d9", "#2a9d8f", "#d9962b", "#c8553d"];
const wide = matchMedia("(min-width: 900px)");

const S = {
  password: "",
  session: { name: START.session, count: 0 },
  topics: {},
  history: [],
  past: [],
  wanted: new Map(),
  undo: [],
  sure: new Set(),
  questions: [],
  running: null,
  saving: 0,
  said: "",
  problem: "",
  tab: "fans",
  part: "",
  folds: new Set(),
  choosing: null,
  point: null,
  auto: null,
  flowPick: null,
  tip: "",
  drag: null,
  pulled: false,
  scrolled: {},
  shown: "",
  focus: null,
  width: 344,
  online: null,
  listening: 0,
  heard: 0,
  told: 0,
  stop: null,
  retry: null,
  due: 0,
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

function same(first, second) {
  return first === second || JSON.stringify(first) === JSON.stringify(second);
}

function h(tag, props, ...children) {
  return { tag, props: props || {}, children: children.flat(Infinity).filter((child) => child !== null && child !== undefined && child !== false && child !== "") };
}

function dress(element, props, before) {
  for (const name of new Set([...Object.keys(before), ...Object.keys(props)])) {
    const value = props[name];
    if (name === "value") {
      if (!element.typed && element.value !== String(value)) {
        element.value = value;
      }
    } else if (name === "key" || value === before[name]) {
      continue;
    } else if (name.startsWith("on")) {
      element[name] = value || null;
    } else if (name === "style") {
      element.style.cssText = value || "";
    } else if (value === false || value === null || value === undefined) {
      element.removeAttribute(name);
    } else {
      element.setAttribute(name, value === true ? "" : value);
    }
  }
}

function patch(element, node) {
  if (element.node === node) {
    return;
  }
  if (typeof node !== "object") {
    if (element.data !== String(node)) {
      element.data = node;
    }
  } else {
    if (element.tagName !== "SELECT" || element !== document.activeElement) {
      fit(element, node.children);
    }
    dress(element, node.props, element.node ? element.node.props : {});
  }
  element.node = node;
}

function build(node, parent) {
  if (typeof node !== "object") {
    const text = document.createTextNode(node);
    text.node = node;
    return text;
  }
  const drawn = node.tag === "svg" || parent.namespaceURI === SVG;
  const element = drawn ? document.createElementNS(SVG, node.tag) : document.createElement(node.tag);
  patch(element, node);
  return element;
}

function fit(parent, nodes) {
  const kind = (node) => (typeof node === "object" ? node.tag + " " + (node.props.key ?? "") : "");
  const before = [...parent.childNodes];
  const free = new Map();
  for (const child of before) {
    const name = kind(child.node);
    free.set(name, [...(free.get(name) || []), child]);
  }
  const next = nodes.map((node) => {
    const found = (free.get(kind(node)) || []).shift();
    if (found) {
      patch(found, node);
    }
    return found || build(node, parent);
  });
  const used = new Set(next);
  before.filter((child) => !used.has(child)).forEach((child) => child.remove());
  next.forEach((child, at) => {
    if (parent.childNodes[at] !== child) {
      parent.insertBefore(child, parent.childNodes[at] || null);
    }
  });
}

function drawing(path) {
  return path ? h("svg", { class: "ic", viewBox: "0 0 24 24", "aria-hidden": "true" }, h("path", { d: path, "fill-rule": "evenodd" })) : null;
}

function icon(name) {
  return drawing(name === "follow" ? FOLLOW : START.icons[name]);
}

function units() {
  const { device, fans, devices } = S.topics;
  const octo = { id: "", title: "OCTO", fans: [], names: true };
  if (device && !device.missing) {
    Object.assign(octo, { title: device.name, problem: device.problem }, device.connected ? fans : null);
  }
  return [...(device && !device.missing ? [octo] : []), ...((devices && devices.devices) || [])];
}

function fansOf(unit) {
  return unit.fans.map((fan, index) => ({ unit, fan, index, key: (unit.id || "octo/") + (index + 1) }));
}

function everyFan() {
  return units().flatMap(fansOf);
}

function octoHas(topic) {
  const { device } = S.topics;
  return device && device.connected && S.topics[topic];
}

function on(unit, body) {
  return unit.id ? { ...body, device: unit.id } : body;
}

const listed = { topic: null, places: new Map(), units: new Map() };

function readings() {
  const topic = S.topics.sources;
  if (listed.topic !== topic) {
    Object.assign(listed, { topic, places: new Map(), units: new Map() });
    ((topic && topic.sources) || []).forEach((source, at) => {
      const cut = source.id.indexOf("/", source.id.indexOf("/") + 1) + 1;
      const id = source.id.slice(0, cut);
      listed.places.set(source.id, at);
      listed.units.set(id, [...(listed.units.get(id) || []), { read: source.id.slice(cut), name: source.name }]);
    });
  }
  return listed;
}

function valued(text) {
  return /\d/.test(text || "") ? text : "";
}

function reading(id) {
  const values = S.topics.live && S.topics.live.host;
  return valued(values && values[readings().places.get(id)]);
}

function amount(text) {
  const value = parseFloat(text);
  return Number.isFinite(value) ? value : null;
}

function degrees(text) {
  return text && text.endsWith("°C") ? amount(text) : null;
}

function measured(at) {
  const { unit, fan, index } = at;
  const live = S.topics.live || {};
  if (!unit.id) {
    const now = (live.fans || [])[index];
    return now
      ? {
          rpm: now.rpm,
          output: now.output / 100,
          source: valued(now.source_value),
          offset: now.input_offset / 100,
          plain: now.input_offset === 0 && now.output_offset === 0 && now.output_scale === 1000,
          still: now.no_speed,
          voltage: (now.voltage / 100).toFixed(2) + " V",
          current: (now.current / 1000).toFixed(2) + " A",
          watts: (now.watts / 100).toFixed(1) + " W",
        }
      : { rpm: null, output: null, source: "", offset: 0 };
  }
  const read = (part) => reading(unit.id + fan.read + "/" + part);
  const from = modeOf(at) === 3 && runsByFlow(fan) ? "flow" : fan.source_read;
  return {
    rpm: amount(read("speed")),
    output: amount(read("output")),
    source: from ? reading(unit.id + from) : "",
    offset: 0,
    plain: true,
    voltage: read("voltage"),
    current: read("current"),
    watts: read("power"),
  };
}

function unfed(at, now) {
  const { unit, fan } = at;
  const mode = modeOf(at);
  const seen = now.rpm !== null || now.output !== null;
  return (mode === 1 || mode === 2) && fan.fallback !== undefined && Boolean(fan.source_unfed || (seen && (!unit.id || fan.source_read) && !now.source));
}

function want(key, value, more) {
  S.wanted.set(key, { value, until: Infinity, ...more });
}

function got(key, told) {
  const held = S.wanted.get(key);
  if (!held) {
    return told;
  }
  if (performance.now() > held.until || same(held.value, told)) {
    S.wanted.delete(key);
    return told;
  }
  return held.value;
}

function modeOf({ key, fan }) {
  return got(key + "/mode", fan.mode);
}

function backOf({ key, fan }) {
  return got(key + "/back", fan.back ?? null);
}

function pulledTo(key, told) {
  return S.drag && S.drag.moved && S.drag.key === key ? S.drag.value : got(key, told);
}

function outputOf({ fan }, now) {
  const set = fan.mode === 0 && fan.power !== undefined ? fan.power / 100 : null;
  const ahead = fan.modes && now.plain && performance.now() - S.told < CATCHES_UP;
  return set !== null && (ahead || now.output === null) ? set : now.output;
}

function powerOf(at, now = measured(at)) {
  const known = outputOf(at, now);
  return pulledTo(at.key, known === null ? null : Math.round(known));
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

function forget(key) {
  if (owed.key === key) {
    owed.act = null;
    pay();
  }
}

function later(key, act, delay) {
  if (owed.key !== key) {
    pay();
  }
  clearTimeout(owed.timer);
  Object.assign(owed, { key, act, timer: setTimeout(pay, delay) });
}

function question(lines, yes, no = tr("Cancel")) {
  return new Promise((done) => {
    const back = S.questions.length ? S.questions[0].back : document.activeElement;
    while (S.questions.length) {
      reply(false);
    }
    S.questions.push({ lines: [lines].flat(), yes, no, done, since: performance.now(), back });
    S.focus = "#keep";
    refresh();
  });
}

function reply(yes) {
  const asked = S.questions.shift();
  if (!asked) {
    return;
  }
  asked.done(yes);
  S.focus = asked.back;
  refresh();
}

let problemTimer = 0;

function tell(text, problem) {
  S.said = text;
  if (problem) {
    S.problem = text;
    clearTimeout(problemTimer);
    problemTimer = setTimeout(() => {
      S.problem = "";
      refresh();
    }, 7000);
  } else {
    S.problem = "";
  }
  refresh();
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
    S.undo = [];
  }
}

async function ask(body) {
  let slow = 0;
  const saving = setTimeout(() => {
    slow = 1;
    S.saving += 1;
    refresh();
  }, SAVING_AFTER);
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
    clearTimeout(saving);
    S.saving -= slow;
  }
  if (answer.confirm) {
    if (!(await question(answer.question, tr("Change Anyway")))) {
      return answer;
    }
    answer.confirm.filter((token) => token.startsWith("once/")).forEach((token) => S.sure.add(token));
    return ask({ ...body, confirm: answer.confirm });
  }
  if (answer.unmark && answer.question && answer.question.length) {
    const confirmed = await question(
      // i18n: a question before a fan output stops being taken for a pump; what loses protection follows
      [tr("Stop protecting this output as a pump?"), ...answer.question],
      // i18n: a button: stop taking a fan output for a pump after the question named what loses protection
      tr("Stop Protecting"),
      // i18n: a button: keep taking a fan output for a pump
      tr("Keep Protecting"),
    );
    return confirmed ? ask({ ...body, unmark: answer.unmark }) : answer;
  }
  if (answer.review) {
    const lines = [tr("This change would act on the signal output at once."), ...answer.review];
    if (!(await question(lines, tr("Change Anyway")))) {
      return answer;
    }
    return ask({ ...body, alarm_edit: answer.alarm_edit });
  }
  if (answer.question && answer.question.length) {
    if (answer.switches === null || answer.switches === undefined) {
      tell(tr("Reload the web page and review the change again."), true);
      return answer;
    }
    const confirmed = await question([tr("Check this profile before you load it."), ...answer.question], tr("Switch Anyway"));
    return confirmed ? ask({ ...body, pump_edit: "profile" }) : { ...answer, ok: false };
  }
  if (!answer.ok) {
    tell(answer.error || tr("Coldplate's service did not answer."), true);
  }
  return answer;
}

async function change(body, text, wants = {}) {
  for (const [key, value] of Object.entries(wants)) {
    forget(key);
    want(key, value, { body });
  }
  refresh();
  const problem = S.problem;
  S.running = ask(body);
  const answer = await S.running;
  const ok = Boolean(answer && answer.ok);
  for (const key of Object.keys(wants)) {
    const held = S.wanted.get(key);
    if (held && held.body === body) {
      if (ok) {
        held.until = performance.now() + (body.device ? 4000 : 2500);
      } else {
        S.wanted.delete(key);
      }
    }
  }
  if (ok) {
    if (answer.undo) {
      S.undo = [...S.undo, { id: answer.undo, device: body.device, text }].slice(-MOST_UNDO);
    } else if (body.do !== "undo") {
      S.undo = [];
    }
    if (S.problem === problem) {
      tell(text);
    }
  }
  refresh();
  return answer;
}

async function undo() {
  pay();
  let running;
  do {
    running = S.running;
    await running;
  } while (running !== S.running);
  const last = S.undo[S.undo.length - 1];
  if (!last) {
    return;
  }
  const back = S.undo.filter((one) => one.device === last.device).reduce((newest, one) => (one.id > newest.id ? one : newest));
  S.undo = S.undo.filter((one) => one !== back);
  S.wanted.clear();
  // i18n: read out by a screen reader after the button Undo took the last change back
  const answer = await change({ do: "undo", id: back.id, device: back.device }, tr("The last change is undone."));
  if (!answer || answer.lost || answer.review || answer.confirm || answer.switches) {
    S.undo.push(back);
  }
  refresh();
}

function record(live) {
  const last = S.past[S.past.length - 1];
  if (last && last.time === live.time) {
    return;
  }
  const numbers = (texts) => Float32Array.from(texts || [], (text) => parseFloat(text));
  S.past.push({ time: live.time, host: numbers(live.host), own: numbers([...(live.sensors || []), ...(live.totals || [])]) });
  while (S.past.length > HISTORY) {
    S.past.shift();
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
  if (topic === "sources" && S.topics.sources) {
    const ids = (all) => ((all && all.sources) || []).map((source) => source.id);
    if (!same(ids(data), ids(S.topics.sources))) {
      S.past = [];
    }
  }
  if ((topic === "fans" || topic === "devices") && !same(data, S.topics[topic])) {
    S.told = performance.now();
  }
  S.topics[topic] = data;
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

const MODES = [
  ["mode-preset", () => tr("Preset")],
  ["mode-target", () => tr("Target")],
  ["mode-curve", () => tr("Curve")],
  ["follow", () => tr("Follow")],
];

const FLOW = ["gauge", () => tr("Flow")];

function runsByFlow(fan) {
  return typeof fan.flow === "number";
}

function modeLook(mode, fan) {
  return mode === 3 && runsByFlow(fan) ? FLOW : MODES[Math.min(mode, 3)];
}

function modeName(mode, fan) {
  return modeLook(mode, fan)[1]();
}

function follows(at) {
  return modeOf(at) >= 3 && !runsByFlow(at.fan);
}

function signed(value) {
  return (value > 0 ? "+" : value < 0 ? "−" : "") + Math.abs(value);
}

function pull(event, { key, value, low, high, step = 1, snap = 0, send }) {
  if (event.button || !event.isPrimary || S.online === false || value === null) {
    return;
  }
  const box = event.currentTarget;
  const touch = event.pointerType === "touch";
  let start = event.clientX;
  const drag = {
    key,
    pointer: event.pointerId,
    moved: false,
    value,
    move(next) {
      if (!box.isConnected) {
        S.drag = null;
        refresh();
        return;
      }
      const across = next.clientX - start;
      if (!drag.moved) {
        if (Math.abs(across) < (touch ? 12 : 5) || Math.abs(across) < 2 * Math.abs(next.clientY - event.clientY)) {
          return;
        }
        drag.moved = true;
        start = next.clientX;
        pay();
        box.setPointerCapture(drag.pointer);
        return;
      }
      const wanted = value + (across / box.clientWidth) * (high - low);
      const near = clamp(Number((Math.round(wanted / step) * step).toFixed(4)), low, high);
      drag.value = Math.abs(near) < snap ? 0 : near;
      refresh();
    },
    drop() {
      if (drag.value !== value) {
        send(drag.value);
      }
    },
  };
  S.drag = drag;
}

function slider({ key, value, low, high, step = 1, label, text, send, tap }) {
  const press = (event) => {
    const by = { ArrowRight: 1, ArrowUp: 1, ArrowLeft: -1, ArrowDown: -1, PageUp: 10, PageDown: -10 }[event.key];
    if (event.key === "Enter" && tap) {
      event.preventDefault();
      tap(event);
      return;
    }
    if (S.online === false || value === null || !(by || event.key === "Home" || event.key === "End")) {
      return;
    }
    event.preventDefault();
    const now = got(key, value);
    const next = by ? clamp(Number((now + by * step).toFixed(4)), low, high) : event.key === "Home" ? low : high;
    want(key, next);
    later(key, () => send(next), 400);
    refresh();
  };
  return {
    role: "slider",
    tabindex: 0,
    "aria-label": label,
    "aria-valuemin": low,
    "aria-valuemax": high,
    "aria-valuenow": value ?? low,
    "aria-valuetext": text,
    onkeydown: press,
  };
}

function parse(text) {
  const number = Number(String(text).trim().replace(",", ".").replace("−", "-"));
  return Number.isFinite(number) && String(text).trim() ? number : null;
}

async function offer(key, value, act) {
  forget(key);
  want(key, value);
  refresh();
  const answer = await act(value);
  const held = S.wanted.get(key);
  if (held && held.value === value && held.until === Infinity) {
    if (answer && !answer.ok) {
      S.wanted.delete(key);
    } else {
      held.until = performance.now() + 4000;
    }
    refresh();
  }
}

function tip(label, hint) {
  if (!hint) {
    return h("span", { class: "label" }, label);
  }
  const id = "tip " + label;
  const toggle = (event) => {
    event.stopPropagation();
    S.tip = S.tip === id ? "" : id;
    S.shown = S.tip ? ".tip.open > span" : "";
    refresh();
  };
  return h(
    "span",
    { class: S.tip === id ? "label tip open" : "label tip" },
    h("button", { type: "button", "aria-description": hint, onclick: toggle }, label),
    h("span", { "aria-hidden": "true" }, hint),
  );
}

function line(label, control, hint, look = "") {
  return h("div", { class: "ln " + look, key: label }, tip(label, hint), control);
}

function fact(label, value) {
  return value ? line(label, h("span", { class: "v" }, value), "", "low") : null;
}

function note(text) {
  return text ? h("p", { class: "say", key: text }, text) : null;
}

function number({ key, label, value, scale = 1, decimals = 0, unit = "", step = 1, low, high, plus, send }) {
  const shown = got(key, value);
  const written = (plus && shown > 0 ? "+" : "") + (shown / scale).toFixed(decimals).replace("-", "−");
  const nudge = (by) => (event) => {
    event.currentTarget.parentNode.querySelector("input").typed = false;
    const next = clamp(got(key, value) + by * step, low, high);
    want(key, next);
    later(key, () => offer(key, next, send), 350);
    refresh();
  };
  const typed = (event) => {
    const input = event.currentTarget;
    const wanted = parse(input.value);
    input.typed = false;
    const raw = Number((wanted * scale).toFixed(6));
    if (wanted !== null && input.value !== written) {
      if (raw >= low && raw <= high) {
        offer(key, Math.round(raw), send);
      } else {
        const limit = (value) => {
          const exact = String(Number((value / scale).toFixed(6)));
          return Number(exact).toFixed(Math.max(decimals, exact.split(".")[1]?.length ?? 0)).replace("-", "−") + (unit ? " " + unit : "");
        };
        // i18n: shown when somebody typed a number that a setting does not take; {0} is the setting's name, {1} the smallest and {2} the largest value with its unit
        tell(trf("{0}: enter a value from {1} to {2}.", label, limit(low), limit(high)), true);
      }
    }
    refresh();
  };
  return h(
    "span",
    { class: "num" },
    h(
      "label",
      { class: unit ? "" : "wide" },
      h("input", { type: "text", inputmode: low < 0 && unit !== "°C" ? "text" : "decimal", autocomplete: "off", enterkeyhint: "done", "aria-label": label, value: written, onfocus: (event) => event.currentTarget.select(), onchange: typed }),
      unit ? h("i", null, unit) : null,
    ),
    h("button", { type: "button", "aria-label": label + ": " + tr("Less"), onclick: nudge(-1) }, "−"),
    // i18n: read out by a screen reader for the button + beside a number
    h("button", { type: "button", "aria-label": label + ": " + tr("More"), onclick: nudge(1) }, "+"),
  );
}

function numberLine(options) {
  return line(options.label, number(options), options.hint);
}

function nameLine(value, most, send) {
  const typed = (event) => {
    const input = event.currentTarget;
    const name = input.value.trim();
    input.typed = false;
    if (name !== value) {
      send(name);
    }
    refresh();
  };
  return line(tr("Name"), h("input", { type: "text", maxlength: most, autocomplete: "off", enterkeyhint: "done", "aria-label": tr("Name"), value, onchange: typed }));
}

function choiceLine({ key, label, options, value, send, long }) {
  const shown = got(key, value);
  const pick = (event) => offer(key, event.currentTarget.value, send);
  return line(
    label,
    h("select", { "aria-label": label, value: shown, onchange: pick }, options.map(([id, name]) => h("option", { value: id }, name))),
    "",
    long ? "long" : "",
  );
}

function switchLine({ key, label, value, hint, send }) {
  const shown = got(key, value);
  return line(label, h("button", { class: "swi", type: "button", role: "switch", "aria-checked": String(Boolean(shown)), "aria-label": label, onclick: () => offer(key, !shown, send) }, h("i")), hint);
}

function picks(label, options) {
  return h(
    "div",
    { class: "seg pick", role: "group", "aria-label": label },
    options.map(({ id, name, on: chosen, choose }) => h("button", { type: "button", key: id, class: chosen ? "on" : "", "aria-pressed": String(Boolean(chosen)), onclick: choose }, name)),
  );
}

function button(name, act, strong) {
  return h("button", { class: strong ? "btn go" : "btn", type: "button", key: name, onclick: act }, name);
}

function fold(id, title, content) {
  const open = S.folds.has(id);
  const toggle = () => {
    if (!S.folds.delete(id)) {
      S.folds.add(id);
      S.shown = "[data-fold=last]";
    }
    S.folding = id;
    refresh();
  };
  return h(
    "div",
    { key: "fold " + id },
    h("button", { class: open ? "fold open" : "fold", type: "button", "aria-expanded": String(open), onclick: toggle }, title, icon("chevron-right")),
    open ? h("div", { class: "folded", "data-fold": S.folding === id ? "last" : "" }, content()) : null,
  );
}

function chart(title, points, height, range, now = "") {
  const width = S.width;
  const last = points.length ? points[points.length - 1][0] : 0;
  const shown = points.filter(([time, value]) => time > last - HISTORY && Number.isFinite(value));
  const values = shown.map(([, value]) => value);
  let [low, high] = values.length ? [Math.min(...values), Math.max(...values)] : [0, 0];
  const label = range && values.length ? trf("{0} to {1}", low.toFixed(range.decimals), high.toFixed(range.decimals)) + " " + range.unit : now;
  if (range) {
    const apart = Math.max(high - low, Math.abs(high) * 0.04, 10 ** -range.decimals * 5) * 1.3;
    [low, high] = [(low + high - apart) / 2, (low + high + apart) / 2];
  } else {
    [low, high] = [0, Math.max(1, high * 1.25)];
  }
  let [path, start, before] = ["", 0, 0];
  let area = "";
  const spot = ([time, value]) => [width - ((last - time) / HISTORY) * width, height - 1 - ((value - low) / (high - low)) * (height - 3)].map((at) => at.toFixed(1));
  shown.forEach((point) => {
    const [x, y] = spot(point);
    if (!path || point[0] - before > 5) {
      area += path ? `L${start} ${height}` : "";
      path += `M${x} ${y}`;
      area += `M${x} ${height}L${x} ${y}`;
    } else {
      path += `L${x} ${y}`;
      area += `L${x} ${y}`;
    }
    [start, before] = [x, point[0]];
  });
  area += path ? `L${start} ${height}` : "";
  return h(
    "div",
    { class: "hist", key: "history" },
    h("div", { class: "t" }, h("span", null, title), h("span", null, label)),
    h(
      "svg",
      { viewBox: `0 0 ${width} ${height}`, height, role: "img", "aria-label": title + (label ? ": " + label : "") },
      h("path", { d: area, fill: "var(--accent)", opacity: ".25" }),
      h("path", { d: path, fill: "none", stroke: "var(--line)", "stroke-width": "1.5" }),
    ),
  );
}

function fullName({ unit, fan }) {
  return everyFan().filter((other) => other.fan.name === fan.name).length > 1 ? unit.title + " " + fan.name : fan.name;
}

function alarms() {
  return (S.topics.live && S.topics.live.alarms) || [];
}

function setPower(at, percent, stay) {
  const { unit, fan, index, key } = at;
  const text = trf("{0}: {1} %", fan.name, percent);
  const shown = unit.id ? { [key]: percent, [key + "/power"]: percent } : { [key]: percent };
  if (!fan.modes) {
    return change(on(unit, { do: "fan", fan: index + 1, key: "power", value: percent * 100 }), text, shown);
  }
  const mode = modeOf(at);
  const back = stay ? null : mode === 0 ? backOf(at) : mode;
  const wants = { ...shown, [key + "/mode"]: 0, [key + "/back"]: back };
  return change(on(unit, { do: "hold", fan: index + 1, power: percent * 100, ...(stay ? { stay } : {}) }), text, wants);
}

function setFan(at, ask, field, value, text) {
  return change(on(at.unit, { do: "fan", fan: at.index + 1, key: ask, value }), at.fan.name + ": " + text, { [at.key + "/" + field]: value });
}

function goBack(at) {
  const back = backOf(at);
  forget(at.key);
  return change(on(at.unit, { do: "fan", fan: at.index + 1, key: "mode", value: back }), at.fan.name + ": " + modeName(back, at.fan), { [at.key + "/mode"]: back, [at.key + "/back"]: null });
}

function fanRow(at, chosen) {
  const { unit, fan, key } = at;
  const now = measured(at);
  const [mode, back, power] = [modeOf(at), backOf(at), powerOf(at, now)];
  const pulls = power !== null && !fan.locked && (mode === 0 || Boolean(fan.modes && mode !== null));
  const alarm = !unit.id && alarms().includes(fan.name);
  const speed = now.rpm === null ? "" : trf("{0} rpm", Math.round(now.rpm));
  const starved = unfed(at, now);
  // i18n: in place of the speed of a fan that stands still while its alarm is raised
  const words = alarm && now.rpm === 0 ? tr("Stopped") : speed;
  const why = alarm ? trf("Alarm: {0}", fan.name) : now.still ? tr("No speed signal") : starved ? tr("No value") : "";
  const spec = { key, value: power, low: 0, high: 100, send: (percent) => setPower(at, percent) };
  const open = (event) => openFan(at, event);
  const name = [unit.title + " " + fan.name, mode === null ? "" : modeName(mode, fan)].filter(Boolean).join(", ");
  const reached = [power === null ? "" : power + " %", why].filter(Boolean).join(", ");
  const returns = back !== null && mode === 0 && !(alarm && now.rpm === 0);
  // i18n: a button on the row of a fan that got a fixed power by hand; {0} is the way it was controlled before, such as Curve
  const home = returns ? trf("Back to {0}", modeName(back, fan)) : "";
  return h(
    "div",
    { class: `row${chosen ? " sel" : ""}${pulls ? " pulls" : ""}`, key, onpointerdown: pulls ? (event) => pull(event, spec) : null, onclick: open },
    h(
      "div",
      {
        class: "in",
        "data-fan": key,
        ...(pulls ? slider({ ...spec, label: name, text: reached, tap: open }) : { role: "button", tabindex: 0, "aria-label": name + ", " + reached, onkeydown: (event) => (event.key === "Enter" || event.key === " ") && open(event) }),
      },
      power === null ? null : h("i", { class: "fl", key: "fl", style: `width:${power}%` }),
      pulls ? h("i", { class: "gr", key: "gr", style: `left:${clamp(power, 0.8, 99.2)}%` }) : null,
      h("span", { class: "i" }, icon(mode === null ? "lock" : modeLook(mode, fan)[0])),
      h("span", { class: "n" }, fan.name),
      returns ? h("span", { class: "back room", key: "r" }, home) : h("span", { class: why ? "r bad" : "r", key: "r", title: why }, why ? icon("warning") : null, words),
      h("span", { class: "p" }, power === null ? "" : power + " %"),
    ),
    returns
      ? h(
          "button",
          {
            class: "back",
            type: "button",
            "aria-label": fan.name + ": " + home,
            onclick: (event) => {
              event.stopPropagation();
              if (!event.detail) {
                S.focus = `[data-fan="${CSS.escape(key)}"]`;
              }
              goBack(at);
            },
          },
          home,
        )
      : null,
  );
}

function setTrim(value) {
  // i18n: read out by a screen reader after all fans were made quieter or cooler; {0} is a signed number
  return change({ do: "trim", offset: value }, trf("All fans: {0} %", signed(value)), { trim: value });
}

function trimRow() {
  const topic = octoHas("overrides");
  if (!topic || !topic.allowed || !(topic.trim.fans.length || topic.trim.offset)) {
    return null;
  }
  const offset = pulledTo("trim", topic.trim.offset || 0);
  const spec = { key: "trim", value: offset, low: -50, high: 50, snap: 3, send: setTrim };
  const [near, far] = offset > 0 ? ["right", "left"] : ["left", "right"];
  return h(
    "div",
    { class: "row all pulls", key: "trim", onpointerdown: (event) => pull(event, spec) },
    h(
      "div",
      { class: "in", "data-fan": "trim", ...slider({ ...spec, label: tr("Quieter or cooler: percent added to the power of all fans"), text: signed(offset) + " %" }) },
      h("i", { class: "fl", style: `left:${50 + Math.min(0, offset)}%;width:${Math.abs(offset)}%` }),
      h("i", { class: "gr", style: `left:${50 + offset}%` }),
      // i18n: at one end of a slider that lowers the power of all fans; a comparison: less noise
      h("span", { class: "z" }, tr("Quieter")),
      offset ? h("span", { class: "z amt", style: `${far}:calc(50% + 10px)` }, signed(offset) + " %") : null,
      // i18n: at one end of a slider that raises the power of all fans; a comparison: lower temperatures
      h("span", { class: "z" }, tr("Cooler")),
    ),
    offset
      ? h(
          "button",
          {
            class: "back",
            type: "button",
            style: `${near}:calc(50% + 10px)`,
            onclick: () => {
              S.focus = "[data-fan=trim]";
              setTrim(0);
            },
          },
          // i18n: a button: ends the common offset of all fans; keep it short
          tr("Back to 0"),
        )
      : null,
  );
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

function bent(curve, temperature, power) {
  const last = curve.length - 1;
  const heat = clamp(temperature, curve[0][0], curve[last][0]);
  const above = Math.max(1, curve.findIndex((point) => point[0] >= heat));
  let next = curve;
  for (let turn = 0; turn < 6; turn += 1) {
    const by = power - powerAt(next, heat);
    next = next.map(([warmth, was], at) => {
      const share = turn < 4 ? Math.exp(-(((warmth - heat) / 100) ** 2) / 40) : at === above || at === above - 1 ? 1 : 0;
      return [warmth, clamp(was + by * share, 0, 10000)];
    });
  }
  for (let at = above + 1; at <= last; at += 1) {
    if (curve[at][1] >= curve[at - 1][1]) {
      next[at][1] = Math.max(next[at][1], next[at - 1][1]);
    }
  }
  for (let at = above - 2; at >= 0; at -= 1) {
    if (curve[at][1] <= curve[at + 1][1]) {
      next[at][1] = Math.min(next[at][1], next[at + 1][1]);
    }
  }
  return next.map(([warmth, was]) => [warmth, Math.round(was / 10) * 10]);
}

function reachOf(at, curve, point) {
  const upright = at.fan.control !== undefined;
  const [below, above] = [curve[point - 1], curve[point + 1]];
  const apart = at.unit.id ? 10 : 0;
  return {
    cold: upright ? curve[point][0] : below ? below[0] + apart : -2000,
    hot: upright ? curve[point][0] : above ? above[0] - apart : 11000,
    least: upright ? Math.max(100, below ? below[1] : 0) : 0,
    most: upright && above ? above[1] : 10000,
  };
}

function sayPoint([warmth, power]) {
  // i18n: read out by a screen reader for a point of a fan curve: {0} °C gives {1} % of power
  return trf("{0} °C gives {1} %", (warmth / 100).toFixed(1), Math.round(power / 100));
}

function sendPoint(at, curve, point) {
  const [temperature, power] = curve[point];
  return change(on(at.unit, { do: "curve-point", fan: at.index + 1, point, temperature, power }), at.fan.name + ": " + sayPoint(curve[point]), { [at.key + "/curve"]: curve });
}

function sendCurve(at, curve, heat) {
  return change(on(at.unit, { do: "curve", fan: at.index + 1, points: curve }), at.fan.name + ": " + sayPoint([heat, powerAt(curve, heat)]), { [at.key + "/curve"]: curve });
}

function choosePoint(at, point) {
  pay();
  S.point = point === null ? null : { key: at.key, point };
  S.focus = "[data-dot]";
  S.shown = point === null ? "" : ".point";
  refresh();
}

function moved(at, curve, point, warmth, power) {
  const reach = reachOf(at, curve, point);
  return curve.map((each, which) => (which === point ? [clamp(warmth, reach.cold, reach.hot), clamp(power, reach.least, reach.most)] : each));
}

function curvePart(at, height) {
  const { unit, fan, key } = at;
  const own = key + "/curve";
  const curve = pulledTo(own, fan.curve);
  const last = curve.length - 1;
  const now = measured(at);
  const warm = degrees(now.source);
  const heat = warm === null ? null : (warm + now.offset) * 100;
  const upright = fan.control !== undefined;
  const chosen = S.point && S.point.key === key && S.point.point <= last ? S.point.point : null;
  const nearest = heat === null ? last >> 1 : curve.reduce((best, [warmth], which) => (Math.abs(warmth - heat) < Math.abs(curve[best][0] - heat) ? which : best), 0);
  const held = chosen ?? (upright ? nearest : null);
  const drag = S.drag && S.drag.moved && S.drag.key === own ? S.drag : null;
  const [from, to] = drag
    ? drag.range
    : [Math.min(20, Math.floor(Math.min(heat ?? 2000, curve[0][0]) / 1000) * 10), Math.max(50, Math.ceil(Math.max(heat ?? 5000, curve[last][0]) / 1000) * 10)];
  const width = S.width;
  const [left, right, top, bottom] = [44, 12, 14, 24];
  const x = (raw) => left + ((clamp(raw / 100, from, to) - from) / (to - from)) * (width - left - right);
  const y = (raw) => height - bottom - (raw / 10000) * (height - top - bottom);
  const spot = held !== null ? curve[held] : heat === null ? null : [heat, powerAt(curve, heat)];
  const path = [[from * 100, curve[0][1]], ...curve, [to * 100, curve[last][1]]].map(([warmth, power], step) => (step ? "L" : "M") + x(warmth).toFixed(1) + " " + y(power).toFixed(1)).join("");
  const grid = [0, 25, 50, 75, 100].map((percent) => [
    h("path", { d: `M${left} ${y(percent * 100)}H${width - right}`, stroke: "var(--grid)" }),
    h("text", { x: left - 6, y: y(percent * 100) + 4, "text-anchor": "end" }, percent === 100 ? "100 %" : String(percent)),
  ]);
  const source = unit.sources ? (unit.sources.find(({ raw }) => raw === got(key + "/source", fan.source)) || { name: fan.source_name }).name : fan.source_name;
  const stride = to - from > 50 ? 20 : 10;
  for (let degree = from; degree <= to; degree += stride) {
    if (heat === null || Math.abs(x(degree * 100) - x(heat)) > 88) {
      grid.push(h("text", { x: x(degree * 100), y: height - 6, "text-anchor": degree === to ? "end" : degree === from ? "start" : "middle" }, String(degree)));
    }
  }
  const grab = (event) => {
    event.stopPropagation();
    if (event.button || !event.isPrimary || S.online === false) {
      return;
    }
    const picture = event.currentTarget.closest("svg");
    const deep = (picture.clientHeight * (height - top - bottom)) / height;
    const broad = (picture.clientWidth * (width - left - right)) / width;
    picture.setPointerCapture(event.pointerId);
    let start = event;
    const pulled = {
      key: own,
      pointer: event.pointerId,
      moved: false,
      value: curve,
      range: [from, to],
      move(next) {
        const [across, down] = [next.clientX - start.clientX, next.clientY - start.clientY];
        if (!pulled.moved) {
          if (Math.hypot(chosen === null ? 0 : across, down) >= (event.pointerType === "touch" ? 12 : 4)) {
            pulled.moved = true;
            start = next;
          }
          return;
        }
        const power = clamp(Math.round((spot[1] - (down / deep) * 10000) / 100) * 100, 0, 10000);
        const warmth = Math.round((spot[0] + (across / broad) * (to - from) * 100) / 50) * 50;
        pulled.value = held === null ? bent(curve, heat, power) : moved(at, curve, held, warmth, power);
        refresh();
      },
      drop() {
        if (!same(pulled.value, curve)) {
          if (held === null) {
            sendCurve(at, pulled.value, heat);
          } else {
            sendPoint(at, pulled.value, held);
          }
        }
      },
      tap: () => choosePoint(at, chosen === null ? nearest : null),
    };
    S.drag = pulled;
  };
  const press = (event) => {
    const lift = { ArrowUp: 100, ArrowDown: -100, PageUp: 1000, PageDown: -1000 }[event.key];
    const side = { ArrowRight: 50, ArrowLeft: -50 }[event.key];
    if (event.key === "Enter" || event.key === " ") {
      choosePoint(at, chosen === null ? nearest : null);
    } else if (S.online !== false && (lift || (side && held !== null))) {
      const next = held === null ? bent(curve, heat, clamp(Math.round(spot[1] / 100) * 100 + lift, 0, 10000)) : moved(at, curve, held, spot[0] + (side || 0), spot[1] + (lift || 0));
      want(own, next);
      later(own, () => (held === null ? sendCurve(at, next, heat) : sendPoint(at, next, held)), 400);
      refresh();
    } else {
      return;
    }
    event.preventDefault();
  };
  const label = trf("Point {0}", (held ?? nearest) + 1);
  const dot = spot
    ? h(
        "g",
        {
          class: held === null || upright ? "dot" : "dot free",
          key: "dot",
          "data-dot": true,
          tabindex: 0,
          role: "slider",
          "aria-label": held === null ? tr("Curve") : label,
          "aria-orientation": "vertical",
          "aria-valuemin": 0,
          "aria-valuemax": 100,
          "aria-valuenow": Math.round(spot[1] / 100),
          "aria-valuetext": sayPoint(spot),
          onpointerdown: grab,
          onkeydown: press,
        },
        h("circle", { cx: x(spot[0]), cy: y(spot[1]), r: 22, fill: "transparent" }),
        h("circle", { cx: x(spot[0]), cy: y(spot[1]), r: 10, fill: "var(--knob)", stroke: "var(--window)", "stroke-width": 3 }),
      )
    : null;
  const beside = spot && x(spot[0]) > width * 0.55 ? -18 : 18;
  const picture = h(
    "svg",
    { class: "curve", key: "curve", viewBox: `0 0 ${width} ${height}`, height, role: "group", "aria-label": tr("Fan curve: controller output over the temperature of the source") },
    grid,
    heat === null ? null : h("text", { class: "now", x: clamp(x(heat), left + 48, width - 66), y: height - 6, "text-anchor": "middle" }, `${source} ${now.source}${now.offset ? " " + signed(Number(now.offset.toFixed(1))) + " K" : ""}`),
    h("path", { d: `${path}V${y(0)}H${left}Z`, fill: "var(--accent)", opacity: ".2" }),
    fan.startup > from * 100 && fan.startup < to * 100 ? h("path", { class: "start", d: `M${x(fan.startup)} ${top}V${y(0)}` }) : null,
    h("path", { d: path, fill: "none", stroke: "var(--line)", "stroke-width": 2.5 }),
    heat === null ? null : h("path", { d: `M${x(heat)} ${y(0)}V${y(powerAt(curve, heat))}`, stroke: "var(--line)", "stroke-width": 1.5, "stroke-dasharray": "3 4" }),
    curve.map((point, which) =>
      which === held
        ? null
        : h(
            "g",
            {
              class: "pn",
              key: "point " + which,
              role: "button",
              tabindex: spot ? -1 : 0,
              "aria-label": trf("Point {0}", which + 1) + ", " + sayPoint(point),
              onclick: () => choosePoint(at, which),
              onkeydown: (event) => event.key === "Enter" && choosePoint(at, which),
            },
            h("circle", { cx: x(point[0]), cy: y(point[1]), r: 14, fill: "transparent" }),
            h("circle", { cx: x(point[0]), cy: y(point[1]), r: 4, fill: "var(--line)" }),
          ),
    ),
    dot,
    drag && spot
      ? h("text", { class: "pulled", x: x(spot[0]) + beside, y: Math.max(20, y(spot[1]) - 12), "text-anchor": beside < 0 ? "end" : "start" }, `${held === null || upright ? "" : (spot[0] / 100).toFixed(1) + " °C  "}${Math.round(spot[1] / 100)} %`)
      : null,
  );
  if (chosen === null) {
    return picture;
  }
  const reach = reachOf(at, curve, chosen);
  const [warmths, powers] = fan.ranges ? fan.ranges[chosen] : [[reach.cold, reach.hot], [reach.least, reach.most]];
  const warmTo = (raw) => sendPoint(at, got(own, fan.curve).map((point, which) => (which === chosen ? [raw, point[1]] : point)), chosen);
  const step = (by) => {
    choosePoint(at, (chosen + by + last + 1) % (last + 1));
    S.focus = null;
  };
  const near = (name, look, by) => h("button", { type: "button", "aria-label": name, class: look, onclick: () => step(by) }, icon("chevron-right"));
  return [
    picture,
    h(
      "div",
      { class: "lns point", key: "point" },
      h(
        "div",
        { class: "top" },
        label,
        h("span", { class: "pnav" }, near(tr("Previous Point"), "rev", -1), near(tr("Next Point"), "", 1), h("button", { type: "button", "aria-label": tr("Close"), onclick: () => choosePoint(at, null) }, icon("close"))),
      ),
      warmths
        ? numberLine({ key: `${own}/${chosen}/t`, label: tr("Temperature"), value: curve[chosen][0], scale: 100, decimals: 1, unit: "°C", step: 50, low: warmths[0], high: warmths[1], send: warmTo })
        : fact(tr("Temperature"), (curve[chosen][0] / 100).toFixed(1) + " °C"),
      powers
        ? numberLine({ key: `${own}/${chosen}/p`, label: trc("fan", "Power"), value: curve[chosen][1], scale: 100, unit: "%", step: 100, low: Math.max(reach.least, powers[0]), high: powers[1], send: (raw) => sendPoint(at, got(own, fan.curve).map((point, which) => (which === chosen ? [point[0], raw] : point)), chosen) })
        : fact(trc("fan", "Power"), Math.round(curve[chosen][1] / 100) + " %"),
    ),
  ];
}

function chooseMode(at, next) {
  const { unit, fan, key } = at;
  const mode = Math.min(modeOf(at), 3);
  const back = backOf(at);
  pay();
  S.choosing = null;
  S.point = null;
  if (next === mode) {
    refresh();
  } else if (back !== null && next === Math.min(back, 3)) {
    goBack(at);
  } else if ((next === 3 && !runsByFlow(fan)) || (unit.id && unit.sources && fan.source_read === null && next)) {
    S.choosing = { key, mode: next };
    refresh();
  } else if (next === 0 && powerOf(at) !== null) {
    setPower(at, powerOf(at), true);
  } else {
    setFan(at, "mode", "mode", next, modeName(next, fan));
  }
}

function circles(at, leader) {
  for (let turns = 0, next = leader; turns < 9; turns += 1) {
    if (!next || next.index === at.index) {
      return true;
    }
    if (!follows(next)) {
      return false;
    }
    next = fansOf(at.unit)[modeOf(next) - 3];
  }
  return true;
}

function leaderOf(at) {
  let leader = at;
  for (let turns = 0; turns < 9 && follows(leader); turns += 1) {
    leader = fansOf(at.unit)[modeOf(leader) - 3];
  }
  return leader;
}

function followPart(at) {
  const leader = modeOf(at) - 3;
  const offered = fansOf(at.unit).filter((other) => other.index === leader || !circles(at, other));
  return picks(
    // i18n: the heading of a list of fans; the chosen one is followed
    tr("Fan to follow"),
    offered.map((other) => ({
      id: other.key,
      name: other.fan.name,
      on: other.index === leader,
      choose: () => {
        S.choosing = null;
        change(on(at.unit, { do: "fan", fan: at.index + 1, key: "mode", value: 3 + other.index }), at.fan.name + ": " + trf("Follows {0}", other.fan.name), {
          [at.key + "/mode"]: 3 + other.index,
          [at.key + "/back"]: null,
        });
      },
    })),
  );
}

function sourcePart(at) {
  const { unit, fan, key } = at;
  const next = S.choosing ? S.choosing.mode : null;
  const chosen = next === null ? got(key + "/source", fan.source) : null;
  const offered = unit.sources.some(({ raw }) => raw === fan.source) || next !== null ? unit.sources : [...unit.sources, { raw: fan.source, name: fan.source_name }];
  const choose = (raw) => {
    S.choosing = null;
    if (next === null) {
      setFan(at, "source", "source", raw, offered.find((source) => source.raw === raw).name);
    } else {
      change(on(unit, { do: "source", fan: at.index + 1, mode: next, source: raw }), fan.name + ": " + modeName(next, fan), { [key + "/mode"]: next, [key + "/source"]: raw, [key + "/back"]: null });
    }
  };
  return h(
    "div",
    { key: "source" },
    h("div", { class: "cap" }, tr("Controller source")),
    picks(
      tr("Controller source"),
      offered.map(({ raw, name }) => ({ id: raw, name, on: raw === chosen, choose: () => choose(raw) })),
    ),
    chosen === 4
      ? note(tr("Not confirmed on a device: Coldplate assumes the flow is read as a temperature, 10 l/h as 1 °C. Coldplate offers the flow as a source only while a fan uses it."))
      : null,
  );
}

function automaticPart(at) {
  const { unit, fan, key } = at;
  if (!S.auto || S.auto.key !== key) {
    const start = () => {
      const [first, last] = [fan.curve[0], fan.curve[fan.curve.length - 1]];
      S.auto = { key, from: first[0], to: last[0], low: first[1], high: last[1], shape: 0 };
      S.shown = ".auto";
      refresh();
    };
    return button(tr("Automatic Setup"), start);
  }
  const auto = S.auto;
  const field = (label, name, more) => numberLine({ key: key + "/auto/" + name, label, value: auto[name], send: (raw) => Object.assign(auto, { [name]: raw }) && null, ...more });
  const warmth = { scale: 100, decimals: 1, unit: "°C", step: 100 };
  const percent = { scale: 100, unit: "%", step: 100, low: 0, high: 10000 };
  const close = () => {
    S.auto = null;
    refresh();
  };
  const make = async () => {
    pay();
    const { from, to, low, high, shape } = auto;
    const answer = await change(on(unit, { do: "make-curve", fan: at.index + 1, from, to, low, high, shape }), fan.name + ": " + tr("Automatic Setup"));
    if (answer && answer.ok) {
      S.auto = S.point = null;
      S.shown = ".curve";
      refresh();
    }
  };
  return h(
    "div",
    { class: "lns auto", key: "auto" },
    h("div", { class: "top" }, tr("Automatic Setup"), h("span", { class: "pnav" }, h("button", { type: "button", "aria-label": tr("Close"), onclick: close }, icon("close")))),
    field(tr("Minimum temperature"), "from", { ...warmth, low: -2000, high: auto.to - 100 }),
    field(tr("Maximum temperature"), "to", { ...warmth, low: auto.from + 100, high: 11000 }),
    field(tr("Minimum power"), "low", percent),
    field(tr("Maximum power"), "high", percent),
    field(tr("Curve shape"), "shape", { low: -30, high: 30, hint: tr("0 is a straight line. Above 0 the curve rises late and steeply, below 0 early.") }),
    // i18n: a button: makes the curve from the values typed above it
    button(tr("Make the Curve"), make, true),
  );
}

function controllerPart(at) {
  const { unit, fan, key } = at;
  if (unit.id) {
    return fan.p === undefined ? [] : factorsPart(at);
  }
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
  const own = fan.speed_choice >= 5 || S.folds.has(key + "/factors");
  const pick = (choice) => {
    S.folds.delete(key + "/factors");
    if (Number(choice) < 5) {
      return change({ do: "controller-speed", fan: at.index + 1, speed: 2 - Number(choice) }, fan.name + ": " + speeds[choice]);
    }
    S.folds.add(key + "/factors");
    return null;
  };
  return [
    choiceLine({ key: key + "/speed", label: tr("Controller speed"), options: speeds.map((name, choice) => [choice, name]), value: own ? 5 : fan.speed_choice, send: pick }),
    own ? factorsPart(at) : overflowNote(fan),
  ];
}

function overflowNote(fan) {
  return fan.p > 3650
    ? note(
        trf(
          "When the source is more than {0} K away from the target, the device's calculation overflows: the fan can then drop to 0 %.",
          (Math.floor(134217727 / fan.p / 10) / 10).toFixed(1),
        ),
      )
    : null;
}

function factorsPart(at) {
  const { fan } = at;
  const factor = (label, ask, name, more) => numberLine({ key: at.key + "/" + name, label, value: fan[name], step: 5, low: 0, high: 30000, send: (raw) => setFan(at, ask, name, raw, label), ...more });
  return [
    factor(tr("Factor P"), "factor-p", "p", { step: 50 }),
    overflowNote(fan),
    factor(tr("Factor I"), "factor-i", "i"),
    factor(tr("Factor D"), "factor-d", "d"),
    factor(tr("D reset time"), "reset-time", "reset_time", { scale: 10, decimals: 1, step: 1, low: 1, high: 600, unit: "s" }),
    factor(tr("Hysteresis"), "hysteresis", "hysteresis", { scale: 100, decimals: 1, step: 10, high: 1000, unit: "K" }),
  ];
}

function rangePart(at) {
  const { fan, key } = at;
  const percent = (label, ask, name, more) =>
    numberLine({ key: key + "/" + name, label, value: fan[name], scale: 100, unit: "%", step: 100, low: 0, high: 10000, send: (raw) => setFan(at, ask, name, raw, label), ...more });
  const flag = (label, ask, name, hint) => switchLine({ key: key + "/" + name, label, value: fan[name], hint, send: (yes) => setFan(at, ask, name, yes ? 1 : 0, label) });
  return {
    limits: [
      percent(tr("Minimum power"), "minimum-power", "min_power", { high: fan.max_power, hint: tr("The controller's 0 to 100 % is spread over the range between the minimum and the maximum power.") }),
      fan.pump && fan.min_power < 2000
        ? note(
            trf(
              "This minimum is below {0} %. At low powers it depends on the fan or pump what happens: some stop, others run at full power. A power is a PWM duty, not a pump speed.",
              20,
            ),
          )
        : null,
      percent(tr("Maximum power"), "maximum-power", "max_power", { low: fan.min_power }),
      percent(tr("Fallback power"), "fallback-power", "fallback", { hint: tr("What the output is given while its source has no value:\na sensor that has failed, or a software sensor that is not being fed.") }),
      fan.hold_min === undefined
        ? null
        : flag(tr("Never go below the minimum"), "hold-minimum-power", "hold_min", fan.can_stop ? tr("This output can get 0 %. At 0 % some fans and pumps stop and others run at full power.") : ""),
    ],
    boost: fan.start_boost === undefined ? null : flag(tr("Use start boost"), "start-boost", "start_boost", tr("Full power until the fan shows a speed signal.")),
  };
}

function overridePart(at) {
  const topic = octoHas("overrides");
  if (at.unit.id || !topic || !topic.allowed || follows(at)) {
    return null;
  }
  const { fan, index, key } = at;
  const held = topic.overrides[index];
  const send = (label, more) => {
    const now = S.topics.overrides.overrides[index];
    return change({ do: "override", fan: index + 1, "input-offset": now.input_offset, "output-offset": now.output_offset, "output-scale": now.output_scale, ...more }, fan.name + ": " + label);
  };
  const field = (label, ask, name, more) =>
    numberLine({ key: key + "/" + name, label, value: Math.round(held[name] * more.scale), low: -1000, high: 1000, send: (raw) => send(label, { [ask]: raw / more.scale }), ...more });
  const none = held.input_offset === 0 && held.output_offset === 0 && held.output_scale === 1;
  const reset = () => {
    pay();
    S.focus = "[data-fold] .fold";
    change({ do: "reset-override", fan: index + 1 }, fan.name + ": " + tr("Reset the Override"));
  };
  return fold(key + "/override", tr("Controller override"), () =>
    held.linked
      ? note(tr("This override follows values of the automation. Change it in the Coldplate window."))
      : h(
          "div",
          { class: "lns" },
          field(tr("Input offset"), "input-offset", "input_offset", { scale: 10, decimals: 1, step: 5, unit: "K", plus: true }),
          field(tr("Output offset"), "output-offset", "output_offset", { scale: 10, decimals: 1, step: 10, unit: "%", plus: true }),
          field(tr("Output scale factor"), "output-scale", "output_scale", { scale: 1000, decimals: 3, step: 50, low: 0, high: 10000 }),
          none ? null : button(tr("Reset the Override"), reset),
        ),
  );
}

function setupPart(at) {
  const { unit, fan, index, key } = at;
  const mode = modeOf(at);
  const controlled = mode === 1 || mode === 2;
  const { limits, boost } = rangePart(at);
  const start = () =>
    numberLine({
      key: key + "/startup",
      label: tr("Startup temperature"),
      // i18n: explains the startup temperature of a fan curve
      hint: tr("Below this the curve gives 0 %."),
      value: fan.startup,
      scale: 100,
      decimals: 1,
      unit: "°C",
      step: 50,
      low: -2000,
      high: 11000,
      send: (raw) => setFan(at, "startup-temperature", "startup", raw, tr("Startup temperature")),
    });
  const name = (text) => change(on(unit, { do: "name", slot: "fan" + (index + 1), name: text }), tr("Name") + ": " + text);
  return [
    controlled ? (unit.sources ? sourcePart(at) : fact(tr("Controller source"), fan.source_name)) : null,
    mode === 2 ? h("div", { class: "lns", key: "start" }, start(), automaticPart(at)) : null,
    mode === 1 ? h("div", { class: "lns", key: "speed" }, controllerPart(at)) : null,
    mode ? h("div", { class: "lns", key: "limits" }, limits) : null,
    overridePart(at),
    h(
      "div",
      { class: "lns", key: "rest" },
      boost,
      unit.id
        ? null
        : switchLine({ key: key + "/pump", label: tr("This output drives a pump"), value: fan.pump, send: (yes) => change({ do: "pump", fan: index + 1, on: yes }, fan.name + ": " + tr("This output drives a pump")) }),
      unit.names ? nameLine(fan.name, 23, name) : null,
    ),
    factsPart(at),
  ];
}

function factsPart(at) {
  const now = measured(at);
  const facts = [fact(tr("Voltage"), now.voltage), fact(tr("Current"), now.current), fact(tr("Power consumption"), now.watts)];
  return facts.some(Boolean) ? h("div", { key: "facts" }, facts) : null;
}

function speedPart(at, height) {
  const { unit, fan, index } = at;
  const place = readings().places.get(unit.id + fan.read + "/speed");
  if (unit.id && place === undefined) {
    return null;
  }
  const points = unit.id ? S.past.map((moment) => [moment.time, moment.host[place]]) : S.history.map((moment) => [moment[0], moment[1][index]]);
  const { rpm } = measured(at);
  return chart(tr("Speed in the Last Ten Minutes"), points, height, null, rpm === null ? "" : trf("{0} rpm", Math.round(rpm)));
}

function fanPart(at, height) {
  const { unit, fan, key } = at;
  const now = measured(at);
  const mode = modeOf(at);
  const choosing = S.choosing && S.choosing.key === key ? S.choosing.mode : null;
  const shown = choosing ?? (mode === null ? null : Math.min(mode, 3));
  const leader = leaderOf(at);
  const parts = [];
  if (fan.control !== undefined) {
    const offered = fan.choices.some(({ raw }) => raw === fan.control) ? fan.choices : [{ raw: fan.control, name: fan.control_name }, ...fan.choices];
    const choose = (to) => change(on(unit, { do: "controller", fan: fan.number ?? at.index + 1, to: Number(to) }), fan.name + ": " + tr("Controller"));
    parts.push(
      fan.choices.length
        ? choiceLine({ key: key + "/control", label: tr("Controller"), options: offered.map(({ raw, name }) => [raw, name]), value: fan.control, send: choose, long: true })
        : fact(tr("Controller"), fan.control_name),
      // i18n: on the web page, below the controller of an aquaero output; {0} are the names of other outputs
      fan.shared.length ? note(trf("Changes here also apply to: {0}", fan.shared.join(", "))) : null,
    );
  }
  if (fan.modes && !fan.locked) {
    parts.push(
      h(
        "div",
        { class: "seg modes", role: "group", "aria-label": tr("Mode"), key: "modes" },
        MODES.slice(0, fan.modes).map((_, next) => modeLook(next, fan)).map(([look, name], next) =>
          h("button", { type: "button", key: next, class: shown === next ? "on" : "", "aria-pressed": String(shown === next), onclick: () => chooseMode(at, next) }, icon(look), name()),
        ),
      ),
    );
  }
  parts.push(note(unit.note), choosing === null && unfed(leader, measured(leader))
      ? note((leader.key === key ? "" : leader.fan.name + ": ") + trf("The source has no value: this output gets its fallback power, {0} %.", leader.fan.fallback / 100))
      : null, note(fan.source_note));
  if (fan.locked) {
    parts.push(note(fan.locked));
  } else if (mode === null) {
    // i18n: on the web page, for a fan or pump whose settings Coldplate cannot change
    parts.push(unit.ready === false ? null : note(tr("Coldplate can only read this output.")));
  } else if (choosing === 1 || choosing === 2) {
    parts.push(sourcePart(at));
  } else if (shown === 3 && runsByFlow(fan)) {
    parts.push(
      fan.flow_floor && fan.flow < fan.flow_floor
        ? note(tr("Without a flow sensor the pump shows no flow below 80 l/h (21 US gal/h). Choose a higher target."))
        : now.source
          ? null
          : note(tr("The pump reports no flow. In this mode it may then stay at its minimum power.")),
      h(
        "div",
        { class: "lns", key: "flow" },
        numberLine({
          key: key + "/flow",
          label: tr("Target flow"),
          value: fan.flow,
          scale: 10,
          decimals: 1,
          unit: "l/h",
          step: 50,
          low: 500,
          high: 3000,
          send: (raw) => setFan(at, "flow", "flow", raw, tr("Target flow") + " " + (raw / 10).toFixed(1) + " l/h"),
        }),
        fact(tr("Flow"), now.source),
      ),
    );
  } else if (shown === 3) {
    parts.push(followPart(at));
  } else if (shown === 2) {
    parts.push(curvePart(at, height ? 270 : 190));
  } else if (shown === 1) {
    parts.push(
      h(
        "div",
        { class: "lns", key: "target" },
        numberLine({
          key: key + "/target",
          label: tr("Target temperature"),
          hint: tr("The controller aims for this temperature, but it can still get warmer."),
          value: fan.target,
          scale: 100,
          decimals: 1,
          unit: "°C",
          step: 50,
          low: fan.target_range?.[0] ?? -4000,
          high: fan.target_range?.[1] ?? 12000,
          send: (raw) => setFan(at, "target-temperature", "target", raw, tr("Target temperature") + " " + (raw / 100).toFixed(1) + " °C"),
        }),
        fact(fan.source_name, now.source),
      ),
    );
  } else {
    const power = Math.round(unit.id ? fan.power / 100 : outputOf(at, now));
    parts.push(numberLine({ key: unit.id ? key + "/power" : key, label: trc("fan", "Power"), value: power, unit: "%", low: fan.control === undefined ? 0 : 1, high: 100, send: (percent) => setPower(at, percent) }));
  }
  parts.push(speedPart(at, height ? 90 : 56));
  // i18n: a heading that opens the rarely changed settings of a fan
  parts.push(fan.modes && !fan.locked && choosing === null ? fold("setup", tr("Fan Setup"), () => setupPart(at)) : fan.modes ? null : factsPart(at));
  return parts;
}

function openFan(at, event) {
  const box = event.currentTarget.closest(".row");
  if (event.type === "click") {
    document.activeElement.blur();
  }
  const top = box.getBoundingClientRect().top;
  const closes = !wide.matches && S.tab === "fans" && S.part === at.key;
  pay();
  go("fans", closes ? "" : at.key);
  draw();
  const list = box.closest(".scroll");
  if (box.isConnected && list) {
    list.scrollTop += box.getBoundingClientRect().top - top;
    reveal(".more");
  }
}

function sensorsOf(unit) {
  const live = S.topics.live || {};
  const own = (at) => S.past.map((moment) => [moment.time, moment.own[at]]);
  if (!unit.id) {
    const topic = octoHas("sensors");
    if (!topic) {
      return [];
    }
    const texts = live.sensors || [];
    const count = topic.sensors.length;
    const spots = (at) => (at < 4 ? S.history.map((moment) => [moment[0], (moment[4][at] ?? NaN) / 100]) : own(at));
    return [
      ...topic.sensors.map((sensor, at) => ({ ...sensor, key: "octo/" + sensor.slot, text: valued(texts[at]), points: () => spots(at) })),
      ...(topic.totals || []).map((name, at) => ({ key: "octo/total" + at, name, text: valued((live.totals || [])[at]), points: () => own(count + at) })),
    ];
  }
  const known = (unit.sensors || []).map((sensor) => ({ ...sensor, kind: sensor.offset !== null ? 0 : sensor.slot === "flow" ? 1 : 3 }));
  const rest = (readings().units.get(unit.id) || []).filter(({ read }) => !known.some((sensor) => sensor.read === read) && !unit.fans.some((fan) => read.startsWith(fan.read + "/")));
  return [...known, ...rest].map((sensor) => ({ ...sensor, ...readingOf(unit.id + sensor.read) }));
}

function readingOf(id) {
  return { key: id, text: reading(id), points: () => S.past.map((moment) => [moment.time, moment.host[readings().places.get(id)]]) };
}

function setValue(unit, name, value, text) {
  return change(on(unit, { do: "set", name, value }), text);
}

function flowChoice(flow, last) {
  const matches = (pick) => {
    const sensor = flow.sensors[pick.sensor];
    return sensor && sensor.pulses[pick.coolant][sensor.minds_fittings ? pick.fittings : 0] === flow.pulses;
  };
  if (last && matches(last)) {
    return last;
  }
  const { coolant: liquid, fittings: size } = last || { coolant: 1, fittings: 0 };
  for (const coolant of [liquid, 1 - liquid]) {
    for (const fittings of [size, 1 - size]) {
      for (let sensor = 0; sensor < flow.sensors.length; sensor += 1) {
        if (matches({ sensor, coolant, fittings })) {
          return { sensor, coolant, fittings };
        }
      }
    }
  }
  return { sensor: flow.sensors.length, coolant: liquid, fittings: size };
}

function flowPart(unit, sensor) {
  const flow = unit.id ? unit.flow : S.topics.sensors.flow;
  const { key, name } = sensor;
  const pick = S.flowPick && S.flowPick.key === key && S.flowPick.own ? { ...S.flowPick, sensor: flow.sensors.length } : flowChoice(flow, S.flowPick && S.flowPick.key === key ? S.flowPick : null);
  const known = flow.sensors[pick.sensor];
  const choose = (more, text) => {
    const next = { ...pick, ...more };
    const type = flow.sensors[next.sensor];
    S.flowPick = { ...next, key, own: !type };
    return type ? setValue(unit, "flow.pulses-per-litre", type.pulses[next.coolant][type.minds_fittings ? next.fittings : 0], name + ": " + text) : null;
  };
  const types = [...flow.sensors.map((type, at) => [at, type.name]), [flow.sensors.length, tr("User defined")]];
  const choice = (label, part, options, long) => choiceLine({ key: key + "/" + part, label, options, value: pick[part], long, send: (id) => choose({ [part]: Number(id) }, label) });
  return [
    choice(tr("Sensor type"), "sensor", types, true),
    known
      ? [
          choice(tr("Coolant"), "coolant", [[0, "DP Ultra"], [1, tr("Water")]]),
          known.minds_fittings ? choice(tr("Fittings"), "fittings", [[0, tr("Inner diameter over 7 mm")], [1, tr("Inner diameter of 7 mm or less")]], true) : null,
        ]
      : numberLine({ key: key + "/pulses", label: tr("Impulses per liter"), value: flow.pulses, low: 10, high: 1000, send: (raw) => setValue(unit, "flow.pulses-per-litre", raw, name + ": " + tr("Impulses per liter")) }),
    numberLine({ key: key + "/correction", label: tr("Correction"), value: flow.correction, scale: 100, decimals: 2, unit: "%", step: 50, low: -1000, high: 1000, plus: true, send: (raw) => setValue(unit, "flow.correction", raw, name + ": " + tr("Correction")) }),
  ];
}

function softwarePart(sensor) {
  const all = S.topics.sources ? S.topics.sources.sources : [];
  const values = (S.topics.live && S.topics.live.host) || [];
  const options = [["", trc("data source", "None")]];
  all.forEach((source, at) => {
    if (source.offered) {
      options.push([source.id, valued(values[at]) ? source.title + " (" + values[at] + ")" : source.title]);
    }
  });
  if (sensor.host_id && !options.some(([id]) => id === sensor.host_id)) {
    options.push([sensor.host_id, sensor.host_name || sensor.host_id]);
  }
  const scale = (label, more) => {
    const now = S.topics.sensors.sensors.find((one) => one.slot === sensor.slot) || sensor;
    return change({ do: "software-scale", sensor: sensor.number, scale: now.scale, offset: now.shift, ...more }, sensor.name + ": " + label);
  };
  const far = { scale: 1000, low: -1000000000, high: 1000000000 };
  return [
    choiceLine({ key: sensor.key + "/host_id", label: tr("Data source"), options, value: sensor.host_id, long: true, send: (source) => change({ do: "software-source", sensor: sensor.number, source: source || null }, sensor.name + ": " + tr("Data source")) }),
    sensor.host_id
      ? [
          numberLine({
            ...far,
            key: sensor.key + "/scale",
            label: tr("Multiplier"),
            hint: tr("The OCTO gets the value times the multiplier, plus the offset. It keeps two decimals of a temperature or percentage, one of a flow and none of other values."),
            value: Math.round(sensor.scale * 1000),
            decimals: 3,
            step: 100,
            send: (raw) => scale(tr("Multiplier"), { scale: raw / 1000 }),
          }),
          numberLine({ ...far, key: sensor.key + "/shift", label: tr("Offset"), value: Math.round(sensor.shift * 1000), decimals: 3, step: 500, plus: true, send: (raw) => scale(tr("Offset"), { offset: raw / 1000 }) }),
        ]
      : null,
  ];
}

function sensorPart(unit, sensor) {
  const { key, name, kind, slot, text } = sensor;
  const [, figure, sign] = /^(-?[\d.]+)\s*(.*)$/.exec(text) || [];
  const settings = {
    0: () =>
      numberLine({
        key: key + "/offset",
        label: tr("Offset"),
        value: sensor.offset,
        scale: 100,
        decimals: 2,
        unit: "K",
        step: 10,
        low: -1500,
        high: 1500,
        plus: true,
        send: (raw) => setValue(unit, slot + ".offset", raw, name + ": " + tr("Offset")),
      }),
    1: () => flowPart(unit, sensor),
    2: () => softwarePart(sensor),
  }[kind];
  return h(
    "div",
    { class: "more", key: "more " + key },
    figure ? chart(tr("Last Ten Minutes"), sensor.points(), 84, { unit: sign, decimals: (figure.split(".")[1] || "").length }) : null,
    settings || (slot && unit.names)
      ? h("div", { class: "lns" }, settings ? settings() : null, unit.names && slot ? nameLine(name, 23, (typed) => change(on(unit, { do: "name", slot, name: typed }), tr("Name") + ": " + typed)) : null)
      : null,
  );
}

function sensorRow(unit, sensor) {
  const { key, name, text } = sensor;
  const open = S.part === key;
  const toggle = () => {
    pay();
    go("sensors", open ? "" : key);
    S.shown = open ? "" : ".more";
  };
  const row = h(
    "button",
    { class: open ? "sr open" : "sr", type: "button", key, "aria-expanded": String(open), onclick: toggle },
    h("span", { class: "n" }, name, sensor.host_name ? h("span", { class: "dim" }, sensor.host_name) : null),
    h("span", { class: "v" }, text || tr("No value")),
  );
  return open ? [row, sensorPart(unit, sensor)] : [row];
}

function sensorsPage() {
  const all = units();
  const parts = all.map((unit) => {
    const sensors = sensorsOf(unit);
    const [full, empty] = [sensors.filter(({ text, host_id, key }) => text || host_id || key === S.part), sensors.filter(({ text, host_id, key }) => !text && !host_id && key !== S.part)];
    return h(
      "section",
      { key: "unit " + unit.id, "data-unit": unit.id || "octo" },
      h("div", { class: "ph" }, h("span", { class: "n" }, unit.title)),
      note(unit.problem),
      note(unit.trouble),
      h(
        "div",
        { class: "rows" },
        full.map((sensor) => sensorRow(unit, sensor)),
        // i18n: a heading that opens the list of the sensors that have no value now
        empty.length ? fold("empty " + unit.id, tr("Sensors Without a Value"), () => h("div", { class: "rows" }, empty.map((sensor) => sensorRow(unit, sensor)))) : null,
      ),
    );
  });
  const groups = new Map();
  for (const source of S.topics.sources ? S.topics.sources.sources : []) {
    if (!source.group || source.id.startsWith("input/") || all.some((unit) => unit.id && source.id.startsWith(unit.id))) {
      continue;
    }
    groups.set(source.group, [...(groups.get(source.group) || []), source]);
  }
  const unread = (S.topics.devices && S.topics.devices.unread) || [];
  return [
    all.length ? null : note(tr("No Aqua Computer device is connected.")),
    parts,
    groups.size
      ? h(
          "section",
          { key: "computer" },
          [...groups].map(([group, sources]) => fold("group " + group, group, () => h("div", { class: "rows" }, sources.map((source) => sensorRow(null, { name: source.name, ...readingOf(source.id) }))))),
        )
      : null,
    unread.length
      ? h(
          "section",
          { key: "unread" },
          // i18n: on the web page, a heading that opens the list of connected devices it cannot show, each with the reason
          fold("unread", tr("Devices Without Readings"), () => unread.map(({ name, why }) => note(name + ": " + why))),
        )
      : null,
  ];
}

function moreButton(id, name) {
  const open = S.folds.has(id);
  const toggle = () => {
    if (!S.folds.delete(id)) {
      S.folds.add(id);
      S.shown = ".pair + .more";
    }
    refresh();
  };
  return h("button", { class: open ? "ed open" : "ed", type: "button", "aria-expanded": String(open), "aria-label": name + ": " + tr("Settings"), onclick: toggle }, icon("chevron-right"));
}

function profilesPage() {
  const topic = octoHas("profiles");
  const active = got("profile", topic.active);
  const trim = octoHas("overrides");
  const save = (number) => [
    // i18n: beside the button that saves a device profile; Quieter and Cooler are the ends of the slider for all fans
    trim && trim.trim.offset ? note(tr("Quieter and Cooler are not saved.")) : null,
    button(tr("Save Device Settings Into This Profile"), () => change({ do: "save-profile", profile: number }, tr("Saved"))),
  ];
  return h(
    "section",
    { key: "profiles" },
    topic.replaced
      ? h(
          "div",
          { class: "ask", role: "status", key: "replaced" },
          // i18n: above the device profiles after a switch, beside the button Undo; {} is the number of a profile
          h("div", { class: "words" }, h("p", null, trf("The switch replaced settings that were not saved in profile {}.", topic.replaced))),
          h("button", { type: "button", onclick: () => change({ do: "restore-replaced" }, tr("Undo")) }, tr("Undo")),
        )
      : null,
    h(
      "div",
      { class: "rows" },
      topic.profiles.map((profile, index) => {
        const number = index + 1;
        const chosen = active === number;
        const open = S.folds.has("profile " + number);
        const differs = topic.modified && chosen;
        return [
          h(
            "div",
            { class: "pair", key: "pair " + number },
            h("button", { class: chosen ? "sr now" : "sr", type: "button", "aria-pressed": String(chosen), onclick: () => change({ do: "switch-profile", profile: number }, profile.name, { profile: number }) }, h("span", { class: "n" }, profile.name)),
            moreButton("profile " + number, profile.name),
          ),
          open || differs
            ? h(
                "div",
                { class: "more", key: "more " + number },
                differs
                  ? note(
                      trf(
                        "The device's settings differ from profile {}. Save them into a profile or they are lost at the next switch.",
                        number,
                      ),
                    )
                  : null,
                differs || !chosen ? save(number) : null,
                open ? h("div", { class: "lns" }, nameLine(profile.own_name || profile.name, 40, (name) => change({ do: "rename-profile", profile: number, name }, tr("Name") + ": " + name))) : null,
              )
            : null,
        ];
      }),
    ),
  );
}

function switchGlobal(number) {
  const profile = S.topics.global.profiles[number - 1];
  return change({ do: "switch-global", profile: number }, profile.name, { global: number, ...(profile.device_profile ? { profile: profile.device_profile } : {}) });
}

function globalPart(profile, number) {
  const edit = (more, text) => change({ do: "edit-global", profile: number, ...more }, profile.name + ": " + text);
  const own = octoHas("profiles");
  const colour = got("colour " + number, profile.colour);
  const paint = (value) => offer("colour " + number, value, () => edit({ colour: parseInt(value.slice(1), 16) }, tr("Colour")));
  const loads = got("loads " + number, profile.device_profile);
  return h(
    "div",
    { class: "more", key: "more " + number },
    h(
      "div",
      { class: "lns" },
      nameLine(profile.name, 40, (name) => edit({ name }, name)),
      line(
        tr("Colour"),
        h(
          "span",
          { class: "sw" },
          COLOURS.map((each) => h("button", { type: "button", class: colour === each ? "on" : "", "aria-label": tr("Colour") + " " + each, "aria-pressed": String(colour === each), onclick: () => paint(each) }, h("i", { style: `background:${each}` }))),
          h("input", {
            type: "color",
            // i18n: read out by a screen reader for the field that chooses any colour, beside four suggested ones
            "aria-label": tr("Another colour"),
            value: colour,
            onchange: (event) => {
              event.currentTarget.typed = false;
              paint(event.currentTarget.value);
            },
          }),
        ),
      ),
    ),
    own
      ? h(
          "div",
          null,
          // i18n: label; the device profile that a global profile loads when it becomes active follows
          h("div", { class: "cap" }, tr("Device profile it loads")),
          picks(
            tr("Device profile it loads"),
            [tr("None"), ...own.profiles.map(({ name }) => name)].map((name, loaded) => ({ id: loaded, name, on: loads === loaded, choose: () => offer("loads " + number, loaded, () => edit({ "device-profile": loaded }, name)) })),
          ),
        )
      : null,
    // i18n: what a global profile does when it becomes active; {0} is the number of a device profile, {1} a device such as QUADRO 1a2b3c
    profile.quadros.map((quadro) => note(trf("Loads profile {0} of {1}", quadro.profile, quadro.name))),
  );
}

function globalPage() {
  const topic = S.topics.global;
  const active = topic ? got("global", topic.active) : 0;
  return [
    topic
      ? h(
          "section",
          { key: "global" },
          topic.running ? null : note(tr("The global profiles are switched off.")),
          topic.automatic ? note(tr("The rules choose the profile while they switch profiles.")) : null,
          h(
            "div",
            { class: "rows" },
            topic.profiles.map((profile, index) => {
              const number = index + 1;
              return [
                h(
                  "div",
                  { class: "pair", key: "pair " + number },
                  h(
                    "button",
                    { class: active === number ? "sr now" : "sr", type: "button", disabled: !topic.running, "aria-pressed": String(active === number), onclick: () => switchGlobal(number) },
                    drawing(profile.icon) || icon("layers"),
                    h("span", { class: "n" }, profile.name),
                  ),
                  moreButton("global " + number, profile.name),
                ),
                S.folds.has("global " + number) ? globalPart(profile, number) : null,
              ];
            }),
          ),
        )
      : null,
    inputsPart(),
  ];
}

function inputsPart() {
  const inputs = S.topics.inputs || [];
  const values = (S.topics.live && S.topics.live.inputs) || [];
  if (!inputs.length) {
    return null;
  }
  return h(
    "section",
    { key: "inputs" },
    h("div", { class: "ph" }, h("span", { class: "n" }, tr("Input Values"))),
    h(
      "div",
      { class: "rows" },
      inputs.map((input, at) => {
        const key = "input " + input.id;
        const { minimum: low, maximum: high } = input;
        const value = pulledTo(key, values[at] ?? null);
        const written = (number) => (number === null ? tr("No value") : (number.toFixed(input.decimals) + " " + input.unit).trim());
        const send = (next) => change({ do: "input", id: input.id, value: next }, input.name + ": " + written(next), { [key]: next });
        const spec = { key, value: value ?? low, low, high, step: 10 ** -input.decimals, send };
        const slides = input.controls.some(({ kind }) => ["slider", "dial", "number"].includes(kind));
        const presses = input.controls.filter(({ kind }) => ["button", "action"].includes(kind));
        const part = value === null ? 0 : clamp(((value - low) / (high - low || 1)) * 100, 0, 100);
        return [
          h(
            "div",
            { class: slides ? "row pulls" : "row", key, onpointerdown: slides ? (event) => pull(event, spec) : null },
            h(
              "div",
              { class: "in wordy", ...(slides ? slider({ ...spec, label: input.name, text: written(value) }) : {}) },
              slides ? [h("i", { class: "fl", style: `width:${part}%` }), h("i", { class: "gr", style: `left:${clamp(part, 0.8, 99.2)}%` })] : null,
              h("span", { class: "n" }, input.name),
              h("span", { class: "p" }, written(value)),
            ),
          ),
          presses.length
            ? h(
                "div",
                { class: "seg pick", key: key + " buttons" },
                presses.map((control) =>
                  h(
                    "button",
                    {
                      type: "button",
                      key: control.id,
                      onclick: () => {
                        forget(key);
                        S.wanted.delete(key);
                        change({ do: "press", input: input.id, control: control.id }, control.name);
                      },
                    },
                    drawing(control.icon),
                    control.name,
                  ),
                ),
              )
            : null,
        ];
      }),
    ),
  );
}

function pages() {
  const topic = S.topics.global;
  const active = topic && topic.profiles[got("global", topic.active) - 1];
  const fans = everyFan().length > 0;
  return [
    ["sensors", tr("Sensors"), icon("gauge"), true],
    ["fans", tr("Fans"), icon("fan"), fans],
    ["profiles", tr("Profiles"), icon("layers"), octoHas("profiles")],
    ["global", tr("Global Profiles"), (!wide.matches && active && drawing(active.icon)) || icon("layers"), (topic && topic.profiles.length) || (S.topics.inputs || []).length],
  ].filter(([, , , here]) => here);
}

function heatOf(unit) {
  const sensor = sensorsOf(unit).find(({ text }) => degrees(text) !== null);
  return sensor ? degrees(sensor.text).toFixed(1) + " °C" : "";
}

function fansPage(chosen) {
  return units()
    .filter((unit) => unit.fans.length || unit.problem)
    .map((unit) => {
      const visit = () => {
        go("sensors", "");
        S.shown = `[data-unit="${CSS.escape(unit.id || "octo")}"]`;
        S.shownTop = true;
      };
      return h(
        "section",
        { key: "unit " + unit.id },
        h("button", { class: "ph", type: "button", "aria-label": unit.title + ": " + tr("Sensors"), onclick: visit }, h("span", { class: "n" }, unit.title), icon("chevron-right"), h("span", { class: "t" }, heatOf(unit))),
        note(unit.problem),
        note(unit.trouble),
        h(
          "div",
          { class: "rows" },
          unit.id ? null : trimRow(),
          fansOf(unit).map((at) => [fanRow(at, chosen === at.key), !wide.matches && chosen === at.key ? h("div", { class: "more", key: "more " + at.key }, fanPart(at, 0)) : null]),
        ),
      );
    });
}

function stripParts() {
  const { service } = S.topics;
  const raised = alarms();
  const visit = () => {
    const at = everyFan().find(({ unit, fan }) => !unit.id && raised.includes(fan.name));
    go(at ? "fans" : "sensors", at ? at.key : "");
    S.shown = at ? `[data-fan="${CSS.escape(at.key)}"]` : "";
  };
  // i18n: on the web page while the device reports alarms; {0} are the names of fans and sensors
  const alarm = trf("Alarm: {0}", raised.join(", "));
  return [
    raised.length ? h("div", { role: "alert", key: "alarm" }, h("button", { class: "strip alarm", type: "button", onclick: visit }, icon("warning"), alarm)) : null,
    S.online === false ? h("div", { class: "strip", role: "status", key: "lost" }, icon("warning"), tr("No connection to the Coldplate service.")) : null,
    service && service.maintenance ? h("div", { class: "strip", role: "status", key: "maintenance" }, tr("Coldplate is in maintenance mode.")) : null,
  ];
}

function questionPart() {
  const [asked] = S.questions;
  const { notice, profiles } = S.topics;
  if (asked) {
    const answer = (yes) => () => performance.now() - asked.since > FIRST_LOOK && reply(yes);
    return h(
      "div",
      { class: "ask", role: "alertdialog", "aria-label": asked.lines[0], key: "ask" },
      h("div", { class: "words" }, asked.lines.map((each) => h("p", null, each))),
      h("button", { type: "button", onclick: answer(true) }, asked.yes),
      h("button", { type: "button", id: "keep", class: "go", onclick: answer(false) }, asked.no),
    );
  }
  if (!notice || !profiles || S.online === false) {
    return null;
  }
  const { name } = profiles.profiles[notice.profile - 1] || { name: trf("Profile {0}", notice.profile) };
  return h(
    "div",
    { class: "ask", role: "status", key: "notice" },
    h("div", { class: "words" }, h("p", null, notice.text)),
    // i18n: a button: loads the device profile {0} again after another program changed the device's settings; “Put Settings Back” writes the ones from before
    h("button", { type: "button", onclick: () => change({ do: "put-back" }, name) }, notice.last ? tr("Put Settings Back") : trf("Put {0} Back", name)),
    // i18n: a button: the device keeps the settings that another program changed
    h("button", { type: "button", onclick: () => change({ do: "keep-settings" }, tr("Keep Changes")) }, tr("Keep Changes")),
  );
}

function view() {
  const all = pages();
  const loading = !S.topics.live;
  const tab = (all.find(([name]) => name === S.tab) || all.find(([name]) => name === "fans") || all[0])[0];
  const flag = S.problem || (S.saving ? tr("Saving…") : "");
  const tabs = all.map(([name, title, look]) => h("button", { type: "button", key: name, class: tab === name ? "on" : "", "aria-current": tab === name ? "page" : null, onclick: () => go(name, "") }, look, h("span", null, title)));
  const last = S.undo[S.undo.length - 1];
  // i18n: the full name of the button Undo; {0} is the change it takes back
  const back = last && last.text ? trf("Undo: {0}", last.text) : tr("Undo");
  // i18n: a button that takes the last change back
  const undoes = h("button", { class: "undo", type: "button", key: "undo", disabled: !last || S.online === false, "aria-label": back, title: back, onclick: undo }, drawing(UNDO), h("span", null, tr("Undo")));
  const chosen = tab === "fans" ? S.part : "";
  const page = () => (loading ? h("section", null, h("div", { class: "ph" }), h("div", { class: "rows" }, Array.from({ length: 8 }, () => h("div", { class: "row" })))) : { fans: () => fansPage(chosen), sensors: sensorsPage, profiles: profilesPage, global: globalPage }[tab]());
  const flagged = h("p", { class: S.problem ? "flag problem" : "flag", key: "flag", hidden: !flag, role: S.problem ? "alert" : "status" }, flag);
  const said = h("div", { class: "live", role: "status", "aria-live": "polite", key: "said" }, S.problem ? "" : S.said);
  // i18n: read out by a screen reader for the row of buttons that choose a page
  const nav = { "aria-label": tr("Pages") };
  if (!wide.matches) {
    return [
      h("main", { class: "list scroll", key: "page " + tab, "data-scroll": tab }, page()),
      h("div", { class: "foot", key: "foot" }, flagged, stripParts(), questionPart(), S.questions.length ? null : h("div", { class: "bar", key: "bar" }, h("nav", { class: "seg nav", ...nav }, loading ? null : tabs), undoes)),
      said,
    ];
  }
  const topic = S.topics.global;
  const active = topic ? got("global", topic.active) : 0;
  const globals =
    topic && topic.running && tab !== "global"
      ? topic.profiles.map((profile, index) =>
          h("button", { type: "button", key: "global " + index, class: active === index + 1 ? "sub on" : "sub", "aria-pressed": String(active === index + 1), onclick: () => switchGlobal(index + 1) }, drawing(profile.icon) || icon("layers"), h("span", null, profile.name)),
        )
      : null;
  const every = everyFan();
  const at = every.find(({ key }) => key === chosen) || every[0];
  const many = units().filter((unit) => unit.fans.length).length > 1;
  const body =
    tab === "fans" && !loading && at
      ? h(
          "div",
          { class: many ? "main split" : "main halves", key: "page fans" },
          h("main", { class: "scroll", "data-scroll": tab }, h("div", { class: "list" }, fansPage(at.key))),
          h("section", { class: "det scroll", key: "det " + at.key, "aria-label": fullName(at) }, h("h2", null, fullName(at)), h("div", { class: "more" }, fanPart(at, 1))),
        )
      : h("div", { class: tab === "sensors" && units().length > 1 ? "main grid" : "main one", key: "page " + tab }, h("main", { class: "scroll", "data-scroll": tab }, h("div", { class: "list" }, page())));
  return [
    h("nav", { class: "side", key: "side", ...nav }, loading ? null : [tabs, globals], undoes),
    h("div", { class: "col", key: "col" }, body, h("div", { class: "foot", key: "foot" }, flagged, stripParts(), questionPart())),
    said,
  ];
}

function reveal(selector, top) {
  const found = [...$("app").querySelectorAll(selector)];
  const target = found.find((each) => each.closest(".list")) || found[0];
  const list = target && target.closest(".scroll");
  if (!list) {
    return;
  }
  const [box, frame] = [target.getBoundingClientRect(), list.getBoundingClientRect()];
  if (top) {
    list.scrollTop += box.top - frame.top - 8;
  } else if (box.bottom > frame.bottom - 6) {
    list.scrollTop += Math.min(box.bottom - frame.bottom + 8, box.top - frame.top - 54);
  } else if (box.top < frame.top) {
    list.scrollTop += box.top - frame.top - 8;
  }
}

function draw() {
  if ($("app").hidden) {
    return;
  }
  const app = $("app");
  app.className = [wide.matches ? "wide" : "narrow", S.online === false ? "gone" : "", S.topics.live ? "" : "load"].filter(Boolean).join(" ");
  const before = new Set([...app.querySelectorAll("[data-scroll]")].map((list) => list.dataset.scroll));
  fit(app, view());
  for (const list of app.querySelectorAll("[data-scroll]")) {
    if (!before.has(list.dataset.scroll)) {
      list.scrollTop = S.scrolled[list.dataset.scroll] || 0;
    }
    list.onscroll = () => {
      S.scrolled[list.dataset.scroll] = list.scrollTop;
    };
  }
  const more = app.querySelector(".more");
  if (more && more.clientWidth && !S.drag && Math.abs(more.clientWidth - S.width) >= 1) {
    S.width = more.clientWidth;
    fit(app, view());
  }
  if (S.shown) {
    reveal(S.shown, S.shownTop);
    S.shown = "";
    S.shownTop = false;
  }
  if (S.focus) {
    const target = typeof S.focus === "string" ? app.querySelector(S.focus) : S.focus;
    S.focus = null;
    if (target && target.isConnected) {
      target.focus({ preventScroll: true });
    }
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

function show(tab, part) {
  if (tab !== S.tab || part !== S.part) {
    pay();
    Object.assign(S, { choosing: null, point: null, auto: null, tip: "" });
    if (tab === "fans" && !wide.matches) {
      S.folds.delete("setup");
    }
  }
  S.tab = tab;
  S.part = part;
  refresh();
}

function route() {
  const password = carried();
  if (password) {
    S.listening += 1;
    enter(password);
    return;
  }
  const [tab, ...part] = decodeURIComponent(location.hash.slice(2)).split("/");
  const known = ["sensors", "fans", "profiles", "global"].includes(tab);
  show(known ? tab : "fans", known ? part.join("/") : "");
}

function go(tab, part) {
  if (tab === S.tab && part === S.part) {
    return;
  }
  const next = "#/" + tab + (part ? "/" + encodeURI(part) : "");
  const opened = history.state && history.state.opened;
  if (tab === S.tab && opened && !part) {
    show(tab, part);
    history.back();
    return;
  }
  if (tab !== S.tab || (part && !S.part && !wide.matches)) {
    history.pushState({ opened: tab === S.tab }, "", next);
  } else {
    history.replaceState(history.state, "", next);
  }
  show(tab, part);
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
  while (S.questions.length) {
    reply(false);
  }
  S.listening += 1;
  S.password = "";
  S.topics = {};
  S.past = [];
  S.undo = [];
  S.wanted.clear();
  S.drag = null;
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

function endPull(event) {
  const drag = S.drag;
  if (!drag || drag.pointer !== event.pointerId) {
    return;
  }
  S.drag = null;
  if (event.type === "pointerup" && S.online !== false) {
    if (drag.moved) {
      S.pulled = true;
      setTimeout(() => {
        S.pulled = false;
      }, 50);
      drag.drop();
    } else if (drag.tap) {
      drag.tap();
    }
  }
  refresh();
}

function begin() {
  document.documentElement.lang = START.language.replace("_", "-") || "en";
  $("gate").addEventListener("submit", (event) => {
    event.preventDefault();
    const typed = tidy($("gate-password").value);
    if (typed) {
      enter(typed, true);
    }
  });
  document.addEventListener(
    "pointerdown",
    (event) => {
      S.pulled = false;
      const [asked] = S.questions;
      if (asked && !event.target.closest(".ask") && performance.now() - asked.since > FIRST_LOOK) {
        reply(false);
      }
    },
    true,
  );
  document.addEventListener(
    "click",
    (event) => {
      if (S.pulled) {
        S.pulled = false;
        event.stopPropagation();
        event.preventDefault();
      } else if (S.tip && !event.target.closest(".tip")) {
        S.tip = "";
        refresh();
      }
    },
    true,
  );
  document.addEventListener("pointermove", (event) => S.drag && S.drag.pointer === event.pointerId && S.drag.move(event));
  document.addEventListener("pointerup", endPull);
  document.addEventListener("pointercancel", endPull);
  document.addEventListener("touchstart", (event) => event.target.closest(".dot") && event.preventDefault(), { passive: false });
  document.addEventListener("touchmove", (event) => S.drag && S.drag.moved && event.cancelable && event.preventDefault(), { passive: false });
  document.addEventListener("input", (event) => {
    event.target.typed = event.target.tagName === "INPUT";
  });
  document.addEventListener("focusout", (event) => {
    if (event.target !== document.activeElement) {
      event.target.typed = false;
      refresh();
    }
  });
  document.addEventListener("keydown", (event) => {
    const field = event.target.closest("input[type=text], input:not([type])");
    if (field && event.key === "Enter" && $("app").contains(field)) {
      field.blur();
    } else if (event.key === "Escape") {
      if (S.questions.length) {
        reply(false);
      } else if (field) {
        field.typed = false;
        refresh();
      } else if (S.tip) {
        S.tip = "";
        refresh();
      } else if (S.drag) {
        S.pulled = S.drag.moved;
        S.drag = null;
        refresh();
      } else if (S.part && !wide.matches) {
        go(S.tab, "");
      }
    } else if (event.key === "z" && (event.ctrlKey || event.metaKey) && !field) {
      event.preventDefault();
      undo();
    }
  });
  window.addEventListener("resize", refresh);
  wide.addEventListener("change", refresh);
  document.addEventListener("visibilitychange", () => {
    if (document.hidden) {
      pay();
      leave();
    } else {
      refresh();
      hurry();
    }
  });
  window.addEventListener("online", hurry);
  window.addEventListener("pageshow", hurry);
  window.addEventListener("popstate", route);
  const password = carried() || kept(KEPT);
  route();
  if (password) {
    enter(password);
  } else {
    showGate("");
  }
}

begin();
