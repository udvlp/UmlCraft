//! The model check's results under the canvas: what `umlcraft_check` finds, errors first, each
//! a row that goes to its element. The list follows every change of the model while it is
//! open, and its buttons hide errors, warnings or hints.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Selectable, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use umlcraft_check::{Finding, Severity};
use umlcraft_model::Model;

use super::MainView;
use crate::icons::fluent;
use crate::shell;

/// Rows drawn at most; the header still counts all.
const MAX_ROWS: usize = 500;

/// The open results list.
pub struct CheckResults {
    findings: Vec<Finding>,
    /// The document revision and generation the findings are of.
    checked: (u64, u64),
    /// Whether errors, warnings and hints are shown, in the order of `Severity::ALL`.
    shown: [bool; 3],
}

impl CheckResults {
    pub fn new() -> Self {
        Self { findings: Vec::new(), checked: (u64::MAX, u64::MAX), shown: [true; 3] }
    }

    /// Checks the model again if it changed since, or another document was opened.
    pub fn refresh(&mut self, model: &Model, revision: u64, generation: u64) {
        if self.checked != (revision, generation) {
            self.findings = umlcraft_check::check(model);
            self.checked = (revision, generation);
        }
    }
}

fn index(severity: Severity) -> usize {
    Severity::ALL.iter().position(|&s| s == severity).unwrap_or(0)
}

fn severity_icon(severity: Severity) -> SharedString {
    fluent(match severity {
        Severity::Error => "error_circle",
        Severity::Warning => "warning",
        Severity::Hint => "info",
    })
}

fn severity_color(severity: Severity, cx: &App) -> Hsla {
    let theme = cx.theme();
    match severity {
        Severity::Error => theme.danger,
        Severity::Warning => theme.warning,
        Severity::Hint => theme.info,
    }
}

/// A finding in the user's language.
pub fn text(model: &Model, finding: &Finding) -> String {
    let parts = finding.parts(model);
    let kind =
        |k: &str| if k.is_empty() { String::new() } else { t!(format!("kind.{k}")).to_string() };
    let name = |n: String| if n.trim().is_empty() { t!("check.unnamed").to_string() } else { n };
    let key = format!("check.rule.{}", finding.rule.code().replace('-', "_"));
    t!(
        key,
        kind = kind(parts.kind),
        name = name(parts.name),
        other_kind = kind(parts.other_kind),
        other = name(parts.other),
        owner = name(parts.owner)
    )
    .to_string()
}

impl MainView {
    /// Opens the results, or checks again if they are open.
    pub(super) fn check_model(
        &mut self,
        _: &crate::CheckModel,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let results = self.check.get_or_insert_with(CheckResults::new);
        let ws = self.workspace.read(cx);
        results.refresh(ws.doc.model(), ws.doc.revision(), self.generation);
        cx.notify();
    }

    /// The results panel, checked again first if the model changed.
    pub(super) fn check_area(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ws = self.workspace.read(cx);
        let (revision, generation) = (ws.doc.revision(), self.generation);
        let results = self.check.as_mut()?;
        results.refresh(ws.doc.model(), revision, generation);
        let model = ws.doc.model();
        let muted = cx.theme().muted_foreground;
        let hover = cx.theme().list_hover;

        let mut header = h_flex()
            .gap_1()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(shell::icon(fluent("task_list_square_ltr")).size_4().text_color(muted))
            .child(div().pl_1().text_sm().font_semibold().child(t!("check.title").to_string()))
            .child(div().flex_1());
        for severity in Severity::ALL {
            let i = index(severity);
            let count = results.findings.iter().filter(|f| f.severity() == severity).count();
            header = header.child(
                Button::new(("check-filter", i))
                    .ghost()
                    .xsmall()
                    .selected(results.shown[i])
                    .icon(
                        shell::icon(severity_icon(severity))
                            .text_color(severity_color(severity, cx)),
                    )
                    .label(count.to_string())
                    .tooltip(t!(format!("check.{}", severity.as_str())).to_string())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(results) = &mut this.check {
                            results.shown[i] = !results.shown[i];
                        }
                        cx.notify();
                    })),
            );
        }
        header = header.child(
            Button::new("check-close")
                .ghost()
                .xsmall()
                .icon(shell::icon(fluent("dismiss")))
                .tooltip(t!("check.close").to_string())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.check = None;
                    cx.notify();
                })),
        );

        let shown: Vec<&Finding> =
            results.findings.iter().filter(|f| results.shown[index(f.severity())]).collect();
        let mut rows = v_flex().py_1();
        if results.findings.is_empty() {
            rows = rows.child(
                div()
                    .px_3()
                    .py_1()
                    .text_sm()
                    .text_color(muted)
                    .child(t!("check.empty").to_string()),
            );
        }
        for (ix, finding) in shown.iter().take(MAX_ROWS).enumerate() {
            let severity = finding.severity();
            let element = finding.element;
            let location = umlcraft_check::location(model, element);
            rows = rows.child(
                h_flex()
                    .id(("check-row", ix))
                    .gap_2()
                    .px_3()
                    .py(px(3.0))
                    .text_sm()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(
                        shell::icon(severity_icon(severity))
                            .size_4()
                            .flex_none()
                            .text_color(severity_color(severity, cx)),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(text(model, finding)))
                    .when(!location.is_empty(), |row| {
                        row.child(
                            div()
                                .flex_none()
                                .max_w(shell::ui(280.0))
                                .truncate()
                                .text_xs()
                                .text_color(muted)
                                .child(location),
                        )
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.go_to(element, window, cx)),
                    ),
            );
        }
        if shown.len() > MAX_ROWS {
            let more = t!("check.more", count = shown.len() - MAX_ROWS).to_string();
            rows = rows.child(div().px_3().py_1().text_xs().text_color(muted).child(more));
        }
        let panel = v_flex()
            .size_full()
            .child(header)
            .child(div().id("check-scroll").flex_1().min_h_0().overflow_y_scroll().child(rows));
        Some(panel.into_any_element())
    }
}
