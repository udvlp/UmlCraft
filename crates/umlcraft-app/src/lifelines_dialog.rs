//! "Sequence diagram as blank template …": how long the lines are and the format, then the
//! file the lifelines and the frame go to, without messages, bars, fragments and notes.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, WindowExt, v_flex};
use gpui_kit::*;
use rust_i18n::t;
use umlcraft_model::Id;
use umlcraft_notation::sequence::MAX_LINE;

use crate::main_view::MainView;
use crate::shell::section;

/// The file extensions offered, the first one chosen at first.
const FORMATS: [&str; 3] = ["svg", "png", "pdf"];
/// Logical units per centimeter of an image in its original size: 72 an inch.
const UNITS_PER_CM: f32 = 72.0 / 2.54;

/// The length typed in centimeters, in logical units: `Ok(None)` for an empty field, the lines
/// as in the diagram; a decimal comma is read as a point.
fn parse_length(text: &str) -> Result<Option<f32>, ()> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let cm: f32 = text.replace(',', ".").parse().map_err(|_| ())?;
    let units = cm * UNITS_PER_CM;
    if units > 0.0 && units <= MAX_LINE { Ok(Some(units)) } else { Err(()) }
}

/// Offers length and format for the sequence diagram `diagram`; OK asks for the file.
pub fn open(view: WeakEntity<MainView>, diagram: Id, window: &mut Window, cx: &mut App) {
    let length =
        cx.new(|cx| InputState::new(window, cx).placeholder(t!("lifelines.as_in_diagram")));
    let first_length = length.clone();
    let format = Rc::new(Cell::new(0));
    window.open_dialog(cx, move |dialog, _, cx| {
        let parsed = parse_length(&length.read(cx).value());
        let theme = cx.theme();
        let hint = match parsed {
            Ok(_) => div().text_color(theme.muted_foreground).child(t!("lifelines.length_hint")),
            Err(()) => {
                let most = (MAX_LINE / UNITS_PER_CM).floor();
                let text = t!("lifelines.length_invalid", most = most).to_string();
                div().text_color(theme.danger).child(text)
            }
        };
        let chosen = format.clone();
        let formats = RadioGroup::horizontal("lifelines-format")
            .children(FORMATS.map(str::to_uppercase))
            .selected_index(Some(format.get()))
            .on_change(move |&ix, window, _| {
                chosen.set(ix);
                window.refresh();
            });
        let go = {
            let (view, format, length) = (view.clone(), format.clone(), length.clone());
            move |window: &mut Window, cx: &mut App| {
                let Ok(length) = parse_length(&length.read(cx).value()) else { return };
                window.close_dialog(cx);
                let format = FORMATS[format.get()];
                view.update(cx, |view, cx| {
                    view.write_lifelines(diagram, length, format, window, cx)
                })
                .ok();
            }
        };
        let go_click = go.clone();
        let body = v_flex()
            .gap_4()
            .pb_1()
            .child(div().text_sm().child(t!("lifelines.hint").to_string()))
            .child(section(
                t!("lifelines.length").to_string(),
                v_flex()
                    .gap_1()
                    .child(Input::new(&length).small().w(crate::shell::ui(160.0)))
                    .child(hint.text_xs()),
            ))
            .child(section(t!("lifelines.format").to_string(), formats));
        dialog
            .title(t!("lifelines.title").to_string())
            .width(crate::shell::ui_px(480.0, cx))
            .child(body)
            .on_ok(move |_, window, cx| {
                go(window, cx);
                false
            })
            .footer(
                DialogFooter::new()
                    .child(
                        Button::new("lifelines-cancel")
                            .label(t!("dialog.cancel").to_string())
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("lifelines-go")
                            .primary()
                            .label(t!("lifelines.button").to_string())
                            .disabled(parsed.is_err())
                            .on_click(move |_, window, cx| go_click(window, cx)),
                    ),
            )
    });
    // Only now: closing gives the focus back to what had it on opening, which must not be
    // the field.
    first_length.update(cx, |s, cx| s.focus(window, cx));
}

#[cfg(test)]
mod tests {
    use super::{MAX_LINE, parse_length};

    #[test]
    fn lengths_are_read_in_centimeters() {
        assert_eq!(parse_length("  "), Ok(None));
        assert_eq!(parse_length("2.54"), Ok(Some(72.0)));
        assert_eq!(parse_length("2,54"), Ok(Some(72.0)));
        assert_eq!(parse_length("254"), Ok(Some(MAX_LINE)));
        for wrong in ["0", "-3", "255", "ten", "NaN", "inf", "1e99"] {
            assert_eq!(parse_length(wrong), Err(()), "{wrong}");
        }
    }
}
