import argparse
import json
import sys
import tempfile
import time
import traceback
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import bench
import browser
import serve

SMALL = """(() => { const e = [...document.querySelectorAll("button, select, summary, input:not([type=range]), [role=radio]")];
    return e.filter((one) => { const b = one.getBoundingClientRect();
        return b.width && !one.disabled && getComputedStyle(one).visibility !== "hidden" && !one.closest("[inert]") && (b.width < 43.5 || b.height < 43.5); })
        .map((one) => `${one.className || one.tagName} ${one.textContent.slice(0, 20)} ${Math.round(one.getBoundingClientRect().width)}x${Math.round(one.getBoundingClientRect().height)}`); })()"""
NAMELESS = """[...document.querySelectorAll("button, select, input, [role=slider]")].filter((e) => e.getBoundingClientRect().width
    && !(e.getAttribute("aria-label") || e.getAttribute("aria-labelledby") || e.textContent.trim() || (e.labels && e.labels.length)))
    .map((e) => e.outerHTML.slice(0, 90))"""


class Visit:
    def __init__(self, chrome, live, size, theme="dark", still=False):
        self.live, self.size, self.found = live, size, []
        self.page = chrome.page(size, theme, still)
        self.open()

    def open(self, password=None):
        self.page.open("about:blank")
        self.page.open(f"http://127.0.0.1:{self.live.port}/#{self.live.password if password is None else password}")

    def ready(self, cards=8):
        self.page.until(f"S.online && S.told.live && $('profiles').children.length > 3 && $('fans').children.length === {cards}"
                        " && others().every((one) => one.ready) && !S.asking && !S.due")

    def say(self, name, good, detail=""):
        self.found.append((bool(good), f"{self.size}: {name}", "" if good else str(detail)))

    def told(self, path):
        return self.page.js(f"S.told.{path}")

    def becomes(self, name, code, timeout=5):
        start = time.monotonic()
        try:
            self.page.until(f"!S.asking && !S.due && !!({code})", timeout)
            self.say(name, True)
        except TimeoutError:
            self.say(name, False, f"never: {code}")
        return time.monotonic() - start

    def still(self, name, path, act):
        before = self.told(path)
        act()
        time.sleep(0.5)
        after = self.told(path)
        self.say(name, before == after, f"{before} became {after}")

    def back(self, code):
        button = "#panel-undo" if self.page.js("$('home').inert") else "#undo"
        self.becomes("Undo wakes up", "!$('undo').disabled")
        self.page.tap(button)
        self.becomes("one tap on Undo takes it back", code)

    def agree(self, name, path):
        before = self.told(path)
        self.page.until("!$('dialog').hidden")
        self.say(name, self.told(path) == before and self.page.js("$('dialog').querySelectorAll('li').length") > 0)
        self.page.tap("#dialog .strong")

    def fits(self, places):
        for place in places:
            self.view(place)
            small = self.page.js(SMALL)
            self.say(f"{place}: everything is big enough for a thumb", not small, small)
            nameless = self.page.js(NAMELESS)
            self.say(f"{place}: every control has a name", not nameless, nameless)
            self.page.js("scrollBy(200, 0)")
            self.say(f"{place}: nothing is wider than the screen", self.page.js("scrollX === 0") and (not self.page.touch or self.page.js("innerWidth === screen.width")))

    def view(self, place):
        self.page.js(f"location.hash = {place!r}")
        time.sleep(0.45)

    def slide(self, selector, by):
        x, y, width, height = self.page.box(selector)
        look = f"getComputedStyle(document.querySelector({json.dumps(selector)})).getPropertyValue"
        part, half = (float(self.page.js(f"{look}({name!r})").removesuffix("px")) for name in ("--part", "--half"))
        across = width - 2 * half
        at = x + half + part * across
        slack = 6 * (1 if by > 0 else -1) if self.page.touch else 0
        self.page.drag((at, y + height / 2), (at + by * across + slack, y + height / 2))


def signing(visit):
    page = visit.page
    visit.ready()
    visit.say("the password is not left in the address", visit.live.password not in page.js("location.href"))
    page.js("localStorage.clear()")
    visit.open("")
    visit.becomes("without a password the page asks for one", "!$('gate').hidden && $('app').hidden")
    page.js("$('gate-password').value = 'AAAA-BBBB'; $('gate-button').click()")
    visit.becomes("a wrong password is refused with a reason", "$('gate-problem').textContent && !$('gate').hidden")
    page.js(f"$('gate-password').value = {visit.live.password.lower().replace('-', ' ')!r}; $('gate-button').click()")
    visit.becomes("small letters and spaces are taken", "S.online && !$('app').hidden")


def everyday(visit):
    page = visit.page
    visit.ready()
    page.tap("#profiles > :nth-child(3)")
    visit.becomes("one tap switches the profile", "S.told.global.active === 3")
    page.tap("#profiles > :nth-child(2)")
    visit.becomes("and back", "S.told.global.active === 2 && !S.asking && $('profiles').children[1].ariaChecked === 'true'")
    time.sleep(2.5)
    before = visit.told("fans.fans[3].power")
    visit.slide(".fan:nth-child(4) .slide", 0.3)
    visit.becomes("one drag on a card sets a fan's power", f"S.told.fans.fans[3].power === {before + 3000}")
    visit.say("the card shows what the device was told",
              page.js("document.querySelector('.fan:nth-child(4) .percent b').textContent") == str((before + 3000) // 100))
    visit.back(f"S.told.fans.fans[3].power === {before}")
    visit.becomes("the same change is not taken back twice", "$('undo').disabled")
    visit.slide("#trim .slide", -0.2)
    visit.becomes("one drag makes all fans quieter", "S.told.overrides.trim.offset === -20")
    visit.becomes("the OCTO reports the offset", "S.told.live.fans[3].output_offset === -2000")
    visit.say("the pump keeps its power", visit.told("live.fans[6].output_offset") == 0)
    visit.say("an output that is off stays off", visit.told("live.fans[7].output_offset") == 0)
    page.tap("#zero")
    visit.becomes("one tap ends the offset", "S.told.overrides.trim.offset === 0 && $('zero').disabled")
    visit.back("S.told.overrides.trim.offset === -20")
    page.tap("#zero")
    visit.becomes("and it can be ended again", "S.told.overrides.trim.offset === 0")
    start = visit.told("live.inputs[0]")
    visit.slide("#inputs > :first-child .slide", 0.4)
    visit.becomes("one drag sets an input value", f"S.told.live.inputs[0] > {start + 30}")
    page.tap("#inputs > :first-child .button:last-child")
    visit.becomes("one tap presses its button", "S.told.live.inputs[0] === 25")


def holding(visit):
    page = visit.page
    visit.ready()
    x, y, width, height = page.box(".fan:nth-child(1) .slide")
    page.drag((x + 30, y + height / 2), (x + 70, y + height / 2))
    visit.becomes("pulling a controlled fan offers to hold it", "document.querySelector('.fan:nth-child(1) .hold')")
    visit.say("and changes nothing yet", visit.told("fans.fans[0].mode") == 2)
    page.tap(".fan:nth-child(1) .hold")
    visit.becomes("one tap holds it at its power", "S.told.fans.fans[0].mode === 0 && S.told.fans.fans[0].power === 4200")
    visit.back("S.told.fans.fans[0].mode === 2")
    x, y, width, height = page.box(".fan:nth-child(5) .slide")
    page.drag((x + width * 0.4, y + height / 2), (x + width * 0.6, y + height / 2),
              hold=lambda: visit.say("the glass shows the value being dragged", page.until("glass.degrees.textContent === String(plates[4].bar.value)")))
    visit.becomes("and the temperature again afterwards", "glass.aim === null && glass.degrees.textContent.length === 2")


def touching(visit):
    page = visit.page
    visit.ready()
    x, y, width, height = page.box(".fan:nth-child(4) .slide")
    middle = (x + width / 2, y + height / 2)
    visit.still("scrolling over a slider changes nothing", "fans.fans[3].power", lambda: page.drag(middle, (middle[0] + 5, middle[1] - 160)))
    visit.say("and scrolls the page", page.js("scrollY") > 20, page.js("scrollY"))
    page.js("scrollTo(0, 0)")
    time.sleep(0.2)
    visit.still("a tap on a slider does not move it", "fans.fans[3].power", lambda: page.tap(".fan:nth-child(4) .slide"))
    visit.becomes("but opens the fan", "S.page === 'fans' && S.fan === 3 && $('panel').classList.contains('open')")
    visit.say("the page behind is out of reach", page.js("$('home').inert"))
    page.js("history.back()")
    visit.becomes("the back button closes it", "S.page === 'home' && !$('panel').classList.contains('open')")
    page.tap(".fan:nth-child(1) .open")
    visit.becomes("a tap on a card opens its fan", "S.page === 'fans' && S.fan === 0")
    time.sleep(0.4)
    page.tap("#panel-done")
    visit.becomes("Back closes it", "S.page === 'home'")
    visit.fits(("#/home", "#/fans/1", "#/fans/3", "#/fans/5", "#/fans/6", "#/readings", "#/profiles"))


def editing(visit):
    page = visit.page
    visit.ready()
    visit.view("#/fans/1")
    before = visit.told("fans.fans[0].curve")
    curve = "JSON.stringify(S.told.fans.fans[0].curve)"
    was = json.dumps(json.dumps(before, separators=(",", ":")))
    chosen = page.js("S.point")
    visit.say("the point beside the temperature now is the one in hand", abs(before[chosen][0] / 100 - 33.6) < 1.5, before[chosen])
    for way, lift in ((1, "bends the whole curve"), (2, "moves one point alone")):
        page.tap(f".way-pick:nth-child({way})")
        x, y, width, height = page.box(".handle")
        page.drag((x + width / 2, y + height / 2), (x + width / 2, y + height / 2 - 30))
        visit.becomes(f"one drag {lift}", f"{curve} !== {was}")
        after = visit.told("fans.fans[0].curve")
        moved = sum(a != b for a, b in zip(before, after))
        visit.say("as many points move as it says", moved == 1 if way == 2 else moved > 4, after)
        visit.say("and the curve still rises", way == 2 or all(a[1] <= b[1] for a, b in zip(after, after[1:])), after)
        visit.back(f"{curve} === {was}")
    x, y, width, height = page.box(".handle")
    page.drag((x + width / 2, y + height / 2), (x + width / 2 + 80, y + height / 2))
    visit.becomes("one drag moves a point along the scale", f"{curve} !== {was}")
    after = visit.told("fans.fans[0].curve")
    visit.say("no further than the next point", sum(a != b for a, b in zip(before, after)) == 1
              and all(a[0] <= b[0] for a, b in zip(after, after[1:])), after)
    visit.back(f"{curve} === {was}")
    if page.touch:
        x, y, width, height = page.box(".curve")
        visit.still("a swipe over the curve changes nothing", "fans.fans[0].curve",
                    lambda: page.drag((x + width * 0.5, y + height * 0.8), (x + width * 0.5, y + height * 0.8 - 150)))
    visit.view("#/fans/6")
    target = visit.told("fans.fans[5].target")
    page.tap(".stepper button:last-child")
    page.tap(".stepper button:last-child")
    visit.becomes("two taps raise a target by one degree", f"S.told.fans.fans[5].target === {target + 100}")
    page.tap(".stepper button:last-child")
    page.tap("#panel-undo" if page.js("$('home').inert") else "#undo")
    visit.becomes("Undo right after a tap takes that tap back", f"S.told.fans.fans[5].target === {target + 100}")
    visit.still("Follow changes nothing before a fan is picked", "fans.fans[5].mode", lambda: page.tap(".mode:nth-child(4)"))
    page.tap(".pick:nth-child(1)")
    visit.becomes("one more tap picks the fan", "S.told.fans.fans[5].mode === 3")
    visit.back("S.told.fans.fans[5].mode === 1")
    visit.view("#/fans/7")
    power = visit.told("fans.fans[6].power")
    visit.slide(".edit .slide", -0.5)
    visit.becomes("a lower pump power is asked about first", "!$('dialog').hidden")
    visit.say("nothing is written before the answer", visit.told("fans.fans[6].power") == power)
    page.key("Escape")
    visit.becomes("Escape keeps the power", f"$('dialog').hidden && S.told.fans.fans[6].power === {power}")
    visit.becomes("and the page shows it again", f"document.querySelector('.number.big').value === '{power // 100}'")
    visit.view("#/readings")
    page.js("(() => { const e = document.querySelector('.search input'); e.focus(); })()")
    page.call("Input.insertText", {"text": "graphics"})
    visit.becomes("typing finds a reading", "[...document.querySelectorAll('.reading-row')].filter((e) => e.offsetParent).length === 1")
    page.tap(".reading-row:not([hidden]) .star")
    visit.becomes("a star changes the first page", "pins().length > 0")
    held = page.js("JSON.stringify(pins())")
    visit.open()
    visit.ready()
    visit.say("and is kept", page.js("JSON.stringify(pins())") == held)
    visit.view("#/readings")
    page.js("while (document.querySelector('.star[aria-pressed=true]')) document.querySelector('.star[aria-pressed=true]').click()")
    visit.open()
    visit.ready()
    visit.say("a first page without readings is kept too", page.js("pins().length") == 0)
    visit.view("#/profiles")
    page.js("[...document.querySelectorAll('.own:last-child summary')][2].click()")
    page.js("""(() => { const e = document.querySelector('.own:last-child .fold[open] .name'); e.focus(); e.value = 'Night'; e.blur();
        e.dispatchEvent(new Event('change')); })()""")
    visit.becomes("a device profile takes a name", "S.told.profiles.profiles[2].name === 'Night'")


def keyboard(visit):
    page = visit.page
    visit.ready()
    power = visit.told("fans.fans[3].power")
    page.js("document.querySelector('.fan:nth-child(4) input').focus()")
    for _ in range(3):
        page.key("ArrowRight")
    visit.becomes("arrow keys move a slider and write once", f"S.told.fans.fans[3].power === {power + 300}")
    page.call("Input.dispatchKeyEvent", {"type": "keyDown", "key": "z", "code": "KeyZ", "modifiers": 2, "windowsVirtualKeyCode": 90})
    visit.becomes("Ctrl+Z takes it back", f"S.told.fans.fans[3].power === {power}")
    page.js("$('profiles').querySelector('[aria-checked=true]').focus()")
    page.key("ArrowRight")
    visit.say("arrow keys walk through the profiles", page.js("document.activeElement === $('profiles').children[2]"))
    page.tap("#tabs :nth-child(3)")
    visit.becomes("the tabs change the panel", "S.page === 'profiles' && !$('home').inert")
    page.tap("#glass .taps path:nth-child(5)")
    visit.becomes("a side of the glass opens its fan", "S.page === 'fans' && S.fan === 4")


def explaining(visit):
    page = visit.page
    visit.ready()
    visit.view("#/fans/1")
    send = lambda body: page.js(f"ask({json.dumps(body)})", wait=True)
    says = "document.querySelector('.because').textContent"
    marks = "fixed(powerAt(fans()[0].curve, degrees(fanNow(0).source_value) * 100), 100, 0)"
    send({"do": "override", "fan": 1, "input-offset": 0, "output-offset": 0, "output-scale": 0.5})
    visit.becomes("a scaled fan names what the chart marks", f"{says}.includes({marks}) && document.querySelector('.chain').textContent.includes('×0.5')")
    send({"do": "reset-override", "fan": 1})
    fan = visit.told("fans.fans[0]")
    send({"do": "fan", "fan": 1, "key": "startup-temperature", "value": 4000})
    send({"do": "hold", "fan": 1, "power": 0})
    page.until("fanNow(0).output === 0")
    send({"do": "fan", "fan": 1, "key": "mode", "value": 2})
    visit.becomes("a fan that waits for its startup temperature says so", f"{says}.includes(trf('The curve starts when {{0}} reaches {{1}} °C.', fans()[0].source_name, '40.0').slice(0, 20))")
    send({"do": "fan", "fan": 1, "key": "startup-temperature", "value": fan["startup"]})
    send({"do": "software-source", "sensor": 1, "source": "demo/cpu"})
    send({"do": "fan", "fan": 1, "key": "source", "value": 5})
    visit.becomes("a fan can follow a sensor of the computer", "fanNow(0).controller > 0 && fanNow(0).source_value.endsWith('°C') && fans()[0].source === 5", 15)
    send({"do": "software-source", "sensor": 1, "source": None})
    visit.becomes("a fan without a temperature names its fallback power", f"{says} === tr('Not fed with a temperature: the fan runs at its fallback power')", 30)
    send({"do": "fan", "fan": 1, "key": "source", "value": fan["source"]})
    send({"do": "fan", "fan": 1, "key": "power", "value": fan["power"]})
    visit.becomes("and explains itself again", f"{says}.includes({marks})", 30)
    page.js("location.hash = '#/home'")
    for width in (320, 600, 640, 1100, 1239):
        page.resize(width, 900, 1, False)
        time.sleep(0.3)
        visit.say(f"speed and percent keep apart at {width}", page.js("""(() => { const plate = plates[0].element, edge = (one) => { const range = document.createRange();
            range.selectNodeContents(plate.querySelector(one)); return range.getBoundingClientRect(); };
            say(plates[0].rpm, 1850), say(plates[0].percent, 100); return edge(".rpm").right <= edge(".percent").left; })()"""))


def cut_off(visit):
    page = visit.page
    visit.ready()
    page.call("Network.emulateNetworkConditions", {"offline": True, "latency": 0, "downloadThroughput": 0, "uploadThroughput": 0})
    page.js("S.stop.abort()")
    visit.becomes("a lost connection is shown", "!S.online && document.querySelector('.banner.problem')")
    page.slow()
    took = visit.becomes("the page comes back by itself", "S.online && !document.querySelector('.banner')", 10)
    visit.say("within three seconds", took < 3, took)
    page.slow(latency=400)
    page.js("location.reload()")
    page.until("typeof S === 'object' && S.listening && !$('app').hidden")
    visit.say("a page that is still opening claims no lost connection", page.js("S.online === null && !document.querySelector('.banner') && !$('state').textContent"))
    page.slow()
    visit.ready()


def calm(visit):
    visit.ready()
    time.sleep(0.6)
    running = visit.page.js("document.getAnimations().filter((one) => one.playState === 'running').length")
    visit.say("nothing moves for people who switched motion off", running == 0, running)


def moving(visit):
    visit.ready()
    time.sleep(2)
    plain = "document.getAnimations().every((one) => one.effect.getKeyframes().every((frame) => 'transform' in frame && !('left' in frame)))"
    visit.say("only transforms are animated", visit.page.js(plain))
    visit.say("the rotors turn", visit.page.js("document.getAnimations().filter((one) => one.playState === 'running').length") > 4)


def quadros(visit):
    page = visit.page
    visit.ready(7)
    second = "devices.devices[1].fans"
    page.tap("#devices > :nth-child(2)")
    visit.becomes("one tap changes the device", f"S.unit === S.told.devices.devices[1].id && fans()[0].name === S.told.{second}[0].name")
    start, first = visit.told(f"{second}[0].power"), visit.told("devices.devices[0].fans")
    visit.slide(".fan:nth-child(1) .slide", 0.2)
    page.until("!$('dialog').hidden")
    page.tap("#dialog .button:not(.strong)")
    visit.becomes("Cancel leaves the first change unwritten", f"$('dialog').hidden && S.told.{second}[0].power === {start}")
    visit.becomes("and the card shows the old power", f"plates[0].bar.value === {start // 100}")
    visit.slide(".fan:nth-child(1) .slide", 0.2)
    visit.agree("the first change to a device asks before it writes", second)
    visit.becomes("one drag sets a QUADRO fan", f"S.told.{second}[0].power === {start + 2000}")
    visit.slide(".fan:nth-child(1) .slide", 0.1)
    visit.becomes("the next change does not ask again", f"$('dialog').hidden && S.told.{second}[0].power === {start + 3000}")
    visit.back(f"S.told.{second}[0].power === {start + 2000}")
    x, y, width, height = page.box(".fan:nth-child(2) .slide")
    page.drag((x + 30, y + height / 2), (x + 70, y + height / 2))
    visit.becomes("pulling a controlled fan offers to hold it here too", "document.querySelector('.fan:nth-child(2) .hold')")
    held = visit.told(f"{second}[1].power")
    page.tap(".fan:nth-child(2) .hold")
    visit.agree("each output asks once", second)
    visit.becomes("one tap holds a controlled fan", f"S.told.{second}[1].mode === 0")
    visit.back(f"S.told.{second}[1].mode === 2 && S.told.{second}[1].power === {held}")
    visit.view("#/fans/2")
    curve = f"JSON.stringify(S.told.{second}[1].curve)"
    was = json.dumps(page.js(curve))
    x, y, width, height = page.box(".handle")
    page.drag((x + width / 2, y + height / 2), (x + width / 2, y + height / 2 - 24))
    visit.becomes("one drag bends its curve", f"{curve} !== {was}")
    visit.back(f"{curve} === {was}")
    visit.view("#/fans/3")
    target = visit.told(f"{second}[2].target")
    page.tap(".stepper button:last-child")
    visit.becomes("one tap raises its target", f"S.told.{second}[2].target === {target + 50}")
    visit.say("the other QUADRO kept its settings", visit.told("devices.devices[0].fans") == first)
    page.js("location.reload()")
    time.sleep(0.5)
    visit.ready(7)
    visit.becomes("the chosen device and its fan are kept", "S.unit === S.told.devices.devices[1].id && S.page === 'fans' && S.fan === 2")
    visit.view("#/fans/1")
    source = visit.told(f"{second}[0].source")
    visit.still("a mode without a source asks for one first", second, lambda: page.tap(".mode:nth-child(2)"))
    page.tap(".picks .pick:nth-child(2)")
    visit.agree("a new visit asks again", second)
    visit.becomes("one more tap picks it", f"S.told.{second}[0].mode === 1 && S.told.{second}[0].source === 1")
    visit.back(f"S.told.{second}[0].mode === 0 && S.told.{second}[0].source === {source}")


def aquaero(visit):
    page = visit.page
    visit.ready(10)
    fans = "devices.devices[0].fans"
    visit.view("#/fans/3")
    power = visit.told(f"{fans}[2].power")
    page.tap(".stepper button:last-child")
    visit.agree("a preset asks before it changes", fans)
    visit.becomes("one tap raises an aquaero preset", f"S.told.{fans}[2].power === {power + 100}")
    visit.back(f"S.told.{fans}[2].power === {power}")
    visit.say("the page names the outputs that share it", page.js("document.querySelector('.edit').textContent.includes(fans()[2].shared[0])"))
    visit.view("#/fans/1")
    control = visit.told(f"{fans}[0].control")
    page.js("""(() => { const e = document.querySelector('.edit select'); e.value = [...e.options].find((one) => !one.selected).value;
        e.dispatchEvent(new Event('change')); })()""")
    visit.agree("another controller asks too", fans)
    visit.becomes("another controller is chosen from a list", f"S.told.{fans}[0].control !== {control}")
    visit.back(f"S.told.{fans}[0].control === {control}")
    curve = f"JSON.stringify(S.told.{fans}[0].curve)"
    was = json.dumps(page.js(curve))
    x, y, width, height = page.box(".handle")
    page.drag((x + width / 2, y + height / 2), (x + width / 2, y + height / 2 - 12))
    visit.becomes("one drag moves a curve point", f"{curve} !== {was}")
    visit.back(f"{curve} === {was}")


def pumps(visit):
    page = visit.page
    page.until("S.online && S.entered && devices().length === 2 && others().every((one) => one.ready) && !S.asking")
    pump = "devices.devices[0].fans"
    visit.becomes("a fan on its fallback power says so", "document.querySelector('.fan:nth-child(2)').textContent.includes(tr('Fallback power'))")
    visit.view("#/fans/1")
    power = visit.told(f"{pump}[0].power")
    page.tap(".stepper button:last-child")
    visit.agree("the first change to a D5 NEXT asks", pump)
    visit.becomes("one tap raises the pump", f"S.told.{pump}[0].power > {power}")
    raised = visit.told(f"{pump}[0].power")
    for turn in range(2):
        page.tap(".stepper button:first-child")
        visit.agree("a slower pump asks every time", pump)
        visit.becomes("and is written after the answer", f"S.told.{pump}[0].power === {raised - 100 * (turn + 1)}")
    visit.back(f"S.told.{pump}[0].power === {raised - 100}")
    visit.view("#/fans/2")
    mode = visit.told(f"{pump}[1].mode")
    page.tap(".mode:nth-child(1)")
    visit.agree("its fan asks before another mode", pump)
    visit.becomes("one tap changes the mode", f"S.told.{pump}[1].mode === 0")
    visit.back(f"S.told.{pump}[1].mode === {mode}")
    visit.view("#/home")
    power = visit.told(f"{pump}[0].power")
    page.js("setPower(0, 31), setPower(0, 32), 0")
    visit.becomes("two questions wait for each other", "!$('dialog').hidden")
    first = page.js("$('dialog').textContent")
    page.tap("#dialog .button:not(.strong)")
    visit.becomes("the second follows the first", f"!$('dialog').hidden && $('dialog').textContent !== {json.dumps(first)}")
    wanted = 3100 if page.js("$('dialog').textContent.includes('31 %')") else 3200
    page.tap("#dialog .strong")
    visit.becomes("each answer counts for its own change", f"S.told.{pump}[0].power === {wanted}")
    visit.back(f"S.told.{pump}[0].power === {power}")
    visit.view("#/fans/1")
    for key in ("Escape", "Enter"):
        page.js("document.querySelector('#panel-body input[type=range]').focus()")
        page.key("ArrowLeft")
        visit.becomes("the arrow keys ask too", "!$('dialog').hidden")
        time.sleep(1.2)
        if key == "Enter":
            page.js("document.querySelector('#dialog .strong').focus()")
        page.key(key, text="\r" if key == "Enter" else "")
        visit.becomes("and the focus returns to the bar", "$('dialog').hidden && document.activeElement.type === 'range'")
    page.js("document.activeElement.blur()")
    visit.back(f"S.told.{pump}[0].power === {power}")
    visit.view("#/home")
    page.tap("#devices > :nth-child(2)")
    fan = "devices.devices[1].fans"
    visit.becomes("the aquastream XT is one tap away", "S.unit === S.told.devices.devices[1].id")
    visit.view("#/fans/1")
    power = visit.told(f"{fan}[0].power")
    page.tap(".stepper button:last-child")
    visit.agree("its fan asks first", fan)
    visit.becomes("one tap raises it", f"S.told.{fan}[0].power > {power}")
    visit.back(f"S.told.{fan}[0].power === {power}")
    visit.view("#/fans/2")
    visit.say("its pump can only be read", page.js("!document.querySelector('.edit input') && document.querySelector('.edit .note').textContent"))


def unplugged(visit):
    page, server = visit.page, visit.live.server
    visit.ready(8)
    all_of_them = server.only
    page.js("chooseDevice(S.told.devices.devices.find((one) => one.name === 'D5 NEXT').id)")
    visit.becomes("the D5 NEXT is shown", "fans().length === 2")
    server.only = ("QUADRO",)
    page.js("S.stop.abort()")
    visit.becomes("a device that goes away is named", "document.querySelector('.banner.problem') && S.told.devices.devices.length === 1", 8)
    visit.becomes("another one is shown after a while", "S.unit === '' && !document.querySelector('.banner.problem')", 14)
    server.only = all_of_them
    page.js("S.stop.abort()")
    visit.becomes("the page stays with it when the first is back", "S.unit === '' && S.told.devices.devices.length > 1", 8)
    visit.say("whose button is one tap away", page.js("[...$('devices').children].some((one) => one.textContent.includes('D5 NEXT'))"))
    page.js("location.reload()")
    time.sleep(0.5)
    visit.becomes("and which a new visit shows again", "S.unit && fans().length === 2 && fans()[0].pump", 8)


def everything(visit):
    page = visit.page
    visit.ready(8)
    count = page.js("devices().length")
    visit.say("every device has its button", count > 10 and page.js("$('devices').children.length") == count, count)
    for at in range(count):
        page.tap(f"#devices > :nth-child({at + 1})")
        visit.becomes(f"device {at + 1} answers one tap", f"S.unit === devices()[{at}].id && $('fans').children.length + S.told.live.host.length > 0")
        visit.say(f"device {at + 1} shows a value", page.js("/\\d/.test(document.querySelector('#devices [aria-checked=true] b').textContent)"))
        same = "document.querySelector('#devices [aria-checked=true] b').textContent.startsWith(glass.degrees.textContent)"
        visit.say(f"device {at + 1} shows the same value in the glass and on its button", page.js(same))
        visit.fits(("#/home", "#/fans/1", "#/readings"))
        page.js("location.hash = '#/home'")
    page.js("chooseDevice(S.told.devices.devices.find((one) => one.name === 'QUADRO').id)")
    visit.say("an alarm of the OCTO shows beside every device", page.js("""(() => { S.topics.live = { ...S.topics.live, alarms: ["Pump"] }; draw();
        return document.querySelector(".banner.problem").textContent.includes("Pump") && Boolean(document.querySelector("#devices > :nth-child(1) .icon")); })()"""))
    visit.say("an output without a reading is not called 0 %", page.js("""(() => { S.topics.live = { ...S.topics.live, host: S.topics.live.host.map(() => "") }; draw();
        return plates[0].percent.textContent === NOTHING; })()"""))
    page.tap("#devices > :nth-child(1)")
    visit.becomes("the OCTO keeps Quieter and Cooler", "S.unit === '' && !$('trim').hidden")
    visit.view("#/readings")
    visit.say("the alarm state can feed a sensor and is no reading of its own", page.js("""S.topics.sources.sources.some((one) => one.offered && one.id === "state/octo/alarm")
        && ![...document.querySelectorAll(".reading-row .row-name")].some((one) => one.textContent === "Alarm state")"""))
    page.js("chooseDevice(S.told.devices.devices.find((one) => one.name === 'QUADRO').id)")
    visit.view("#/fans/1")
    octo, quadro = visit.told("fans.fans[0].power"), page.js("S.unit")
    page.js("(() => { const e = document.querySelector('.number.big'); e.focus(); e.select(); })()")
    page.call("Input.insertText", {"text": "77"})
    page.js("document.querySelector('#devices > :nth-child(1)').click()")
    visit.becomes("a typed value stays with its device", "S.unit === '' && !$('dialog').hidden && $('dialog').textContent.includes('QUADRO')")
    page.tap("#dialog .strong")
    visit.becomes("and is written there", f"S.told.devices.devices.find((one) => one.id === {json.dumps(quadro)}).fans[0].power === 7700"
                  f" && S.told.fans.fans[0].power === {octo}")


def pressure(visit):
    page = visit.page
    page.until("S.online && S.entered && devices().length === 1")
    visit.becomes("a LEAKSHIELD shows its pressure", "glass.unit.textContent === 'mbar' && glass.name.textContent === parts(S.unit)[0].name")
    visit.becomes("and its fill level as the water", "Math.abs(parseFloat(glass.seas[0].style.transform.slice(11)) + amount(reading(S.unit + 'level')) - 100) < 0.1")
    visit.say("there is no tab for fans", page.js("![...document.querySelectorAll('#tabs > *')][0].getBoundingClientRect().width"))
    visit.fits(("#/home", "#/readings", "#/profiles"))


def nothing(visit):
    page = visit.page
    page.until("S.online && S.entered && S.told.devices")
    visit.becomes("the page says that no device is there", "document.querySelector('.banner.problem')")
    page.tap("#profiles > :nth-child(3)")
    visit.becomes("profiles still switch", "S.told.global.active === 3")
    visit.slide("#inputs > :first-child .slide", 0.3)
    visit.becomes("and input values still move", "S.told.live.inputs[0] > 40")
    visit.fits(("#/home", "#/fans/1", "#/readings", "#/profiles"))


LINES = {
    "phone": [(signing, "phone"), (everyday, "phone"), (editing, "phone")],
    "small": [(touching, "small"), (holding, "small"), (cut_off, "small"), (everyday, "small")],
    "bars": [(everyday, "bars"), (holding, "bars"), (editing, "bars")],
    "why": [(explaining, "phone"), (explaining, "laptop")],
    "laptop": [(everyday, "laptop"), (editing, "laptop"), (holding, "laptop"), (keyboard, "laptop"), (moving, "laptop"), (calm, "laptop")],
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
            visit = Visit(chrome, live, size, still=steps is calm)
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
