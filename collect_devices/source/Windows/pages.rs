#![expect(unsafe_code, reason = "Windows offers UI Automation as COM calls")]

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::Duration;

use coldplate_i18n::{tr, tr_later, trf};
use serde_json::{Map, Value};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::{
    CUIAutomation8, IUIAutomation, IUIAutomationCacheRequest, IUIAutomationElement,
    IUIAutomationScrollPattern, IUIAutomationSelectionItemPattern, TreeScope, TreeScope_Children,
    TreeScope_Descendants, TreeScope_Subtree, UIA_AutomationIdPropertyId,
    UIA_BoundingRectanglePropertyId, UIA_CONTROLTYPE_ID, UIA_ClassNamePropertyId,
    UIA_ControlTypePropertyId, UIA_IsEnabledPropertyId, UIA_IsOffscreenPropertyId,
    UIA_NamePropertyId, UIA_PROPERTY_ID, UIA_RangeValueMaximumPropertyId,
    UIA_RangeValueMinimumPropertyId, UIA_RangeValueSmallChangePropertyId,
    UIA_RangeValueValuePropertyId, UIA_ScrollPatternId, UIA_SelectionItemIsSelectedPropertyId,
    UIA_SelectionItemPatternId, UIA_ToggleToggleStatePropertyId, UIA_ValueValuePropertyId,
};
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_MOUSE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_VIRTUALDESK, MOUSEINPUT, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetCursorPos, GetForegroundWindow, GetSystemMetrics, GetWindowPlacement,
    SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_SHOWMAXIMIZED,
    SetCursorPos, SetForegroundWindow, SetWindowPlacement, ShowWindow, WINDOWPLACEMENT,
    WindowFromPoint,
};

use super::Vendor;
use crate::copy::compared;
use crate::outline::{Area, Row, Sheet, View, below, chosen, label, outline};
use crate::record::{Missing, Recording};

const FILE: &str = "pages.jsonl";
const WINDOW: &str = "myPage";
const DEVICES: &str = "deviceNavigation";
const CONTENT: &str = "contentScroll";
const SYSTEM: &str = "systemPage";
const LISTS: [&str; 2] = ["sensor_selector", "FanSelection"];
const PAUSE: Duration = Duration::from_millis(250);
const SETTLED: Duration = Duration::from_secs(4);

enum Halt {
    Stopped,
    NotOpen,
    Covered,
    Closed,
    Silent(String),
    Changed(String),
}

impl Halt {
    fn text(&self) -> String {
        match self {
            Self::Stopped => tr("Reading the pages was stopped."),
            Self::NotOpen => tr(
                "The Windows software is not open, or it runs as administrator. Open it as usual, then try again.",
            ),
            Self::Covered => tr(
                "Something lies over the device list of the Windows software. Close its open dialogs, leave its window in front, then try again.",
            ),
            Self::Closed => tr(
                "The Windows software was closed or no longer shows its pages. Open it, then try again.",
            ),
            Self::Silent(device) => trf(
                "{0} does not answer any more. Check its cable, then try again.",
                &[device],
            ),
            Self::Changed(device) => trf(
                "A setting of {0} changed while its pages were read, so this reading is not used. Check the settings in the Windows software.",
                &[device],
            ),
        }
    }

    fn why(&self) -> &'static str {
        match self {
            Self::Stopped => tr_later("reading them was stopped"),
            Self::NotOpen => tr_later("the software was not open"),
            Self::Covered => tr_later("something lay over the software"),
            Self::Closed => tr_later("the software was closed"),
            Self::Silent(_) => tr_later("the device did not answer"),
            Self::Changed(_) => tr_later("a setting changed while they were read"),
        }
    }
}

struct Com;

impl Com {
    fn start() -> Option<Self> {
        // SAFETY: Drop undoes this on the same thread.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .is_ok()
            .then_some(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: `start` succeeded on this thread, and `run` drops its COM objects first.
        unsafe { CoUninitialize() };
    }
}

struct Front {
    handle: HWND,
    placement: WINDOWPLACEMENT,
    before: HWND,
}

impl Front {
    fn bring(handle: HWND) -> Option<Self> {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        // SAFETY: `placement` holds its own length and outlives the call.
        unsafe { GetWindowPlacement(handle, &mut placement) }.ok()?;
        let front = Self {
            handle,
            placement,
            // SAFETY: the call takes nothing.
            before: unsafe { GetForegroundWindow() },
        };
        // SAFETY: a window that is gone only makes these calls fail.
        let _ = unsafe {
            (
                ShowWindow(handle, SW_SHOWMAXIMIZED),
                SetForegroundWindow(handle),
            )
        };
        Some(front)
    }
}

impl Drop for Front {
    fn drop(&mut self) {
        // SAFETY: `placement` came from this window. A window that is gone only fails.
        let _ = unsafe { SetWindowPlacement(self.handle, &self.placement) };
        // SAFETY: as above.
        let _ = unsafe { SetForegroundWindow(self.before) };
    }
}

fn kind_of(kind: UIA_CONTROLTYPE_ID) -> &'static str {
    match kind.0 {
        50000 => "Button",
        50002 => "CheckBox",
        50003 => "ComboBox",
        50004 => "Edit",
        50007 => "ListItem",
        50008 => "List",
        50013 => "RadioButton",
        50014 => "ScrollBar",
        50015 => "Slider",
        50019 => "TabItem",
        50020 => "Text",
        50025 => "Custom",
        50029 => "DataItem",
        _ => "",
    }
}

#[derive(Default)]
struct Shot {
    rows: Vec<Row>,
    elements: Vec<IUIAutomationElement>,
}

impl Shot {
    fn of(&self, id: &str) -> Option<usize> {
        self.rows.iter().position(|row| row.id == id)
    }
}

struct Page {
    name: String,
    id: String,
    text: IUIAutomationElement,
}

struct Entry {
    name: String,
    text: IUIAutomationElement,
    pages: Vec<Page>,
}

struct Software<'a> {
    ui: IUIAutomation,
    tree: IUIAutomationCacheRequest,
    window: IUIAutomationElement,
    handle: HWND,
    origin: POINT,
    scale: f64,
    stop: &'a AtomicBool,
}

fn within(area: &RECT, point: POINT) -> bool {
    (area.left..area.right).contains(&point.x) && (area.top..area.bottom).contains(&point.y)
}

fn find(
    ui: &IUIAutomation,
    from: &IUIAutomationElement,
    scope: TreeScope,
    id: &str,
) -> Option<Vec<IUIAutomationElement>> {
    // SAFETY: COM runs on this thread and the elements are alive.
    unsafe {
        let wanted = ui
            .CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from(id))
            .ok()?;
        let every = ui.CreateCacheRequest().ok()?;
        every.SetTreeFilter(&ui.RawViewCondition().ok()?).ok()?;
        let found = from.FindAllBuildCache(scope, &wanted, &every).ok()?;
        (0..found.Length().ok()?)
            .map(|n| found.GetElement(n).ok())
            .collect()
    }
}

fn frame(element: &IUIAutomationElement) -> Option<RECT> {
    // SAFETY: COM runs on this thread and the element is alive.
    let area = unsafe { element.CurrentBoundingRectangle() }.ok()?;
    (area.right > area.left && area.bottom > area.top).then_some(area)
}

impl<'a> Software<'a> {
    fn open(stop: &'a AtomicBool) -> Result<Self, Halt> {
        for _ in 0..12 {
            if let Some(found) = Self::attach(stop) {
                return Ok(found);
            }
            if stop.load(Ordering::Relaxed) {
                return Err(Halt::Stopped);
            }
            sleep(PAUSE);
        }
        Err(Halt::NotOpen)
    }

    fn attach(stop: &'a AtomicBool) -> Option<Self> {
        // SAFETY: COM runs on this thread. The values are read by the calls only.
        let (ui, tree, root) = unsafe {
            let ui: IUIAutomation =
                CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER).ok()?;
            let tree = ui.CreateCacheRequest().ok()?;
            tree.SetTreeScope(TreeScope_Subtree).ok()?;
            tree.SetTreeFilter(&ui.RawViewCondition().ok()?).ok()?;
            for property in [
                UIA_NamePropertyId,
                UIA_ClassNamePropertyId,
                UIA_AutomationIdPropertyId,
                UIA_ControlTypePropertyId,
                UIA_IsEnabledPropertyId,
                UIA_IsOffscreenPropertyId,
                UIA_BoundingRectanglePropertyId,
                UIA_ValueValuePropertyId,
                UIA_ToggleToggleStatePropertyId,
                UIA_SelectionItemIsSelectedPropertyId,
                UIA_RangeValueMinimumPropertyId,
                UIA_RangeValueValuePropertyId,
                UIA_RangeValueMaximumPropertyId,
                UIA_RangeValueSmallChangePropertyId,
            ] {
                tree.AddProperty(property).ok()?;
            }
            let root = ui.GetRootElement().ok()?;
            (ui, tree, root)
        };
        let window = find(&ui, &root, TreeScope_Children, WINDOW)?
            .into_iter()
            .find(|window| {
                find(&ui, window, TreeScope_Descendants, DEVICES).is_some_and(|f| !f.is_empty())
            })?;
        // SAFETY: COM runs on this thread and the element is alive.
        let handle = unsafe { window.CurrentNativeWindowHandle() }.ok()?;
        Some(Self {
            ui,
            tree,
            window,
            handle,
            origin: POINT::default(),
            scale: 1.,
            stop,
        })
    }

    fn measure(&mut self) {
        let mut monitor = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        // SAFETY: `monitor` holds its own length and outlives the calls.
        let dpi = unsafe {
            let screen = MonitorFromWindow(self.handle, MONITOR_DEFAULTTONEAREST);
            let _ = GetMonitorInfoW(screen, &mut monitor);
            GetDpiForWindow(self.handle)
        };
        self.origin = POINT {
            x: monitor.rcMonitor.left,
            y: monitor.rcMonitor.top,
        };
        self.scale = f64::from(dpi.max(96)) / 96.;
    }

    fn wait(&self, time: Duration) -> Result<(), Halt> {
        let mut left = time;
        while !self.stop.load(Ordering::Relaxed) {
            let part = left.min(PAUSE);
            if part.is_zero() {
                return Ok(());
            }
            sleep(part);
            left -= part;
        }
        Err(Halt::Stopped)
    }

    fn find(&self, id: &str) -> Option<IUIAutomationElement> {
        find(&self.ui, &self.window, TreeScope_Descendants, id)?
            .into_iter()
            .next()
    }

    fn area(&self, area: RECT) -> Option<Area> {
        let scaled = |value: i32| (f64::from(value) / self.scale).round() as i32;
        (area.right > area.left && area.bottom > area.top).then(|| Area {
            x: scaled(area.left - self.origin.x),
            y: scaled(area.top - self.origin.y),
            width: scaled(area.right - area.left),
            height: scaled(area.bottom - area.top),
        })
    }

    fn row(&self, element: &IUIAutomationElement, depth: usize) -> windows::core::Result<Row> {
        let value = |property: UIA_PROPERTY_ID| {
            // SAFETY: COM runs on this thread, and `tree` asked for this property.
            unsafe { element.GetCachedPropertyValueEx(property, true) }.ok()
        };
        let number = |property| value(property).and_then(|value| f64::try_from(&value).ok());
        // SAFETY: COM runs on this thread, and `tree` asked for every property read here.
        let mut row = unsafe {
            Row {
                depth,
                kind: kind_of(element.CachedControlType()?),
                class: element.CachedClassName()?.to_string(),
                id: element.CachedAutomationId()?.to_string(),
                name: element.CachedName()?.to_string(),
                on: element.CachedIsEnabled()?.as_bool(),
                hidden: element.CachedIsOffscreen()?.as_bool(),
                area: self.area(element.CachedBoundingRectangle()?),
                ..Row::default()
            }
        };
        if row.area.is_none() {
            return Ok(row);
        }
        match row.kind {
            "Edit" => {
                row.value = value(UIA_ValueValuePropertyId)
                    .and_then(|value| windows::core::BSTR::try_from(&value).ok())
                    .map(|value| value.to_string());
            }
            "Slider" | "ScrollBar" => {
                row.range = [
                    UIA_RangeValueMinimumPropertyId,
                    UIA_RangeValueValuePropertyId,
                    UIA_RangeValueMaximumPropertyId,
                    UIA_RangeValueSmallChangePropertyId,
                ]
                .into_iter()
                .map(number)
                .collect::<Option<Vec<_>>>()
                .and_then(|range| range.try_into().ok());
            }
            "Button" | "CheckBox" => {
                row.toggle = value(UIA_ToggleToggleStatePropertyId)
                    .and_then(|value| i32::try_from(&value).ok())
                    .map(|state| match state {
                        0 => "Off",
                        1 => "On",
                        _ => "Indeterminate",
                    });
            }
            "RadioButton" | "ListItem" | "TabItem" => {
                row.selected = value(UIA_SelectionItemIsSelectedPropertyId)
                    .and_then(|value| bool::try_from(&value).ok());
            }
            _ => {}
        }
        Ok(row)
    }

    fn add(
        &self,
        element: IUIAutomationElement,
        depth: usize,
        shot: &mut Shot,
    ) -> windows::core::Result<()> {
        shot.rows.push(self.row(&element, depth)?);
        // SAFETY: COM runs on this thread, and `tree` kept the children.
        let children = unsafe { element.GetCachedChildren() };
        shot.elements.push(element);
        if let Ok(children) = children {
            // SAFETY: as above.
            for n in 0..unsafe { children.Length()? } {
                // SAFETY: as above, and `n` is below the length.
                self.add(unsafe { children.GetElement(n)? }, depth + 1, shot)?;
            }
        }
        Ok(())
    }

    fn look(&self, id: &str) -> Result<Shot, Halt> {
        for _ in 0..12 {
            if let Some(element) = self.find(id)
                // SAFETY: COM runs on this thread and the element is alive.
                && let Ok(whole) = unsafe { element.BuildUpdatedCache(&self.tree) }
            {
                let mut shot = Shot::default();
                if self.add(whole, 0, &mut shot).is_ok() {
                    return Ok(shot);
                }
            }
            self.wait(PAUSE)?;
        }
        Err(Halt::Closed)
    }

    fn steady(&self) -> Result<Shot, Halt> {
        let mut last = self.look(CONTENT)?;
        for _ in 0..12 {
            self.wait(PAUSE)?;
            let now = self.look(CONTENT)?;
            if now.rows.len() == last.rows.len() {
                return Ok(now);
            }
            last = now;
        }
        Ok(last)
    }

    fn devices(&self) -> Result<Vec<Entry>, Halt> {
        let shot = self.look(DEVICES)?;
        let word = |at: usize| {
            let inside = below(&shot.rows, at);
            let text = inside
                .iter()
                .position(|row| row.kind == "Text" && !row.name.trim().is_empty())?;
            Some((
                label(&inside[text], &[]),
                shot.elements[at + 1 + text].clone(),
            ))
        };
        let mut found = vec![];
        for (at, row) in shot.rows.iter().enumerate() {
            let Some(area) = row.area.filter(|_| row.class == "NavigationDevice") else {
                continue;
            };
            let Some((name, text)) = word(at) else {
                continue;
            };
            let inside = below(&shot.rows, at);
            let mut pages = vec![];
            let unfolded = |row: &Row| row.area.is_some_and(|list| list.y + 8 < area.bottom());
            if let Some(list) = inside
                .iter()
                .position(|row| row.id == "pages" && unfolded(row))
            {
                let list = at + 1 + list;
                let depth = shot.rows[list].depth + 1;
                for (n, page) in below(&shot.rows, list).iter().enumerate() {
                    if page.depth == depth
                        && page.kind == "DataItem"
                        && let Some((name, text)) = word(list + 1 + n)
                    {
                        pages.push(Page {
                            name,
                            id: page.id.clone(),
                            text,
                        });
                    }
                }
            }
            found.push(Entry { name, text, pages });
        }
        Ok(found)
    }

    fn scroller(&self, element: &IUIAutomationElement) -> Option<IUIAutomationScrollPattern> {
        // SAFETY: COM runs on this thread and the elements are alive.
        unsafe {
            let walker = self.ui.RawViewWalker().ok()?;
            let mut element = walker.GetParentElement(element).ok()?;
            loop {
                if let Ok(scroll) =
                    element.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
                    && scroll
                        .CurrentVerticallyScrollable()
                        .is_ok_and(|can| can.as_bool())
                {
                    return Some(scroll);
                }
                if self
                    .ui
                    .CompareElements(&element, &self.window)
                    .ok()?
                    .as_bool()
                {
                    return None;
                }
                element = walker.GetParentElement(&element).ok()?;
            }
        }
    }

    fn in_view(&self, text: &IUIAutomationElement) -> Option<POINT> {
        // SAFETY: COM runs on this thread and the element is alive.
        let hidden = unsafe { text.CurrentIsOffscreen() }.ok()?;
        let area = frame(text)?;
        let point = POINT {
            x: area.left + ((area.right - area.left) / 2).min((8. * self.scale) as i32),
            y: area.top + (area.bottom - area.top) / 2,
        };
        (!hidden.as_bool() && within(&frame(&self.window)?, point)).then_some(point)
    }

    fn free(&self, text: &IUIAutomationElement, point: POINT) -> bool {
        let content = self.find(CONTENT).and_then(|content| frame(&content));
        if content.is_some_and(|area| within(&area, point)) {
            return false;
        }
        // SAFETY: plain values go in, and a window that is gone gives another handle.
        if unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) } != self.handle {
            return false;
        }
        // SAFETY: COM runs on this thread and the elements are alive.
        unsafe {
            let Ok(top) = self.ui.ElementFromPoint(point) else {
                return false;
            };
            self.ui
                .CompareElements(&top, text)
                .is_ok_and(|same| same.as_bool())
                || frame(&top).is_none_or(|area| !within(&area, point))
        }
    }

    fn click(&self, text: &IUIAutomationElement) -> Result<(), Halt> {
        // SAFETY: a window that is gone only makes the call fail.
        let _ = unsafe { SetForegroundWindow(self.handle) };
        self.wait(PAUSE)?;
        let mut point = self.in_view(text);
        if point.is_none()
            && let Some(scroll) = self.scroller(text)
        {
            for tenth in 0..=10 {
                // SAFETY: COM runs on this thread. -1 leaves the other direction alone.
                let _ = unsafe { scroll.SetScrollPercent(-1., f64::from(tenth) * 10.) };
                self.wait(PAUSE)?;
                point = self.in_view(text);
                if point.is_some() {
                    break;
                }
            }
        }
        let point = point
            .filter(|&point| self.free(text, point))
            .ok_or(Halt::Covered)?;
        let mut before = POINT::default();
        // SAFETY: `before` outlives the call.
        let _ = unsafe { GetCursorPos(&mut before) };
        // SAFETY: plain values go in and come out.
        let (left, top, width, height) = unsafe {
            (
                GetSystemMetrics(SM_XVIRTUALSCREEN),
                GetSystemMetrics(SM_YVIRTUALSCREEN),
                GetSystemMetrics(SM_CXVIRTUALSCREEN),
                GetSystemMetrics(SM_CYVIRTUALSCREEN),
            )
        };
        let absolute = |at: i32, size: i32| {
            i32::try_from((i64::from(at) * 65536 + 32768) / i64::from(size.max(1))).unwrap_or(0)
        };
        let step = |button: MOUSE_EVENT_FLAGS| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: absolute(point.x - left, width),
                    dy: absolute(point.y - top, height),
                    dwFlags: MOUSEEVENTF_MOVE
                        | MOUSEEVENTF_ABSOLUTE
                        | MOUSEEVENTF_VIRTUALDESK
                        | button,
                    ..Default::default()
                },
            },
        };
        let steps = [
            step(MOUSE_EVENT_FLAGS(0)),
            step(MOUSEEVENTF_LEFTDOWN),
            step(MOUSEEVENTF_LEFTUP),
        ];
        // SAFETY: the binding passes the number of `steps`, and the size is that of one.
        let sent = unsafe { SendInput(&steps, size_of::<INPUT>() as i32) };
        self.wait(PAUSE)?;
        // SAFETY: plain values go in.
        let _ = unsafe { SetCursorPos(before.x, before.y) };
        if sent == 3 {
            Ok(())
        } else {
            Err(Halt::Covered)
        }
    }

    fn shown(&self) -> Option<IUIAutomationElement> {
        let content = self.find(CONTENT)?;
        // SAFETY: COM runs on this thread and the element is alive.
        unsafe {
            self.ui
                .RawViewWalker()
                .ok()?
                .GetFirstChildElement(&content)
                .ok()
        }
    }

    fn visit(&self, text: &IUIAutomationElement) -> Result<bool, Halt> {
        let old = self.shown();
        self.click(text)?;
        for _ in 0..16 {
            if let Some(new) = self.shown()
                && old.as_ref().is_none_or(|old| {
                    // SAFETY: COM runs on this thread. An element that is gone only fails.
                    unsafe { self.ui.CompareElements(old, &new) }.is_ok_and(|same| !same.as_bool())
                })
            {
                return Ok(true);
            }
            self.wait(PAUSE)?;
        }
        Ok(false)
    }

    fn view(&self, shot: &Shot) -> Option<View> {
        let frame = shot.rows.first()?.area?;
        let edge = frame.right() - 26..frame.right();
        let bar = shot.rows.iter().rev().find_map(|row| {
            let area = row.area?;
            (row.class == "ScrollBar" && edge.contains(&area.x) && area.height > 200)
                .then_some(row.range?)
        });
        let [_, scrolled, extent, _] = bar.unwrap_or_default();
        Some(View {
            frame,
            scrolled: scrolled.round() as i32,
            extent: extent.round() as i32,
        })
    }

    fn scroll(&self, view: &View, to: i32) -> Result<(), Halt> {
        let percent = (f64::from(to) / f64::from(view.extent.max(1)) * 100.).clamp(0., 100.);
        let content = self.find(CONTENT).ok_or(Halt::Closed)?;
        // SAFETY: COM runs on this thread. -1 leaves the other direction alone.
        unsafe {
            if let Ok(scroll) =
                content.GetCurrentPatternAs::<IUIAutomationScrollPattern>(UIA_ScrollPatternId)
            {
                let _ = scroll.SetScrollPercent(-1., percent);
            }
        }
        self.wait(PAUSE)
    }

    fn layout(&self) -> Result<(Vec<Value>, Shot), Halt> {
        let mut shot = self.steady()?;
        let mut sheet = Sheet::default();
        let mut view = self.view(&shot).ok_or(Halt::Closed)?;
        for _ in 0..40 {
            sheet.look(&shot.rows, &view);
            if view.scrolled >= view.extent - 1 {
                break;
            }
            self.scroll(&view, view.scrolled + (view.frame.height - 124).max(100))?;
            shot = self.look(CONTENT)?;
            view = self.view(&shot).ok_or(Halt::Closed)?;
        }
        let lines = outline(&sheet.whole(&shot.rows, &view));
        if view.scrolled > 0 {
            self.scroll(&view, 0)?;
        }
        Ok((lines, shot))
    }

    fn choose(&self, list: &str, n: usize) -> Result<bool, Halt> {
        let shot = self.look(CONTENT)?;
        let Some((entry, _)) = entries(&shot, list).into_iter().nth(n) else {
            return Ok(false);
        };
        // SAFETY: COM runs on this thread and the element is alive.
        let done = unsafe {
            shot.elements[entry]
                .GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(
                    UIA_SelectionItemPatternId,
                )
                .and_then(|entry| entry.Select())
        };
        self.wait(PAUSE)?;
        Ok(done.is_ok())
    }

    fn page(&self, name: &str, missing: &mut Vec<Missing>) -> Result<Vec<Value>, Halt> {
        let (lines, shot) = self.layout()?;
        let mut left = |what: String, why: &str| {
            missing.push(Missing {
                what,
                why: why.into(),
            });
        };
        if shot.rows.iter().any(|row| row.class == "LedTimelineItem") {
            left(
                format!("pages.jsonl: other entries of {name}"),
                tr_later("only the entry the software showed was read"),
            );
        }
        for (at, row) in shot.rows.iter().enumerate() {
            let several = || {
                let inside = below(&shot.rows, at).iter();
                inside.filter(|row| row.selected.is_some()).count() > 1
            };
            if row.kind == "List" && !LISTS.contains(&row.id.as_str()) && several() {
                left(
                    format!("pages.jsonl: other entries of {} in {name}", row.id),
                    tr_later("only the entry the software showed was read"),
                );
            }
        }
        let list = LISTS.into_iter().find(|id| shot.of(id).is_some());
        let own = list.map(|list| entries(&shot, list)).unwrap_or_default();
        let Some(list) = list.filter(|_| own.len() > 1) else {
            let mut found = vec![head(name, chosen(&lines))];
            found.extend(lines);
            return Ok(found);
        };
        let mut found = vec![];
        for n in 0..own.len() {
            if !self.choose(list, n)? {
                left(
                    format!("pages.jsonl: entry {} of {name}", n + 1),
                    tr_later("the software did not show it"),
                );
                continue;
            }
            let (lines, _) = self.layout()?;
            found.push(head(name, chosen(&lines)));
            found.extend(lines);
        }
        if let Some(first) = own.iter().position(|&(_, selected)| selected) {
            self.choose(list, first)?;
        }
        Ok(found)
    }

    fn text_of(&self, id: &str) -> Option<String> {
        // SAFETY: COM runs on this thread and the element is alive.
        let name = unsafe { self.find(id)?.CurrentName() }.ok()?.to_string();
        Some(name.trim().to_owned()).filter(|name| !name.is_empty())
    }
}

fn head(page: &str, of: &str) -> Value {
    let mut head = Map::new();
    head.insert("page".into(), page.into());
    if !of.is_empty() {
        head.insert("of".into(), of.into());
    }
    Value::Object(head)
}

fn entries(shot: &Shot, list: &str) -> Vec<(usize, bool)> {
    let Some(at) = shot.of(list).filter(|_| LISTS.contains(&list)) else {
        return vec![];
    };
    let depth = shot.rows[at].depth + 1;
    below(&shot.rows, at)
        .iter()
        .enumerate()
        .filter(|(_, row)| row.depth == depth && row.kind == "ListItem")
        .filter_map(|(n, row)| Some((at + 1 + n, row.selected?)))
        .collect()
}

struct Kept {
    device: Vendor,
    reports: Vec<(u8, Vec<u8>)>,
}

impl Kept {
    fn of(recording: &Recording) -> Option<Self> {
        let device = super::vendor(&recording.key)?;
        let read = |id: u8| device.report(id).ok();
        let reports: Vec<_> = compared(recording)
            .into_iter()
            .filter_map(|id| Some((id, read(id)?)))
            .filter(|(id, report)| read(*id).as_ref() == Some(report))
            .collect();
        (!reports.is_empty()).then_some(Self { device, reports })
    }

    fn check(&self, name: &str) -> Result<(), Halt> {
        for (id, report) in &self.reports {
            match (0..3).find_map(|_| self.device.report(*id).ok()) {
                Some(now) if now == *report => {}
                Some(_) => return Err(Halt::Changed(name.into())),
                None => return Err(Halt::Silent(name.into())),
            }
        }
        Ok(())
    }
}

fn digits(serial: &str) -> Vec<u32> {
    serial
        .split('-')
        .filter_map(|part| part.trim().parse().ok())
        .collect()
}

pub(super) fn read(
    recordings: &mut [Recording],
    stop: &AtomicBool,
    tell: &mut (dyn FnMut(String) + Send),
) -> Result<(), String> {
    for recording in recordings.iter_mut().filter(|r| r.pages.is_none()) {
        recording
            .missing
            .retain(|missing| !missing.what.starts_with(FILE));
    }
    let mut problems = vec![];
    let done = std::thread::scope(|scope| {
        scope
            .spawn(|| run(recordings, stop, tell, &mut problems))
            .join()
            .unwrap_or(Err(Halt::Closed))
    });
    let why = match &done {
        Ok(()) => tr_later("the software did not show this device"),
        Err(halt) => halt.why(),
    };
    for recording in recordings {
        if recording.pages.is_none() && recording.missing.iter().all(|m| m.what != FILE) {
            recording.missing.push(Missing {
                what: FILE.into(),
                why: why.into(),
            });
        }
    }
    problems.extend(done.err().map(|halt| halt.text()));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join("\n"))
    }
}

fn run(
    recordings: &mut [Recording],
    stop: &AtomicBool,
    tell: &mut dyn FnMut(String),
    problems: &mut Vec<String>,
) -> Result<(), Halt> {
    let _com = Com::start().ok_or(Halt::NotOpen)?;
    // SAFETY: a plain value goes in. It holds for this thread only.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    let mut software = Software::open(stop)?;
    let _front = Front::bring(software.handle).ok_or(Halt::NotOpen)?;
    software.wait(PAUSE * 4)?;
    software.measure();
    let version = software.text_of("PART_VersionInfo").unwrap_or_default();
    let version = version
        .split_whitespace()
        .last()
        .unwrap_or_default()
        .to_owned();
    let count = software.devices()?.len();
    for n in 0..count {
        if recordings.iter().all(|recording| recording.pages.is_some()) {
            break;
        }
        let mut entry = software.devices()?.into_iter().nth(n).ok_or(Halt::Closed)?;
        if entry.pages.is_empty() {
            software.click(&entry.text)?;
            software.wait(PAUSE * 6)?;
            entry = software.devices()?.into_iter().nth(n).ok_or(Halt::Closed)?;
        }
        let Some(system) = entry.pages.iter().find(|page| page.id == SYSTEM) else {
            continue;
        };
        if let Some(first) = entry.pages.iter().find(|page| page.id != SYSTEM) {
            software.visit(&first.text)?;
        }
        if !software.visit(&system.text)? && entry.pages.len() > 1 {
            continue;
        }
        software.steady()?;
        let serial = software
            .text_of("deviceserial")
            .map(|serial| digits(&serial));
        let alone = count == 1 && recordings.len() == 1;
        let Some(recording) = recordings.iter_mut().find(|recording| {
            recording.pages.is_none()
                && match &serial {
                    Some(serial) => digits(&recording.serial) == *serial,
                    None => alone,
                }
        }) else {
            continue;
        };
        recording.software.clone_from(&version);
        match device(&software, &entry, recording, tell) {
            Err(halt @ (Halt::Silent(_) | Halt::Changed(_))) => {
                recording.missing.push(Missing {
                    what: FILE.into(),
                    why: halt.why().into(),
                });
                problems.push(halt.text());
            }
            done => done?,
        }
    }
    Ok(())
}

fn device(
    software: &Software,
    entry: &Entry,
    recording: &mut Recording,
    tell: &mut dyn FnMut(String),
) -> Result<(), Halt> {
    let Some(kept) = Kept::of(recording) else {
        recording.missing.push(Missing {
            what: FILE.into(),
            why: tr_later("no steady report shows whether reading them changes a setting").into(),
        });
        return Ok(());
    };
    let mut pages = vec![];
    let mut missing = vec![Missing {
        what: "pages.jsonl: dialogs, menus and choices".into(),
        why: tr_later("opening them could change a setting").into(),
    }];
    for page in &entry.pages {
        tell(trf(
            "Reading the page {0} of {1}…",
            &[&page.name, &entry.name],
        ));
        if software.visit(&page.text)? || entry.pages.len() == 1 {
            pages.extend(software.page(&page.name, &mut missing)?);
        } else {
            missing.push(Missing {
                what: format!("pages.jsonl: {}", page.name),
                why: tr_later("the software did not open it").into(),
            });
        }
        kept.check(&entry.name)?;
    }
    software.wait(SETTLED)?;
    kept.check(&entry.name)?;
    recording.missing.append(&mut missing);
    recording.pages = Some(pages);
    Ok(())
}
