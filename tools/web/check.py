import argparse
import json
import sys
import tempfile
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import bench
import browser
import serve

SMALL = """(() => { const e = [...document.querySelectorAll("button, select, input, .row")];
    return e.filter((one) => { const b = (one.closest(".num label") || one).getBoundingClientRect();
        const least = one.closest(".tip") ? 33.5 : one.matches(".row > .back, .sub, .sw button") ? 25.5 : 43.5;
        return b.width && !one.disabled && getComputedStyle(one).visibility !== "hidden" && (b.width < Math.min(least, 35.5) || b.height < least); })
        .map((one) => `${one.className || one.tagName} ${one.textContent.slice(0, 20)} ${Math.round(one.getBoundingClientRect().width)}x${Math.round(one.getBoundingClientRect().height)}`); })()"""
NAMELESS = """[...document.querySelectorAll("button, select, input, [role=slider], [role=button]")].filter((e) => e.getBoundingClientRect().width
    && !(e.getAttribute("aria-label") || e.textContent.trim() || (e.labels && e.labels.length)))
    .map((e) => e.outerHTML.slice(0, 90))"""
WIDER = """[...document.querySelectorAll("#app *")].filter((e) => { const b = e.getBoundingClientRect();
    return b.width && getComputedStyle(e).visibility !== "hidden" && b.right > innerWidth + 1; }).map((e) => e.className || e.tagName).slice(0, 3)"""
OCTO = "S.topics.fans.fans"


class Visit:
    def __init__(self, chrome, live, size):
        self.live, self.size, self.found = live, size, []
        self.page = chrome.page(size)
        self.open()

    def open(self, password=None):
        self.page.open("about:blank")
        self.page.open(f"http://127.0.0.1:{self.live.port}/#{self.live.code if password is None else password}")

    def ready(self, count=None):
        same = f" && units().length === {count}" if count is not None else ""
        self.page.until("typeof S === 'object' && S.online && S.topics.live && S.topics.devices && S.topics.devices.devices.every((one) => one.ready)"
                        f" && !S.due && !document.querySelector('.load'){same}")

    def say(self, name, good, detail=""):
        self.found.append((bool(good), f"{self.size}: {name}", "" if good else str(detail)))

    def topic(self, path):
        return self.page.js(f"S.topics.{path}")

    def becomes(self, name, code, timeout=8):
        start = time.monotonic()
        try:
            self.page.until(f"!S.due && !!({code})", timeout)
            self.say(name, True)
        except TimeoutError:
            self.say(name, False, f"never: {code}")
        return time.monotonic() - start

    def still(self, name, path, act):
        before = self.topic(path)
        act()
        time.sleep(0.7)
        after = self.topic(path)
        self.say(name, before == after, f"{before} became {after}")

    def back(self, code):
        self.becomes("Undo wakes up", "!document.querySelector('.undo').disabled")
        self.page.tap(".undo")
        self.becomes("one tap on Undo takes it back", code)

    def agree(self, name, path):
        before = self.topic(path)
        self.page.until("document.querySelector('.ask #keep') && S.questions.length")
        time.sleep(0.6)
        self.say(name, self.topic(path) == before and self.page.js("document.querySelector('.ask p').textContent"))
        self.page.tap(".ask .words + button")

    def fits(self, places):
        for place in places:
            self.view(place)
            for what, code in (("everything is big enough for a thumb", SMALL), ("every control has a name", NAMELESS),
                               ("nothing is wider than the screen", WIDER)):
                wrong = self.page.js(code)
                self.say(f"{place}: {what}", not wrong, wrong)

    def view(self, place):
        self.page.js(f"location.hash = {place!r}")
        time.sleep(0.4)

    def fan(self, key):
        return f'.row:has([data-fan="{key}"])'

    def spot(self, selector, part=0.5):
        x, y, width, height = self.page.box(selector)
        return x + width * part, y + height / 2

    def pull(self, selector, by):
        width = self.page.box(selector)[2]
        far = abs(by) * width
        steps = max(2, min(8, int(far / 14)))
        x, y = self.spot(selector, 0.5 - by / 2)
        self.page.drag((x, y), (x + by * width * steps / (steps - 1), y), steps)

    def lift(self, up, across=0):
        x, y = self.spot("[data-dot]")
        self.page.drag((x, y), (x + across, y - up))

    def step(self, label, times=1, less=False):
        button = f'.num:has(input[aria-label="{label}"]) button:nth-of-type({1 if less else 2})'
        self.there(button)
        for _ in range(times):
            self.page.tap(button)

    def there(self, selector):
        self.page.until(f"document.querySelector({json.dumps(selector)})")

    def type(self, selector, text):
        self.there(selector)
        self.page.js(f"(() => {{ const e = document.querySelector({json.dumps(selector)}); e.focus(); e.select(); }})()")
        self.page.call("Input.insertText", {"text": text})
        self.page.key("Enter")

    def press(self, text):
        self.page.js(f"""(() => {{ const e = [...document.querySelectorAll("#app button")].find((one) => one.textContent.trim() === {json.dumps(text)});
            e.scrollIntoView({{ block: "center" }}); e.click(); }})()""")


def signing(visit):
    page = visit.page
    visit.ready()
    visit.say("the password is not left in the address", visit.live.code not in page.js("location.href"))
    page.js("localStorage.clear()")
    visit.open("")
    visit.becomes("without a password the page asks for one", "!$('gate').hidden && $('app').hidden")
    page.js("$('gate-password').value = 'AAAA-BBBB'; $('gate-button').click()")
    visit.becomes("a wrong password is refused with a reason", "$('gate-problem').textContent && !$('gate').hidden")
    page.js(f"$('gate-password').value = {visit.live.code.lower().replace('-', ' ')!r}; $('gate-button').click()")
    visit.becomes("small letters and spaces are taken", "S.online && !$('app').hidden")


def everyday(visit):
    page = visit.page
    visit.ready()
    before = visit.topic("fans.fans[3].power")
    visit.pull(visit.fan("octo/4"), 0.3)
    visit.becomes("one drag on a row sets a fan's power", f"{OCTO}[3].power > {before + 2000}")
    set_to = visit.topic("fans.fans[3].power")
    visit.becomes("the row shows what the device was told",
                  f"document.querySelector('[data-fan=\"octo/4\"] .p').textContent === '{set_to // 100} %'")
    visit.back(f"{OCTO}[3].power === {before}")
    visit.pull(visit.fan("octo/1"), 0.25)
    visit.becomes("one drag holds a fan on a curve", f"{OCTO}[0].mode === 0 && {OCTO}[0].back === 2")
    visit.becomes("the device gives it that power", f"S.topics.live.fans[0].output === {OCTO}[0].power")
    page.tap(visit.fan("octo/1") + " > .back")
    visit.becomes("one tap gives it back to its curve", f"{OCTO}[0].mode === 2 && {OCTO}[0].back === null")
    visit.back(f"{OCTO}[0].mode === 0 && {OCTO}[0].back === 2")
    visit.back(f"{OCTO}[0].mode === 2")
    visit.pull(visit.fan("trim"), -0.25)
    visit.becomes("one drag makes all fans quieter", "S.topics.overrides.trim.offset < -15")
    offset = visit.topic("overrides.trim.offset")
    visit.becomes("the OCTO reports the offset", f"S.topics.live.fans[3].output_offset === {offset * 100}")
    visit.say("the pump keeps its power", visit.topic("live.fans[6].output_offset") == 0)
    visit.say("an output that is off stays off", visit.topic("live.fans[7].output") == 0)
    visit.pull(visit.fan("octo/4"), 0.3)
    visit.becomes("a fan pulled while all are quieter gets what its row says",
                  f"{OCTO}[3].power > {before + 1000 - abs(offset) * 100} && S.topics.live.fans[3].output === {OCTO}[3].power"
                  f" && !S.topics.overrides.trim.fans.includes(3)")
    visit.back(f"{OCTO}[3].power === {before}")
    page.tap(visit.fan("trim") + " > .back")
    visit.becomes("one tap ends the offset", "S.topics.overrides.trim.offset === 0 && !document.querySelector('[data-fan=trim] .amt')")
    visit.back(f"S.topics.overrides.trim.offset === {offset}")
    page.tap(visit.fan("trim") + " > .back")
    visit.becomes("and it can be ended again", "S.topics.overrides.trim.offset === 0")
    if not page.js("wide.matches"):
        page.tap(".nav > :last-child")
    page.until("[...document.querySelectorAll('.sub, .sr')].some((one) => one.textContent === 'Gaming')")
    page.js("[...document.querySelectorAll('.sub, .sr')].find((one) => one.textContent === 'Gaming').click()")
    visit.agree("a profile that slows the pump asks first", "global.active")
    visit.becomes("then it switches", "S.topics.global.active === 3 && S.topics.profiles.active === 3")
    time.sleep(2.5)
    page.js("[...document.querySelectorAll('.sub, .sr')].find((one) => one.textContent === 'Desktop').click()")
    visit.becomes("and back", "S.topics.global.active === 2 && S.topics.profiles.active === 2")
    time.sleep(2.5)
    visit.view("#/global")
    start = visit.topic("live.inputs[0]")
    visit.pull(".row", 0.4)
    visit.becomes("one drag sets an input value", f"S.topics.live.inputs[0] > {start + 25}")
    visit.press("Back to start")
    visit.becomes("one tap presses its button", "S.topics.live.inputs[0] === 25")


def touching(visit):
    page = visit.page
    visit.ready()
    visit.view("#/fans/octo/1")
    middle = visit.spot(visit.fan("octo/2"))
    top = page.js("document.querySelector('.list').scrollTop")
    visit.still("scrolling over a row changes nothing", "fans.fans[1]", lambda: page.drag(middle, (middle[0] + 5, middle[1] - 160)))
    visit.say("and scrolls the page", page.js("document.querySelector('.list').scrollTop") > top + 20, top)
    visit.view("#/fans")
    visit.still("a tap on a row does not move it", "fans.fans[3].power", lambda: page.tap(visit.fan("octo/4")))
    visit.becomes("but opens the fan", "S.part === 'octo/4' && document.querySelector('.row.sel + .more .modes')")
    page.js("history.back()")
    visit.becomes("the back button closes it", "S.tab === 'fans' && !S.part && !document.querySelector('.more')")
    page.tap(visit.fan("octo/1"))
    visit.becomes("a tap opens another", "S.part === 'octo/1'")
    page.tap(visit.fan("octo/1"))
    visit.becomes("and closes it", "!S.part && !document.querySelector('.more')")
    page.js("S.folds.add('setup')")
    visit.fits(("#/fans", "#/fans/octo/1", "#/fans/octo/3", "#/fans/octo/5", "#/fans/octo/6", "#/sensors", "#/sensors/octo/sensor1", "#/sensors/octo/soft1",
                "#/sensors/octo/flow", "#/profiles", "#/global"))


def editing(visit):
    page = visit.page
    visit.ready()
    visit.view("#/fans/octo/1")
    before = visit.topic("fans.fans[0].curve")
    curve = f"JSON.stringify({OCTO}[0].curve)"
    was = json.dumps(json.dumps(before, separators=(",", ":")))
    visit.lift(40)
    visit.becomes("one drag bends the curve", f"{curve} !== {was}")
    after = visit.topic("fans.fans[0].curve")
    visit.say("the points beside it come along", sum(a != b for a, b in zip(before, after)) > 2, after)
    visit.say("and it still rises", all(a[1] <= b[1] for a, b in zip(after, after[1:])), after)
    visit.back(f"{curve} === {was}")
    page.tap("[data-dot]")
    visit.becomes("one tap opens a point", "document.querySelector('.point') && S.point")
    visit.lift(30, 60)
    visit.becomes("one drag moves it", f"{curve} !== {was}")
    after = visit.topic("fans.fans[0].curve")
    visit.say("alone, and no further than the next point", sum(a != b for a, b in zip(before, after)) == 1
              and all(a[0] <= b[0] for a, b in zip(after, after[1:])), after)
    visit.back(f"{curve} === {was}")
    visit.step("Power", 2)
    point = page.js("S.point.point")
    visit.becomes("two taps raise it by two percent", f"{OCTO}[0].curve[{point}][1] === {before[point][1] + 200}")
    visit.back(f"{curve} === {was}")
    page.tap(".point .pnav button:last-child")
    visit.becomes("its values close again", "!document.querySelector('.point')")
    if page.touch:
        x, y = visit.spot("[data-dot]")
        visit.still("a tap that slips does not bend the curve", "fans.fans[0].curve", lambda: page.drag((x, y), (x + 3, y - 8)))
        visit.becomes("but opens the point", "document.querySelector('.point')")
        page.tap(".point .pnav button:last-child")
        x, y, width, height = page.box(".curve")
        visit.still("a swipe over the curve changes nothing", "fans.fans[0].curve",
                    lambda: page.drag((x + width * 0.3, y + height * 0.8), (x + width * 0.3, y + height * 0.8 - 100)))
    visit.press("Fan Setup")
    visit.becomes("Fan Setup opens", "document.querySelector('[data-fold]')")
    least = visit.topic("fans.fans[0].min_power")
    visit.step("Minimum power", 3)
    visit.becomes("three taps raise the minimum", f"{OCTO}[0].min_power === {least + 300}")
    visit.back(f"{OCTO}[0].min_power === {least}")
    page.tap('[aria-label="Never go below the minimum"]')
    visit.becomes("one tap turns a switch on", f"{OCTO}[0].hold_min")
    visit.back(f"!{OCTO}[0].hold_min")
    most = visit.topic("fans.fans[0].max_power")
    visit.type('input[aria-label="Maximum power"]', "40.5")
    visit.becomes("half a percent can be typed", f"{OCTO}[0].max_power === 4050")
    visit.still("a minimum above the maximum is not saved", "fans.fans[0].min_power", lambda: visit.type('input[aria-label="Minimum power"]', "50"))
    visit.becomes("and the page names the exact limit", "document.body.textContent.includes('enter a value from 0 % to 40.5 %')")
    visit.back(f"{OCTO}[0].max_power === {most}")
    visit.press("Automatic Setup")
    visit.becomes("Automatic Setup opens", "document.querySelector('.auto')")
    visit.type('.auto input[aria-label="Minimum power"]', "20")
    visit.press("Make the Curve")
    visit.becomes("and makes a curve", f"{OCTO}[0].curve[0][1] === 2000 && !document.querySelector('.auto')")
    visit.back(f"{curve} === {was}")
    visit.view("#/fans/octo/6")
    target = visit.topic("fans.fans[5].target")
    visit.step("Target temperature", 2)
    visit.becomes("two taps raise a target by one degree", f"{OCTO}[5].target === {target + 100}")
    visit.step("Target temperature")
    page.tap(".undo")
    visit.becomes("Undo right after a tap takes that tap back", f"{OCTO}[5].target === {target + 100}")
    visit.type('input[aria-label="Target temperature"]', "nonsense")
    visit.becomes("letters are not taken for a temperature", f"document.querySelector('input[aria-label=\"Target temperature\"]').value === '{(target + 100) / 100:.1f}'")
    visit.still("a temperature above the highest is not saved", "fans.fans[5].target", lambda: visit.type('input[aria-label="Target temperature"]', "350"))
    visit.becomes("and the page names the limits", "document.body.textContent.includes('enter a value from \u221240.0 °C to 120.0 °C')")
    visit.still("Follow changes nothing before a fan is picked", "fans.fans[5].mode", lambda: page.tap(".modes > :nth-child(4)"))
    page.tap(".pick > :nth-child(1)")
    visit.becomes("one more tap picks the fan", f"{OCTO}[5].mode === 3")
    visit.back(f"{OCTO}[5].mode === 1")
    visit.view("#/fans/octo/2")
    output = page.js("Math.round(S.topics.live.fans[1].output / 100)")
    page.tap(".modes > :nth-child(1)")
    visit.becomes("Preset keeps the power it has", f"{OCTO}[1].mode === 0 && Math.abs({OCTO}[1].power - {output * 100}) <= 100")
    visit.say("for good", visit.topic("fans.fans[1].back") is None)
    visit.back(f"{OCTO}[1].mode === 2")
    visit.pull(visit.fan("octo/2"), 0.2)
    visit.becomes("a pulled fan offers its curve", f"{OCTO}[1].back === 2")
    visit.still("Preset changes nothing on a fan that is held", "fans.fans[1]", lambda: page.tap(".modes > :nth-child(1)"))
    visit.back(f"{OCTO}[1].mode === 2")
    visit.view("#/fans/octo/4")
    power = visit.topic("fans.fans[3].power")
    for _ in range(5):
        visit.step("Power")
        time.sleep(0.5)
    visit.becomes("five unhurried taps raise the power by five percent", f"{OCTO}[3].power === {power + 500}")
    page.tap('input[aria-label="Power"]')
    page.call("Input.insertText", {"text": "52"})
    page.key("Enter")
    visit.becomes("a tap into a field and typing replaces its value", f"{OCTO}[3].power === 5200")
    visit.view("#/fans/octo/7")
    page.js("S.folds.add('octo/7/override'); refresh()")
    if not page.js("S.folds.has('setup')"):
        visit.press("Fan Setup")
    visit.step("Output offset", less=True)
    visit.becomes("an override slows a pump without a question", "!S.questions.length && S.topics.overrides.overrides[6].output_offset === -1")
    visit.back("S.topics.overrides.overrides[6].output_offset === 0")
    visit.step("Output offset")
    visit.becomes("and speeds it up", "!S.questions.length && S.topics.live.fans[6].output_offset === 100")
    page.tap(".undo")
    visit.becomes("taking it back ends it", "!S.questions.length && S.topics.overrides.overrides[6].output_offset === 0 && S.topics.live.fans[6].output_offset === 0")
    power = visit.topic("fans.fans[6].power")
    visit.pull(visit.fan("octo/7"), -0.3)
    visit.becomes("one drag slows the pump down", f"!S.questions.length && {OCTO}[6].power < {power}")
    visit.back(f"{OCTO}[6].power === {power}")
    visit.step("Power")
    visit.becomes("one tap speeds it up", f"!S.questions.length && {OCTO}[6].power === {power + 100}")
    visit.view("#/sensors/octo/flow")
    page.js("""(() => { const e = document.querySelector('select[aria-label="Sensor type"]'); e.value = [...e.options].at(-1).value;
        e.dispatchEvent(new Event('change', { bubbles: true })); })()""")
    visit.still("a number just below the lowest is not rounded up to it", "sensors.flow.pulses", lambda: visit.type('input[aria-label="Impulses per liter"]', "9.9"))
    visit.becomes("the impulses keep their limits", "document.body.textContent.includes('enter a value from 10 to 1000')")
    visit.view("#/sensors/octo/soft2")
    page.js("""(() => { const e = document.querySelector('select[aria-label="Data source"]'); e.value = 'demo/cpu'; e.dispatchEvent(new Event('change', { bubbles: true })); })()""")
    visit.becomes("a software sensor takes a reading of the computer", "S.topics.sensors.sensors[6].host_id === 'demo/cpu' && document.querySelector('[aria-label=Multiplier]')")
    visit.becomes("Undo skips no change it cannot take back", "document.querySelector('.undo').disabled")
    page.js("""(() => { const e = document.querySelector('select[aria-label="Data source"]'); e.value = ''; e.dispatchEvent(new Event('change', { bubbles: true })); })()""")
    visit.becomes("and lets go of it", "!S.topics.sensors.sensors[6].host_id")
    visit.view("#/sensors/octo/sensor1")
    visit.type('.more input[aria-label="Name"]', "Loop")
    visit.becomes("a sensor takes a name", "S.topics.sensors.sensors[0].name === 'Loop'")
    visit.back("S.topics.sensors.sensors[0].name === 'Water Temperature'")
    visit.view("#/profiles")
    page.tap(".pair:nth-child(3 of .pair) .ed")
    visit.type('.more input[aria-label="Name"]', "Night")
    visit.becomes("a device profile takes a name", "S.topics.profiles.profiles[2].name === 'Night'")
    visit.type('.more input[aria-label="Name"]', "")
    visit.becomes("and gets its own back", "S.topics.profiles.profiles[2].own_name === ''")
    active = "S.topics.profiles.active"
    visit.view("#/fans")
    kept = visit.topic("fans.fans[3].power")
    visit.pull(visit.fan("octo/4"), 0.2)
    visit.becomes("a change leaves the device profile as it is", f"{OCTO}[3].power !== {kept} && S.topics.profiles.modified")
    unsaved = visit.topic("fans.fans[3].power")
    visit.view("#/profiles")
    visit.becomes("and the page says so", "document.querySelector('#app').textContent.includes('differ from profile 2')")
    visit.still("the active profile loads nothing", "fans.fans[3].power", lambda: page.tap(".pair:nth-child(2 of .pair) .sr"))
    page.tap(".pair:nth-child(3 of .pair) .sr")
    visit.agree("a device profile that slows the pump asks first", "profiles.active")
    visit.becomes("the switch names what it replaced", f"{active} === 3 && S.topics.profiles.replaced === 2 && document.querySelector('[role=status].ask button')")
    page.tap("[role=status].ask button")
    visit.becomes("Undo brings the unsaved change back", f"{active} === 2 && {OCTO}[3].power === {unsaved} && !S.topics.profiles.replaced")
    page.js("[...document.querySelectorAll('#app button')].filter((one) => one.textContent.trim() === 'Save Device Settings Into This Profile')[0].click()")
    visit.becomes("saving ends the difference", "!S.topics.profiles.modified")


def keyboard(visit):
    page = visit.page
    visit.ready()
    power = visit.topic("fans.fans[3].power")
    page.js("document.querySelector('[data-fan=\"octo/4\"]').focus()")
    for _ in range(3):
        page.key("ArrowRight")
    visit.becomes("arrow keys move a fan and write once", f"{OCTO}[3].power === {power + 300}")
    visit.say("the focus stays", page.js("document.activeElement.dataset.fan") == "octo/4")
    undo = {"type": "keyDown", "key": "z", "code": "KeyZ", "modifiers": 2, "windowsVirtualKeyCode": 90}
    page.call("Input.dispatchKeyEvent", undo)
    visit.becomes("Ctrl+Z takes it back", f"{OCTO}[3].power === {power}")
    page.key("PageDown", "PageDown")
    visit.becomes("the keys still move it", f"{OCTO}[3].power === {power - 1000}")
    page.call("Input.dispatchKeyEvent", undo)
    visit.becomes("and Ctrl+Z again", f"{OCTO}[3].power === {power}")
    page.js("document.querySelector('[data-fan=trim]').focus()")
    page.key("PageDown")
    visit.becomes("the keys make all fans quieter", "S.topics.overrides.trim.offset === -10")
    page.key("PageDown")
    page.js("document.querySelector('.all .back').click()")
    time.sleep(1.5)
    visit.say("and Back to 0 wins over the last key", visit.topic("overrides.trim.offset") == 0)
    page.js("document.querySelector('[data-fan=\"octo/4\"]').focus()")
    page.key("Enter", text="\r")
    visit.becomes("Enter shows the fan", "S.part === 'octo/4' && document.querySelector('.det h2').textContent === 'Case Front'")
    page.tap(visit.fan("octo/4"))
    visit.still("after a click the keys leave the fan alone", "fans.fans[3].power", lambda: page.key("End"))
    visit.view("#/fans/octo/1")
    before = visit.topic("fans.fans[0].curve")
    page.js("document.querySelector('[data-dot]').focus()")
    page.key("ArrowUp")
    visit.becomes("arrow keys bend the curve", f"JSON.stringify({OCTO}[0].curve) !== {json.dumps(json.dumps(before, separators=(',', ':')))}")
    page.call("Input.dispatchKeyEvent", undo)
    visit.becomes("and Ctrl+Z straightens it", f"JSON.stringify({OCTO}[0].curve) === {json.dumps(json.dumps(before, separators=(',', ':')))}")
    page.js("document.querySelector('[data-dot]').focus()")
    page.key("Enter", text="\r")
    visit.becomes("Enter opens a point and the focus stays with it", "S.point && document.activeElement.dataset.dot !== undefined")


def explaining(visit):
    page = visit.page
    visit.ready()
    visit.view("#/fans/octo/1")
    send = lambda body: page.js(f"ask({json.dumps(body)})", wait=True)
    fan = visit.topic("fans.fans[0]")
    words = "[...document.querySelectorAll('.say')].some((one) => one.textContent.startsWith(tr('The source has no value: this output gets its fallback power, {0} %.').slice(0, 24)))"
    send({"do": "software-source", "sensor": 1, "source": "demo/cpu"})
    send({"do": "fan", "fan": 1, "key": "source", "value": 5})
    visit.becomes("a fan can follow a sensor of the computer", f"{OCTO}[0].source === 5 && S.topics.live.fans[0].source_value.endsWith('°C') && !{words}", 15)
    send({"do": "software-source", "sensor": 1, "source": None})
    visit.becomes("a fan without a temperature names its fallback power", words, 30)
    visit.becomes("and its row warns", "document.querySelector('[data-fan=\"octo/1\"] .bad')")
    visit.say("its points can still be opened", page.js("document.querySelectorAll('.pn[tabindex=\"0\"]').length > 4"))
    send({"do": "fan", "fan": 1, "key": "source", "value": fan["source"]})
    visit.becomes("until it has one again", f"!{words} && !document.querySelector('[data-fan=\"octo/1\"] .bad')", 30)
    page.js("S.topics.live = { ...S.topics.live, alarms: ['Pump'], fans: S.topics.live.fans.map((one, at) => at === 6 ? { ...one, rpm: 0 } : one) }; draw()")
    visit.say("an alarm is named", page.js("document.querySelector('.strip.alarm').textContent.includes('Pump')"))
    visit.say("and a fan that stands still", page.js("document.querySelector('[data-fan=\"octo/7\"] .bad').textContent") == "Stopped")
    page.js("document.querySelector('.strip.alarm').click()")
    visit.becomes("one tap leads there", "S.part === 'octo/7'")
    for width in (320, 360, 600, 899, 900, 1100, 1300):
        page.resize(width, 900, 1, False)
        time.sleep(0.3)
        wrong = page.js(WIDER)
        visit.say(f"nothing is cut off at {width}", not wrong, wrong)


def cut_off(visit):
    page = visit.page
    visit.ready()
    page.call("Network.emulateNetworkConditions", {"offline": True, "latency": 0, "downloadThroughput": 0, "uploadThroughput": 0})
    page.js("S.stop.abort()")
    visit.becomes("a lost connection is shown", "!S.online && document.querySelector('.gone .strip')")
    visit.still("and a pull does nothing", "fans.fans[3]", lambda: visit.pull(visit.fan("octo/4"), 0.3))
    page.slow()
    took = visit.becomes("the page comes back by itself", "S.online && !document.querySelector('.strip')", 10)
    visit.say("within three seconds", took < 3, took)
    page.slow(latency=400)
    page.js("location.reload()")
    page.until("typeof S === 'object' && S.listening && !$('app').hidden")
    visit.say("a page that is still opening claims no lost connection", page.js("S.online === null && !document.querySelector('.strip')"))
    visit.say("and holds the place of its rows", page.js("document.querySelectorAll('.load .row').length") == 8)
    page.slow()
    visit.ready()


def quadros(visit):
    page = visit.page
    visit.ready(2)
    second = "devices.devices[1].fans"
    key = page.js("S.topics.devices.devices[1].id")
    start, first = visit.topic(f"{second}[0].power"), visit.topic("devices.devices[0].fans")
    row = visit.fan(key + "1")
    visit.pull(row, 0.25)
    page.until("S.questions.length")
    time.sleep(0.6)
    page.tap("#keep")
    visit.becomes("Cancel leaves the first change unwritten", f"!S.questions.length && S.topics.{second}[0].power === {start}")
    visit.pull(row, -0.25)
    visit.agree("the first change to a device asks before it writes", second)
    visit.becomes("one drag sets a QUADRO fan", f"S.topics.{second}[0].power !== {start}")
    now = visit.topic(f"{second}[0].power")
    visit.view(f"#/fans/{key}1")
    visit.step("Power")
    visit.becomes("the next change does not ask again", f"!S.questions.length && S.topics.{second}[0].power !== {now}")
    visit.back(f"S.topics.{second}[0].power === {now}")
    visit.back(f"S.topics.{second}[0].power === {start}")
    visit.pull(visit.fan(key + "2"), -0.25)
    visit.agree("each output asks once", second)
    visit.becomes("one drag holds a controlled fan here too", f"S.topics.{second}[1].mode === 0 && S.topics.{second}[1].back === 2")
    page.tap(visit.fan(key + "2") + " > .back")
    visit.becomes("one tap gives it back", f"S.topics.{second}[1].mode === 2")
    visit.view(f"#/fans/{key}2")
    curve = f"JSON.stringify(S.topics.{second}[1].curve)"
    was = json.dumps(page.js(curve))
    visit.lift(24)
    visit.becomes("one drag bends its curve", f"{curve} !== {was}")
    visit.back(f"{curve} === {was}")
    visit.view(f"#/fans/{key}3")
    target = visit.topic(f"{second}[2].target")
    visit.step("Target temperature")
    visit.becomes("one tap raises its target", f"S.topics.{second}[2].target === {target + 50}")
    visit.say("the other QUADRO kept its settings", visit.topic("devices.devices[0].fans") == first)
    page.js("location.reload()")
    time.sleep(0.5)
    visit.ready(2)
    visit.say("a reload shows the same fan", page.js("S.part") == key + "3" and page.js("Boolean(document.querySelector('[aria-label=\"Target temperature\"]'))"))
    visit.view(f"#/fans/{key}1")
    source = visit.topic(f"{second}[0].source")
    visit.still("a mode without a source asks for one first", second, lambda: page.tap(".modes > :nth-child(2)"))
    page.tap(".pick > :nth-child(2)")
    visit.agree("a new visit asks again", second)
    visit.becomes("one more tap picks it", f"S.topics.{second}[0].mode === 1 && S.topics.{second}[0].source === 1")
    visit.back(f"S.topics.{second}[0].mode === 0 && S.topics.{second}[0].source === {source}")


def aquaero(visit):
    page = visit.page
    visit.ready(1)
    fans = "devices.devices[0].fans"
    key = page.js("S.topics.devices.devices[0].id")
    visit.view(f"#/fans/{key}3")
    power = visit.topic(f"{fans}[2].power")
    visit.step("Power")
    visit.agree("a preset asks before it changes", fans)
    visit.becomes("one tap raises an aquaero preset", f"S.topics.{fans}[2].power === {power + 100}")
    visit.back(f"S.topics.{fans}[2].power === {power}")
    visit.say("the page names the outputs that share it", page.js(f"document.querySelector('.more').textContent.includes(S.topics.{fans}[2].shared[0])"))
    visit.view(f"#/fans/{key}1")
    visit.still("a fan on a controller is not pulled", fans, lambda: visit.pull(visit.fan(key + "1"), -0.3))
    visit.say("nor asked about", not page.js("S.questions.length"))
    control = visit.topic(f"{fans}[0].control")
    page.js("""(() => { const e = document.querySelector('.more select'); e.value = [...e.options].find((one) => !one.selected).value;
        e.dispatchEvent(new Event('change', { bubbles: true })); })()""")
    visit.agree("another controller asks too", fans)
    visit.becomes("another controller is chosen from a list", f"S.topics.{fans}[0].control !== {control}")
    visit.back(f"S.topics.{fans}[0].control === {control}")
    curve = f"JSON.stringify(S.topics.{fans}[0].curve)"
    was = json.dumps(page.js(curve))
    visit.lift(30)
    visit.becomes("one drag moves a curve point", f"{curve} !== {was}")
    visit.back(f"{curve} === {was}")
    page.tap("[data-dot]")
    visit.becomes("a tap opens the point", "document.querySelector('.point')")
    point, warmth = page.js("S.point.point"), "S.topics.{}[0].curve[S.point.point][0]".format(fans)
    before = visit.topic(f"{fans}[0].curve[{point}]")
    visit.type('.point input[aria-label="Temperature"]', f"{before[0] / 100 + 0.3:.1f}")
    visit.becomes("a typed temperature moves it sideways", f"{warmth} === {before[0] + 30}")
    visit.say("and only that", visit.topic(f"{fans}[0].curve[{point}][1]") == before[1])
    visit.back(f"{curve} === {was}")
    warmest = visit.topic(f"{fans}[0].ranges[{point}][0][1]")
    visit.still("a temperature past the next point is not saved", f"{fans}[0].curve", lambda: visit.type('.point input[aria-label="Temperature"]', "350"))
    visit.becomes("and the page names the aquaero's own limit", f"document.body.textContent.includes(' to {warmest / 100:.1f}')")
    page.js("choosePoint({ key: S.point.key }, 0)")
    visit.becomes("the first point keeps its temperature", "document.querySelector('.point') && !document.querySelector('.point input[aria-label=\"Temperature\"]')")
    visit.still("its power stops at one percent", f"{fans}[0].curve", lambda: visit.type('.point input[aria-label="Power"]', "0.5"))
    visit.becomes("and the page names that limit", "document.body.textContent.includes('enter a value from 1 % to ')")


def pumps(visit):
    page = visit.page
    visit.ready(2)
    pump = "devices.devices[0].fans"
    key, xt = page.js("S.topics.devices.devices.map((one) => one.id)")
    visit.becomes("a fan on its fallback power warns", f"document.querySelector('[data-fan=\"{key}2\"] .bad')")
    visit.view(f"#/fans/{key}1")
    power = visit.topic(f"{pump}[0].power")
    visit.step("Power")
    visit.agree("the first change to a D5 NEXT asks", pump)
    visit.becomes("one tap raises the pump", f"S.topics.{pump}[0].power > {power}")
    raised = visit.topic(f"{pump}[0].power")
    for turn in range(2):
        visit.step("Power", less=True)
        visit.becomes("later ones do not, even to a slower pump", f"!S.questions.length && S.topics.{pump}[0].power === {raised - 100 * (turn + 1)}")
    mode = visit.topic(f"{pump}[0].mode")
    page.tap(".modes > :nth-child(4)")
    visit.becomes("flow mode runs the pump by its flow", f"!S.questions.length && S.topics.{pump}[0].mode === 3")
    visit.becomes("its page shows the flow", "document.querySelector('.lns input[aria-label=\"Target flow\"]') && [...document.querySelectorAll('.low')].some((one) => one.textContent.includes('l/h'))")
    visit.back(f"!S.questions.length && S.topics.{pump}[0].mode === {mode}")
    visit.view(f"#/fans/{key}2")
    mode = visit.topic(f"{pump}[1].mode")
    page.tap(".modes > :nth-child(1)")
    visit.agree("its fan asks before another mode", pump)
    visit.becomes("one tap changes the mode", f"S.topics.{pump}[1].mode === 0")
    visit.back(f"S.topics.{pump}[1].mode === {mode}")
    power = visit.topic(f"{pump}[0].power")
    page.js("(() => { const at = everyFan()[0]; setPower(at, 31); setTimeout(() => setPower(at, 32), 100); })()")
    visit.becomes("the later of two quick changes stays", f"!S.questions.length && S.topics.{pump}[0].power === 3200")
    visit.back(f"S.topics.{pump}[0].power === 3100")
    visit.back(f"S.topics.{pump}[0].power === {power}")
    page.js(f"document.querySelector('[data-fan=\"{key}1\"]').focus()")
    page.key("ArrowLeft")
    visit.becomes("the arrow keys change it too", f"!S.questions.length && S.topics.{pump}[0].power < {power}")
    visit.becomes("and the focus stays on the row", f"document.activeElement.dataset.fan === '{key}1'")
    visit.back(f"S.topics.{pump}[0].power === {power}")
    fan = "devices.devices[1].fans"
    visit.view(f"#/fans/{xt}1")
    power = visit.topic(f"{fan}[0].power")
    visit.step("Power", less=True)
    visit.agree("the fan of an aquastream XT asks first", fan)
    visit.becomes("one tap changes it", f"S.topics.{fan}[0].power !== {power}")
    visit.back(f"S.topics.{fan}[0].power === {power}")
    visit.view(f"#/fans/{xt}2")
    visit.say("its pump can only be read", page.js("!document.querySelector('.more input') && document.querySelector('.more .say').textContent"))


def unplugged(visit):
    page, server = visit.page, visit.live.server
    visit.ready()
    all_of_them = server.only
    key = page.js("S.topics.devices.devices.find((one) => one.name === 'D5 NEXT').id")
    visit.view(f"#/fans/{key}1")
    visit.becomes("the D5 NEXT is shown", "document.querySelector('.row.sel + .more')")
    server.only = ("QUADRO",)
    page.js("S.stop.abort()")
    visit.becomes("a device that goes away leaves the list", "S.topics.devices.devices.length === 1 && !document.querySelector('.more')", 8)
    server.only = all_of_them
    page.js("S.stop.abort()")
    visit.becomes("and is back where it was", "S.topics.devices.devices.length > 1 && document.querySelector('.row.sel + .more')", 8)


def everything(visit):
    page = visit.page
    visit.ready()
    turning = page.js("units().filter((one) => one.fans.length).length")
    visit.say("every device with a fan or pump is on the first page", turning > 6 and page.js("document.querySelectorAll('.list section').length") == turning, turning)
    visit.say("with every one of them", page.js("document.querySelectorAll('[data-fan]').length === everyFan().length + 1"))
    keys = page.js("units().map((one) => fansOf(one).map((at) => at.key)[0]).filter(Boolean)")
    visit.fits(("#/fans", *(f"#/fans/{key}" for key in keys), "#/sensors"))
    names = page.js("units().map((one) => one.title)")
    visit.say("every device is on the page of sensors", page.js("[...document.querySelectorAll('.ph .n')].map((one) => one.textContent)") == names, names)
    visit.say("each with a value", page.js("[...document.querySelectorAll('[data-unit]')].every((one) => [...one.querySelectorAll('.v')].some((each) => /\\d/.test(each.textContent)))"))
    visit.say("the alarm state can feed a sensor and is no reading of its own", page.js("""S.topics.sources.sources.some((one) => one.offered && one.id === "state/octo/alarm")
        && !$("app").textContent.includes("Alarm state")"""))
    quadro = page.js("S.topics.devices.devices.find((one) => one.name === 'QUADRO').id")
    visit.view("#/fans")
    page.js("[...document.querySelectorAll('button.ph')].find((one) => one.textContent.startsWith('QUADRO')).click()")
    visit.becomes("one tap on its name leads to its sensors", "S.tab === 'sensors' && Math.abs(document.querySelector('[data-unit^=quadro]').getBoundingClientRect().top) < 40")
    visit.view(f"#/fans/{quadro}1")
    octo = visit.topic("fans.fans[0].power")
    page.js("(() => { const e = document.querySelector('.more input'); e.focus(); e.select(); })()")
    page.call("Input.insertText", {"text": "77"})
    page.tap(visit.fan("octo/8"))
    visit.becomes("a typed value stays with its device", "S.questions.length && document.querySelector('.ask').textContent.includes('QUADRO')")
    visit.agree("which asks", "fans.fans")
    visit.becomes("and gets it", f"S.topics.devices.devices.find((one) => one.id === {json.dumps(quadro)}).fans[0].power === 7700"
                  f" && {OCTO}[0].power === {octo}")


def asking(visit):
    page = visit.page
    visit.ready()
    visit.view("#/fans/octo/4")
    page.js("""(() => { window.sent = []; const real = call;
        call = async (method, path, body, signal) => {
            if (path !== "/ask") return real(method, path, body, signal);
            const wish = JSON.parse(body); sent.push(wish);
            const risk = { ok: false, error: null, review: ["Fan 4 stands still."], alarm_edit: "code" };
            return new Response(JSON.stringify(wish.alarm_edit === "code" ? { ok: true } : risk)); }; })()""")
    visit.step("Power")
    visit.becomes("a risk at the signal output asks, and the safe answer has the focus", "document.activeElement.id === 'keep'")
    shown = page.js("document.querySelector('.ask').textContent")
    visit.say("it names the output and the risk", "signal output at once" in shown and "Fan 4 stands still." in shown, shown)
    page.key("Escape")
    visit.becomes("Escape closes it", "!S.questions.length")
    time.sleep(0.6)
    visit.say("and nothing more is sent", page.js("sent.length === 1 && !('alarm_edit' in sent[0])"), page.js("sent"))
    visit.step("Power")
    visit.becomes("the next change asks again", "S.questions.length")
    time.sleep(0.6)
    page.tap(".ask .words + button")
    visit.becomes("the answer goes with the same change", "sent.length === 3 && sent[2].alarm_edit === 'code' && sent[2].power === sent[1].power")
    visit.becomes("once", "!S.questions.length")


def pressure(visit):
    page = visit.page
    visit.ready(1)
    visit.say("a LEAKSHIELD shows its pressure first", page.js("S.tab === 'fans' && document.querySelector('.sr .v').textContent.endsWith('mbar')"))
    visit.say("there is no tab for fans", page.js("document.querySelector('.nav, .side').textContent.includes('Fans')") is False)
    page.tap(".sr")
    visit.becomes("one tap shows how it went", "document.querySelector('.sr.open + .more .hist')")
    visit.fits(("#/sensors", "#/global"))


def nothing(visit):
    page = visit.page
    visit.ready(0)
    visit.becomes("the page says that no device is there", "document.querySelector('.say').textContent === 'No Aqua Computer device is connected.'")
    visit.view("#/global")
    page.tap(".pair:nth-of-type(3) .sr")
    visit.becomes("profiles still switch", "S.topics.global.active === 3")
    visit.pull(".row", 0.3)
    visit.becomes("and input values still move", "S.topics.live.inputs[0] > 40")
    visit.fits(("#/sensors", "#/global"))


LINES = {
    "phone": [(signing, "phone"), (everyday, "phone"), (editing, "phone")],
    "small": [(touching, "small"), (cut_off, "small"), (everyday, "small")],
    "bars": [(everyday, "bars"), (editing, "bars")],
    "why": [(explaining, "phone"), (asking, "phone")],
    "laptop": [(everyday, "laptop"), (editing, "laptop"), (keyboard, "laptop")],
    "quadros": [(quadros, "phone"), (quadros, "laptop")],
    "aquaero": [(aquaero, "phone"), (aquaero, "laptop")],
    "pumps": [(pumps, "small"), (pumps, "laptop")],
    "all": [(unplugged, "phone"), (everything, "small")],
    "readings": [(pressure, "phone"), (pressure, "laptop")],
    "none": [(nothing, "phone")],
}


def follow(chrome, options, folder, line):
    results = []
    extra, only = bench.SETS.get(line, bench.SETS["octo"])
    with bench.Demo(options.program, options.language, extra) as demo:
        live = serve.Live(demo, only=only)
        if not extra:
            bench.furnish(chrome, live)
        for steps, size in LINES[line]:
            visit = Visit(chrome, live, size)
            try:
                steps(visit)
            except (RuntimeError, TimeoutError, ValueError):
                visit.say(steps.__name__, False, traceback.format_exc(limit=-2))
                visit.page.shot(folder / f"{line}-{steps.__name__}.png")
            refused = [text for text in visit.page.problems if "ERR_INTERNET_DISCONNECTED" not in text and "401" not in text]
            visit.say(f"{steps.__name__}: a clean console", not refused, refused)
            results += visit.found
            visit.page.close()
        live.close()
    return results


def main():
    parser = argparse.ArgumentParser(description="Uses the web page as people do, by touch, mouse and keyboard, and asks the "
                                                 "demo device behind it what arrived.")
    parser.add_argument("--program", help="the window's binary; the newest build if left out")
    parser.add_argument("--chrome", help="a Chrome or Chromium")
    parser.add_argument("--language", default="en")
    parser.add_argument("--lines", default=",".join(LINES), help="which of these to run: " + ", ".join(LINES))
    options = parser.parse_args()
    lines = options.lines.split(",")
    folder = Path(tempfile.mkdtemp(prefix="coldplate-check-"))
    with browser.Browser(options.chrome) as chrome, ThreadPoolExecutor(len(lines)) as pool:
        results = [result for found in pool.map(lambda line: follow(chrome, options, folder, line), lines) for result in found]
    for good, name, detail in results:
        if not good:
            print("FAILED", name, detail, sep="\n  ")
    print(f"{sum(good for good, *_ in results)} of {len(results)} hold")
    if any(folder.iterdir()):
        print(f"pictures of what stopped: {folder}")
    else:
        folder.rmdir()
    sys.exit(not all(good for good, *_ in results))


if __name__ == "__main__":
    main()
