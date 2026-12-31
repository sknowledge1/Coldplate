use std::time::{Duration, Instant};

use coldplate_ipc::i18n::tr;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};

use super::super::Controller;
use crate::pages::layout_code::{self, Answer};
use crate::pages::model::{Element, LayoutCode, Look, MOST_CODE};
use crate::{CodePiece, Pages};

const MOST_STEPS: usize = 100;
const ONE_STEP: Duration = Duration::from_millis(700);

#[derive(Debug, Default)]
pub(super) struct CodeDraft {
    text: String,
    past: Vec<String>,
    ahead: Vec<String>,
    typed: Option<Instant>,
    uncoded: Option<Look>,
}

impl CodeDraft {
    pub(super) fn of(element: &Element) -> Self {
        Self {
            text: match &element.look {
                Look::Drawing {
                    code: Some(code), ..
                } => code.text.clone(),
                _ => String::new(),
            },
            ..Self::default()
        }
    }

    fn change(&mut self, text: String, typing: bool) {
        if text == self.text {
            return;
        }
        let now = Instant::now();
        let goes_on = typing
            && self
                .typed
                .is_some_and(|before| now.duration_since(before) < ONE_STEP);
        let before = std::mem::replace(&mut self.text, text);
        if !goes_on {
            self.past.push(before);
            if self.past.len() > MOST_STEPS {
                self.past.remove(0);
            }
        }
        self.ahead.clear();
        self.typed = typing.then_some(now);
    }

    fn undo(&mut self) {
        if let Some(text) = self.past.pop() {
            self.ahead.push(std::mem::replace(&mut self.text, text));
            self.typed = None;
        }
    }

    fn redo(&mut self) {
        if let Some(text) = self.ahead.pop() {
            self.past.push(std::mem::replace(&mut self.text, text));
            self.typed = None;
        }
    }

    fn end_of_change(&self, before: &str) -> usize {
        fn shared(pairs: impl Iterator<Item = (char, char)>) -> usize {
            pairs
                .take_while(|(now, then)| now == then)
                .map(|(letter, _)| letter.len_utf8())
                .sum()
        }
        let (now, shorter) = (&self.text, self.text.len().min(before.len()));
        let ahead = shared(now.chars().zip(before.chars()));
        let behind = shared(now.chars().rev().zip(before.chars().rev()));
        now.len() - behind.min(shorter - ahead)
    }
}

fn boundary(text: &str, at: i32) -> usize {
    let mut at = usize::try_from(at).unwrap_or(0).min(text.len());
    while !text.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn before_the_end(text: &str, at: usize) -> Option<usize> {
    let mut end = text.rfind("</")?;
    if text[end..].starts_with("</UserControl") {
        let within = text[..end].trim_end();
        end = within
            .rfind('<')
            .filter(|tag| within[*tag..].starts_with("</"))
            .unwrap_or(end);
    }
    (at >= end || text[..at].trim().is_empty()).then_some(end)
}

impl Controller {
    pub(super) fn show_code(&self) {
        let (Some(window), Some(settings)) = (self.pages_global(), &self.pages.settings) else {
            return;
        };
        let pages = window.global::<Pages>();
        let draft = &settings.code;
        if pages.get_code() != draft.text.as_str() {
            pages.set_code(draft.text.as_str().into());
        }
        let lines = draft.text.split('\n').count();
        let numbers: Vec<String> = (1..=lines).map(|line| line.to_string()).collect();
        pages.set_code_lines(numbers.join("\n").into());
        pages.set_can_undo_code(!draft.past.is_empty());
        pages.set_can_redo_code(!draft.ahead.is_empty());
    }

    pub(super) fn start_code(&self) {
        let names = |list: Vec<(String, &str)>| {
            ModelRc::new(VecModel::from(
                list.into_iter()
                    .map(|(name, _)| SharedString::from(name))
                    .collect::<Vec<_>>(),
            ))
        };
        if let Some(window) = self.pages_global() {
            let pages = window.global::<Pages>();
            pages.set_code_examples(names(layout_code::examples()));
            let [areas, bindings] = layout_code::GROUPS;
            let pieces = layout_code::pieces().into_iter().enumerate();
            pages.set_code_pieces(ModelRc::new(VecModel::from(
                pieces
                    .map(|(index, piece)| CodePiece {
                        element: piece.element.into(),
                        words: piece.words.into(),
                        starts: [areas, bindings].contains(&(index as i32)),
                    })
                    .collect::<Vec<_>>(),
            )));
        }
        self.code_answer("", false);
    }

    fn code_answer(&self, words: &str, faulty: bool) {
        if let Some(window) = self.pages_global() {
            let pages = window.global::<Pages>();
            pages.set_code_answer(words.into());
            pages.set_code_faulty(faulty);
            pages.set_code_told(false);
        }
    }

    fn change_code(&mut self, change: impl FnOnce(&mut CodeDraft)) {
        if let Some(settings) = &mut self.pages.settings {
            change(&mut settings.code);
        }
        self.code_answer("", false);
        self.show_code();
    }

    pub(in crate::controller) fn edit_code(&mut self, text: &str) {
        if text.len() > MOST_CODE {
            self.show_code();
            self.code_answer(&tr("The code is too long."), true);
            return;
        }
        self.change_code(|draft| draft.change(text.to_string(), true));
    }

    fn step_code(&mut self, step: fn(&mut CodeDraft)) -> i32 {
        let mut at = 0;
        self.change_code(|draft| {
            let before = draft.text.clone();
            step(draft);
            at = draft.end_of_change(&before);
        });
        at as i32
    }

    pub(in crate::controller) fn undo_code(&mut self) -> i32 {
        self.step_code(CodeDraft::undo)
    }

    pub(in crate::controller) fn redo_code(&mut self) -> i32 {
        self.step_code(CodeDraft::redo)
    }

    pub(in crate::controller) fn load_code_example(&mut self, index: i32) -> i32 {
        let chosen = usize::try_from(index)
            .ok()
            .and_then(|index| layout_code::examples().into_iter().nth(index));
        chosen.map_or(0, |(_, code)| {
            self.change_code(|draft| draft.change(code.to_string(), false));
            code.len() as i32
        })
    }

    pub(in crate::controller) fn insert_code(&mut self, piece: i32, from: i32, to: i32) -> i32 {
        let Some(settings) = &self.pages.settings else {
            return 0;
        };
        let text = &settings.code.text;
        let (mut from, mut to) = (boundary(text, from.min(to)), boundary(text, from.max(to)));
        let last = before_the_end(text, from).filter(|_| from == to);
        if let Some(end) = last {
            (from, to) = (end, end);
        }
        let chosen = usize::try_from(piece)
            .ok()
            .and_then(|piece| layout_code::pieces().into_iter().nth(piece));
        let Some(piece) = chosen.map(|piece| piece.code) else {
            return to as i32;
        };
        let line = text[..from].rfind('\n').map_or(0, |at| at + 1);
        let indent: String = text[line..from]
            .chars()
            .take_while(|letter| *letter == ' ')
            .collect();
        let piece = if last.is_some() {
            format!(
                "  {}\n{indent}",
                piece.replace('\n', &format!("\n{indent}  "))
            )
        } else {
            piece.replace('\n', &format!("\n{indent}"))
        };
        if text.len() + piece.len() > MOST_CODE {
            self.code_answer(&tr("The code is too long."), true);
            return to as i32;
        }
        let whole = format!("{}{piece}{}", &text[..from], &text[to..]);
        self.change_code(|draft| draft.change(whole, false));
        (from + piece.len()) as i32
    }

    pub(super) fn take_code(&mut self) -> Option<Answer> {
        let settings = self.pages.settings.as_ref()?;
        let text = settings.code.text.clone();
        let mut known = match &settings.before.look {
            Look::Drawing { node, .. } => layout_code::pictures(node),
            _ => Vec::new(),
        };
        let before_code = settings.code.uncoded.clone();
        let mut element = self.edited_element()?.clone();
        let uncoded = element.look.clone();
        let Look::Drawing { node, code } = &mut element.look else {
            return None;
        };
        if text.trim().is_empty() {
            if code.is_none() {
                return None;
            }
            if let Some(look) = before_code {
                element.look = look;
                self.store_edited(element);
                return None;
            }
        }
        let first = code.is_none();
        known.extend(layout_code::pictures(node));
        let unchanged = code.as_ref().is_some_and(|code| code.text == text);
        let written = LayoutCode {
            text,
            ..code.clone().unwrap_or_default()
        };
        let drawn = layout_code::read(&written, &known);
        if !unchanged {
            *node = drawn.node;
            *code = Some(written);
            self.store_edited(element);
            if first && let Some(settings) = &mut self.pages.settings {
                settings.code.uncoded = Some(uncoded);
            }
        }
        Some(drawn.answer)
    }

    pub(in crate::controller) fn tidy_code(&mut self, at: i32) -> i32 {
        let Some(settings) = &self.pages.settings else {
            return at;
        };
        let before = &settings.code.text;
        let Some(text) = layout_code::tidy(before) else {
            self.check_code();
            return at;
        };
        let letters = before[..boundary(before, at)]
            .chars()
            .filter(|letter| !letter.is_whitespace())
            .count();
        let at = letters.checked_sub(1).map_or(0, |last| {
            text.char_indices()
                .filter(|(_, letter)| !letter.is_whitespace())
                .nth(last)
                .map_or(text.len(), |(place, letter)| place + letter.len_utf8())
        });
        self.change_code(|draft| draft.change(text, false));
        at as i32
    }

    pub(in crate::controller) fn check_code(&mut self) {
        let answer = self.take_code();
        let waits_for_value = self.edited_element().is_some_and(|element| {
            element.value.is_empty()
                && matches!(&element.look, Look::Drawing { node, .. } if node.uses_value())
        });
        let missing = match self.edited_element().map(|element| &element.look) {
            Some(Look::Drawing { node, .. }) => layout_code::pictures(node),
            _ => Vec::new(),
        };
        let missing = missing
            .iter()
            .any(|path| self.pages.picture(path).is_none());
        let answer = match answer {
            Some(Answer::Fine | Answer::Partly { .. }) if missing => {
                Some(Answer::Partly { pictures: true })
            }
            other => other,
        };
        let (mut words, faulty) = match answer {
            None => (tr("There is no code yet."), true),
            Some(Answer::Fine) => (tr("The code is fine."), false),
            Some(Answer::Partly { pictures: true }) => (
                tr(
                    "The code can be drawn. Pictures in code are not shown: a placeholder stands in their place.",
                ),
                false,
            ),
            Some(Answer::Partly { pictures: false }) => (
                tr(
                    "The code can be drawn, but Coldplate does not know all of it and leaves the rest out or draws it differently.",
                ),
                false,
            ),
            Some(Answer::Faulty(words)) => (words, true),
        };
        if waits_for_value && !faulty {
            words = format!(
                "{words} {}",
                tr(
                    "It shows a value: choose one with \"Change Data Source\" in the element's menu."
                )
            );
        }
        self.code_answer(&words, faulty);
        if let Some(window) = self.pages_global() {
            window.global::<Pages>().set_code_told(true);
        }
    }
}
