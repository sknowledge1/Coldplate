use std::cell::RefCell;
use std::rc::Rc;

use coldplate_ipc::i18n::tr;
use slint::ComponentHandle;

use super::super::Controller;
use super::super::props::{number_row, switch_row, sync_props};
use crate::Pages;
use crate::pages::model::Element;

const LEFT: i32 = 1;
const TOP: i32 = 2;
const RIGHT: i32 = 4;
const BOTTOM: i32 = 8;
const PASTE_OFFSET: f32 = 5.0;

macro_rules! connect {
    ($controller:expr, $target:expr, $method:ident, |$this:ident $(, $argument:ident)*| $body:expr) => {{
        let weak = Rc::downgrade($controller);
        $target.$method(move |$($argument),*| {
            if let Some(strong) = weak.upgrade()
                && let Ok(mut $this) = strong.try_borrow_mut()
            {
                $body
            }
        });
    }};
}

pub(in crate::controller) fn connect(controller: &Rc<RefCell<Controller>>, pages: &Pages) {
    let c = controller;
    connect!(c, pages, on_select_area, |this, x, y, w, h, extend| this
        .select_area((x, y, w, h), extend));
    connect!(c, pages, on_resize_edges, |this, index, edges, dx, dy| this
        .resize_edges(index, edges, dx, dy));
    connect!(c, pages, on_nudge_selected, |this, dx, dy| this
        .nudge_selected(dx, dy));
    connect!(c, pages, on_grow_element, |this, index, dx, dy| this
        .grow_element(index, dx, dy));
    connect!(c, pages, on_layer_selected, |this, up| this
        .layer_selected(up));
    connect!(c, pages, on_copy_selected, |this| this.copy_selected());
    connect!(c, pages, on_copy_page, |this| this.copy_page());
    connect!(c, pages, on_paste, |this| this.paste());
    connect!(c, pages, on_lock, |this, index, locked| this
        .lock_page(index, locked));
    connect!(c, pages, on_set_page_setting, |this, key, value| this
        .set_page_setting(&key, &value));
    if let Ok(mut this) = controller.try_borrow_mut() {
        this.apply_lock();
        this.refresh_pages();
    }
}

fn overlap(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> bool {
    a.0 < b.0 + b.2 && b.0 < a.0 + a.2 && a.1 < b.1 + b.3 && b.1 < a.1 + a.3
}

fn sized(element: &Element, edges: i32, dx: f32, dy: f32) -> (f32, f32, f32, f32) {
    let (least_w, least_h) = element.least();
    let (mut x, mut y, mut w, mut h) = (element.x, element.y, element.w, element.h);
    if edges & RIGHT != 0 {
        w = element.snapped(element.w + dx).max(least_w);
    }
    if edges & BOTTOM != 0 {
        h = element.snapped(element.h + dy).max(least_h);
    }
    if edges & LEFT != 0 {
        let right = element.x + element.w;
        x = element
            .snapped(element.x + dx)
            .min(right - least_w)
            .max(0.0);
        w = right - x;
    }
    if edges & TOP != 0 {
        let bottom = element.y + element.h;
        y = element
            .snapped(element.y + dy)
            .min(bottom - least_h)
            .max(0.0);
        h = bottom - y;
    }
    (x, y, w, h)
}

fn one_layer(count: usize, selected: &[usize], up: bool) -> Vec<usize> {
    let mut order: Vec<usize> = (0..count).collect();
    let chosen = |order: &[usize], place: usize| selected.contains(&order[place]);
    if up {
        for place in (0..count.saturating_sub(1)).rev() {
            if chosen(&order, place) && !chosen(&order, place + 1) {
                order.swap(place, place + 1);
            }
        }
    } else {
        for place in 1..count {
            if chosen(&order, place) && !chosen(&order, place - 1) {
                order.swap(place, place - 1);
            }
        }
    }
    order
}

impl Controller {
    fn desktop_mode(&self) -> bool {
        self.window
            .upgrade()
            .is_some_and(|window| window.get_desktop_mode())
    }

    pub(super) fn apply_lock(&self) {
        let unlocked = self.pages.pages[self.current_page()].unlocked && !self.desktop_mode();
        if let Some(window) = self.window.upgrade() {
            window.global::<Pages>().set_editing(unlocked);
        }
    }

    pub(super) fn lock_page(&mut self, index: i32, locked: bool) {
        let Some(page) = usize::try_from(index)
            .ok()
            .and_then(|index| self.pages.pages.get_mut(index))
        else {
            return;
        };
        page.unlocked = !locked;
        if locked && usize::try_from(index) == Ok(self.current_page()) {
            self.clear_selection();
        }
        self.apply_lock();
        self.save_pages();
        self.refresh_pages();
    }

    pub(super) fn select_area(&mut self, area: (f32, f32, f32, f32), extend: bool) {
        let (x, w) = if area.2 < 0.0 {
            (area.0 + area.2, -area.2)
        } else {
            (area.0, area.2)
        };
        let (y, h) = if area.3 < 0.0 {
            (area.1 + area.3, -area.3)
        } else {
            (area.1, area.3)
        };
        let touched: Vec<usize> = self.pages.pages[self.current_page()]
            .elements
            .iter()
            .enumerate()
            .filter(|(_, element)| {
                overlap((x, y, w, h), (element.x, element.y, element.w, element.h))
            })
            .map(|(index, _)| index)
            .collect();
        if !extend {
            self.pages.selection.clear();
        }
        for index in touched {
            if !self.pages.selection.contains(&index) {
                self.pages.selection.push(index);
            }
        }
        if let Some(window) = self.window.upgrade() {
            window.global::<Pages>().set_picking(false);
        }
        self.refresh_elements();
    }

    pub(super) fn resize_edges(&mut self, index: i32, edges: i32, dx: f32, dy: f32) {
        let current = self.current_page();
        let Some(element) = usize::try_from(index)
            .ok()
            .and_then(|index| self.pages.pages[current].elements.get_mut(index))
        else {
            return;
        };
        let place = sized(element, edges, dx, dy);
        if place == (element.x, element.y, element.w, element.h) {
            return;
        }
        (element.x, element.y, element.w, element.h) = place;
        self.pages.unsaved = true;
        self.refresh_elements();
    }

    pub(super) fn nudge_selected(&mut self, dx: i32, dy: i32) {
        let current = self.current_page();
        let Some(lead) = self
            .pages
            .selection
            .last()
            .and_then(|index| self.pages.pages[current].elements.get(*index))
        else {
            return;
        };
        let step = if lead.snap { lead.grid } else { 1.0 };
        self.move_selected(dx as f32 * step, dy as f32 * step);
        self.edit_finished();
    }

    pub(super) fn grow_element(&mut self, index: i32, dx: i32, dy: i32) {
        let current = self.current_page();
        let Some(element) = usize::try_from(index)
            .ok()
            .and_then(|index| self.pages.pages[current].elements.get(index))
        else {
            return;
        };
        let step = if element.snap { element.grid } else { 1.0 };
        let (w, h) = (element.w + dx as f32 * step, element.h + dy as f32 * step);
        self.resize_element(index, w, h);
        self.edit_finished();
    }

    pub(super) fn layer_selected(&mut self, up: bool) {
        let current = self.current_page();
        let count = self.pages.pages[current].elements.len();
        let selected = self.selected_sorted();
        if selected.is_empty() {
            return;
        }
        let order = one_layer(count, &selected, up);
        if order.iter().enumerate().all(|(place, was)| place == *was) {
            return;
        }
        let mut before: Vec<Option<Element>> =
            std::mem::take(&mut self.pages.pages[current].elements)
                .into_iter()
                .map(Some)
                .collect();
        self.pages.pages[current].elements =
            order.iter().filter_map(|was| before[*was].take()).collect();
        for index in &mut self.pages.selection {
            if let Some(now) = order.iter().position(|was| was == index) {
                *index = now;
            }
        }
        self.save_pages();
        self.refresh_elements();
    }

    fn fill_clipboard(&mut self, elements: Vec<Element>) {
        if elements.is_empty() {
            return;
        }
        self.pages.clipboard = elements;
        if let Some(window) = self.window.upgrade() {
            window.global::<Pages>().set_can_paste(true);
        }
    }

    pub(super) fn copy_selected(&mut self) {
        let page = &self.pages.pages[self.current_page()];
        let copied = self
            .selected_sorted()
            .into_iter()
            .filter_map(|index| page.elements.get(index).cloned())
            .collect();
        self.fill_clipboard(copied);
    }

    pub(super) fn copy_page(&mut self) {
        let copied = self.pages.pages[self.current_page()].elements.clone();
        self.fill_clipboard(copied);
    }

    pub(super) fn paste(&mut self) {
        if self.pages.clipboard.is_empty() {
            return;
        }
        for element in &mut self.pages.clipboard {
            element.x += PASTE_OFFSET;
            element.y += PASTE_OFFSET;
        }
        let current = self.current_page();
        let elements = &mut self.pages.pages[current].elements;
        let first = elements.len();
        elements.extend(self.pages.clipboard.iter().cloned());
        self.pages.selection = (first..elements.len()).collect();
        if let Some(window) = self.window.upgrade() {
            window.global::<Pages>().set_picking(false);
        }
        self.save_pages();
        self.refresh_elements();
    }

    pub(super) fn refresh_page_settings(&mut self) {
        let page = &self.pages.pages[self.current_page()];
        let rows = vec![
            number_row(
                "grid",
                &tr("Grid size"),
                f64::from(page.grid),
                1,
                0,
                (1.0, 100.0),
            ),
            switch_row("autoload", &tr("Open this page at start"), page.autoload),
        ];
        let grid = page.grid;
        sync_props(&self.pages.page_settings, rows);
        if let Some(window) = self.window.upgrade() {
            window.global::<Pages>().set_grid(grid);
        }
    }

    pub(super) fn set_page_setting(&mut self, key: &str, text: &str) {
        let current = self.current_page();
        match key {
            "grid" => {
                let Some(grid) = text
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .map(|grid| grid.round().clamp(1.0, 100.0))
                else {
                    return;
                };
                let page = &mut self.pages.pages[current];
                for element in &mut page.elements {
                    if (element.grid - page.grid).abs() < f32::EPSILON {
                        element.grid = grid;
                    }
                }
                page.grid = grid;
            }
            "autoload" => {
                let on = text.trim() == "1";
                for (index, page) in self.pages.pages.iter_mut().enumerate() {
                    page.autoload = on && index == current;
                }
            }
            _ => return,
        }
        self.save_pages();
        self.refresh_elements();
    }
}
