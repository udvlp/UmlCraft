//! Finding by typing: Ctrl+P goes to an element or diagram of the project, Ctrl+Shift+P runs a
//! command of the ribbon or the File page. Both show a list under a search field in a dialog;
//! the list narrows to what the letters typed match, in this order, best matches first.

use std::rc::Rc;

use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::list::{List, ListDelegate, ListItem, ListState};
use gpui_kit::component::{ActiveTheme, IndexPath, WindowExt, h_flex};
use gpui_kit::*;
use umlcraft_model::Id;

/// What choosing an entry does.
pub enum Target {
    /// Runs a command, as its button or card would.
    Command(Box<dyn Action>),
    /// Goes to an element or diagram.
    Element(Id),
}

/// A line of the list.
pub struct Entry {
    pub icon: Option<SharedString>,
    pub label: String,
    /// Muted, after the label: where the entry is (a ribbon group, an element's kind and owner).
    pub detail: String,
    pub target: Target,
}

/// What the dialog does with the entry chosen.
type OnChoose = Rc<dyn Fn(&Target, &mut Window, &mut App)>;

struct Finder {
    entries: Vec<Entry>,
    /// The entries the query matches, best first.
    matches: Vec<usize>,
    selected: Option<usize>,
    on_choose: OnChoose,
    /// Where commands go, which finds their shortcuts.
    focus: FocusHandle,
}

impl ListDelegate for Finder {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.matches = ranked(&self.entries, query);
        // The best match is chosen, so that Enter takes it.
        cx.spawn_in(window, async move |list, cx| {
            list.update_in(cx, |list, window, cx| {
                let first = (!list.delegate().matches.is_empty()).then(IndexPath::default);
                list.set_selected_index(first, window, cx);
            })
            .ok();
        })
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.matches.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let entry = &self.entries[*self.matches.get(ix.row)?];
        let muted = cx.theme().muted_foreground;
        let keys = match &entry.target {
            Target::Command(action) => {
                Kbd::binding_for_action_in(action.as_ref(), &self.focus, window)
            }
            Target::Element(_) => None,
        };
        let icon = entry
            .icon
            .clone()
            .map(|icon| crate::shell::icon(icon).size(crate::shell::ui(16.0)).flex_none());
        Some(
            ListItem::new(ix.row).selected(self.selected == Some(ix.row)).child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .children(icon)
                    .child(
                        div()
                            .flex_none()
                            .max_w(crate::shell::ui(300.0))
                            .truncate()
                            .child(entry.label.clone()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_sm()
                            .text_color(muted)
                            .truncate()
                            .child(entry.detail.clone()),
                    )
                    .children(keys),
            ),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix.map(|ix| ix.row);
        cx.notify();
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        let Some(&chosen) = self.selected.and_then(|row| self.matches.get(row)) else { return };
        window.close_dialog(cx);
        (self.on_choose)(&self.entries[chosen].target, window, cx);
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<ListState<Self>>) {
        window.close_dialog(cx);
    }
}

/// Opens the dialog over `entries`, its search field showing `placeholder`. `focus` is where
/// commands go; `on_choose` runs with the entry chosen, after the dialog has closed.
pub fn open(
    entries: Vec<Entry>,
    placeholder: String,
    focus: FocusHandle,
    on_choose: impl Fn(&Target, &mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) {
        return;
    }
    let matches = ranked(&entries, "");
    let finder = Finder { entries, matches, selected: None, on_choose: Rc::new(on_choose), focus };
    let list = cx.new(|cx| {
        let mut list = ListState::new(finder, window, cx).searchable(true);
        list.set_selected_index(Some(IndexPath::default()), window, cx);
        list
    });
    let shown = list.clone();
    window.open_dialog(cx, move |dialog, _, cx| {
        // The search field's own button clears it; Escape or a click beside closes.
        dialog.close_button(false).width(crate::shell::ui_px(680.0, cx)).p_2().child(
            List::new(&shown)
                .search_placeholder(placeholder.clone())
                .max_h(crate::shell::ui(440.0)),
        )
    });
    // Only now: closing gives the focus back to what had it on opening.
    list.update(cx, |list, cx| list.focus(window, cx));
}

/// The entries `query` matches, best first; all of them, in their order, for an empty query.
fn ranked(entries: &[Entry], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..entries.len()).collect();
    }
    let mut scored: Vec<(i64, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| score(&query, &e.label, &e.detail).map(|s| (s, i)))
        .collect();
    // Stable: equal scores keep the entries' order.
    scored.sort_by_key(|&(score, _)| std::cmp::Reverse(score));
    scored.into_iter().map(|(_, i)| i).collect()
}

/// How well `query` (in lower case) matches an entry: its words each in the label or, worse, in
/// the detail. In a label, a whole label beats its beginning, a beginning a word's, a word's
/// any part, and that letters in order with gaps; `None` if a word matches neither.
fn score(query: &str, label: &str, detail: &str) -> Option<i64> {
    let (label, detail) = (label.to_lowercase(), detail.to_lowercase());
    let mut total = 0;
    for word in query.split_whitespace() {
        total += match word_score(word, &label) {
            Some(score) => score,
            None if detail.contains(word) => 1,
            None => return None,
        };
    }
    // Shorter labels first among equals: "Class" before "Class diagram".
    Some(total * 1000 - label.chars().count() as i64)
}

fn word_score(word: &str, text: &str) -> Option<i64> {
    if text == word {
        return Some(50);
    }
    if text.starts_with(word) {
        return Some(40);
    }
    if let Some(at) = text.find(word) {
        let starts_word = text[..at].ends_with(|c: char| !c.is_alphanumeric());
        return Some(if starts_word { 30 } else { 20 });
    }
    // The letters in order, with gaps: "cd" for "class diagram".
    let mut letters = text.chars();
    word.chars().all(|w| letters.any(|c| c == w)).then_some(10)
}

#[cfg(test)]
mod tests {
    // Not `super::*`: gpui's `test` attribute would come with it.
    use super::{Entry, Id, Target, ranked};

    fn entry(label: &str, detail: &str) -> Entry {
        let target = Target::Element(Id::from_u128(0));
        Entry { icon: None, label: label.into(), detail: detail.into(), target }
    }

    #[test]
    fn better_matches_come_first() {
        let entries = [
            entry("Class diagram", "Diagram"),
            entry("Order", "Class · Shop"),
            entry("Class", "Ribbon"),
            entry("Subclass", ""),
            entry("Close", ""),
        ];
        let labels = |query| -> Vec<&str> {
            ranked(&entries, query).into_iter().map(|i| entries[i].label.as_str()).collect()
        };
        // A kind in the detail finds every element of that kind, after the names.
        assert_eq!(labels("class"), ["Class", "Class diagram", "Subclass", "Order"]);
        assert_eq!(labels("cd"), ["Class diagram"]);
        // A word of the detail narrows, after the label's.
        assert_eq!(labels("or shop"), ["Order"]);
        assert_eq!(labels("CLO"), ["Close"]);
        // An empty query keeps the entries' order.
        assert_eq!(labels(""), entries.iter().map(|e| e.label.as_str()).collect::<Vec<_>>());
        assert!(labels("zzz").is_empty());
    }
}
