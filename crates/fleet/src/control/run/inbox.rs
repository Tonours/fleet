//! The Inbox keeps selection and text entry separate from the shared write gate.

use crate::board::keys::{
    DetailScreen, Entry, EntryKind, Frame, Pressed, Screen, View, is_down, is_up, prepare_answer,
    press, window_size,
};
use crate::board::model::{BoardItem, Question, Snapshot};
use crate::board::render::{asker_label, clean, clock, need_entries};
use crate::board::style::{Part, Tone, tone};
use crate::storage::db::QuestionFrom;
use serde_json::Value;
use std::collections::VecDeque;
use std::rc::Rc;

pub(super) const RECENT_REPLIES: usize = 5;

pub(super) struct Inbox {
    pub from_thread: bool,
    choice: usize,
    writing: bool,
}

impl Inbox {
    pub fn new(from_thread: bool) -> Self {
        Self {
            from_thread,
            choice: 0,
            writing: false,
        }
    }

    pub fn choice(&self, screen: &DetailScreen) -> Option<usize> {
        let BoardItem::Question { question } = &*screen.item else {
            return None;
        };
        (question.status == "open" && screen.prompt.is_none() && !self.writes(question))
            .then_some(self.choice)
    }

    fn writes(&self, question: &Question) -> bool {
        self.writing || question.options.is_empty()
    }

    pub fn default_action(&self, view: &View) -> Option<String> {
        let Screen::Detail(screen) = &view.screen else {
            return None;
        };
        let BoardItem::Question { question } = &*screen.item else {
            return None;
        };
        let hints = if question.status != "open" {
            "↑/↓/space/G scroll · esc back"
        } else if !self.writes(question) {
            "↑/↓ select · 0–9 option · enter review · PgUp/PgDn read · esc back"
        } else if question.options.is_empty() {
            "type reply · enter review · ↑/↓ or PgUp/PgDn read · esc back"
        } else {
            "type reply · enter review · tab choices · ↑/↓ or PgUp/PgDn read · esc back"
        };
        Some(if asking_thread(view).is_some() {
            format!("ctrl-t inspect thread · {hints}")
        } else {
            hints.to_string()
        })
    }

    pub fn key(&mut self, view: &View, key: &str, frame: &Frame, rows: &[usize]) -> Pressed {
        let Screen::Detail(screen) = &view.screen else {
            return press(view, key, frame);
        };
        let BoardItem::Question { question } = &*screen.item else {
            return press(view, key, frame);
        };
        if view.busy || screen.prompt.is_some() || question.status != "open" {
            return press(view, key, frame);
        }
        let page = match key {
            "\x1b[5~" => -1,
            "\x1b[6~" => 1,
            _ => 0,
        };
        if page != 0 {
            return redraw(
                view,
                screen,
                frame,
                screen.offset + page * window_size(view, frame),
            );
        }
        let enter = matches!(key, "\r" | "\n" | "\r\n");
        if self.writes(question) {
            if enter {
                return prepare_answer(view, frame, None);
            }
            if key != "\t" || question.options.is_empty() {
                return press(view, key, frame);
            }
            self.writing = false;
            return self.reveal(view, screen, frame, rows);
        }
        if enter {
            if rows.get(self.choice).is_some_and(|&row| {
                let row = row as i64;
                row < screen.offset || row >= screen.offset + window_size(view, frame)
            }) {
                return self.reveal(view, screen, frame, rows);
            }
            if self.choice < question.options.len() {
                return prepare_answer(view, frame, Some(self.choice));
            }
            self.writing = true;
            return self.reveal(view, screen, frame, rows);
        }
        if key == "\x1b" {
            return press(view, key, frame);
        }
        if is_up(key) {
            self.choice = self.choice.saturating_sub(1);
        } else if is_down(key) {
            self.choice = (self.choice + 1).min(question.options.len());
        } else if let Some(index) = key
            .parse::<usize>()
            .ok()
            .filter(|_| key.len() == 1)
            .map(|digit| digit.checked_sub(1).unwrap_or(9))
            .filter(|index| *index < question.options.len())
        {
            self.choice = index;
        } else {
            return redraw(view, screen, frame, screen.offset);
        }
        self.reveal(view, screen, frame, rows)
    }

    fn reveal(&self, view: &View, screen: &DetailScreen, frame: &Frame, rows: &[usize]) -> Pressed {
        let row = rows.get(self.choice).copied().unwrap_or(0) as i64;
        let window = window_size(view, frame);
        let offset = screen.offset.clamp((row - window + 1).max(0), row);
        redraw(view, screen, frame, offset)
    }
}

fn redraw(view: &View, screen: &DetailScreen, frame: &Frame, offset: i64) -> Pressed {
    let mut next = screen.clone();
    next.offset = offset.max(0);
    let view = View {
        screen: Screen::Detail(Box::new(next)),
        status: None,
        ..view.clone()
    };
    Pressed {
        view: crate::board::keys::clamp(&view, frame),
        call: None,
        refresh: false,
        quit: false,
    }
}

pub(super) fn asking_thread(view: &View) -> Option<&str> {
    if !view.busy
        && let Screen::Detail(screen) = &view.screen
        && screen.prompt.is_none()
        && screen.answer.is_empty()
        && let BoardItem::Question { question } = &*screen.item
        && let QuestionFrom::Thread(id) = &question.from
    {
        Some(id)
    } else {
        None
    }
}

pub(super) fn entries(snapshot: &Snapshot) -> Vec<Entry> {
    need_entries(snapshot)
        .into_iter()
        .filter(|entry| {
            entry.kind == EntryKind::Question
                || (entry.kind == EntryKind::More && entry.id == "question")
        })
        .collect()
}

pub(super) fn receipt(view: &View, reply: &Value) -> Option<DetailScreen> {
    let Screen::Detail(screen) = &view.screen else {
        return None;
    };
    let BoardItem::Question { question } = &*screen.item else {
        return None;
    };
    if reply["id"].as_str()? != question.id || reply["status"].as_str()? != "answered" {
        return None;
    }
    let mut question = question.clone();
    question.answer = Some(serde_json::from_value(reply.get("answer")?.clone()).ok()?);
    question.status = "answered".into();
    let mut detail = (**screen).clone();
    detail.item = Rc::new(BoardItem::Question { question });
    detail.offset = 0;
    detail.prompt = None;
    detail.answer.clear();
    Some(detail)
}

pub(super) fn history(
    snapshot: &Snapshot,
    replies: &VecDeque<Question>,
    rows: usize,
) -> Vec<Vec<Part>> {
    let limit = ((rows.saturating_sub(5)) / 3).min(RECENT_REPLIES);
    if limit == 0 || replies.is_empty() {
        return Vec::new();
    }
    let time = clock(&snapshot.timezone);
    let mut lines = vec![vec![tone(Tone::Bold, "Recent replies · This session")]];
    for question in replies.iter().take(limit) {
        let Some(answer) = &question.answer else {
            continue;
        };
        let response = answer.key.as_ref().map_or_else(
            || answer.text.as_deref().unwrap_or_default(),
            |key| {
                question
                    .options
                    .iter()
                    .find(|option| &option.key == key)
                    .map_or(key.as_str(), |option| option.label.as_str())
            },
        );
        lines.push(vec![Part::Plain(format!(
            "{}  {} · {}",
            time.at(&answer.at),
            clean(asker_label(question)),
            clean(&question.text)
        ))]);
        lines.push(vec![tone(
            Tone::Green,
            format!("  You · {}", clean(response)),
        )]);
    }
    lines
}
