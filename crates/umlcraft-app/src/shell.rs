//! The window's frame: the backdrop the panels sit on, the cards they are drawn as, and
//! buttons that show an icon.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, Theme, h_flex};
use gpui_kit::*;

/// Space between the cards and around them, as narrow as VS Code's.
pub const GAP: Pixels = px(4.0);
pub const RADIUS: Pixels = px(10.0);

/// The root font size at an interface scale of 100 %, in pixels.
const BASE: f32 = 16.0;

/// `v` pixels at an interface scale of 100 %, a size that grows with the scale (the settings'
/// interface size) as the texts do.
pub const fn ui(v: f32) -> Rems {
    rems(v / BASE)
}

/// The interface scale, 1 at 100 %.
pub fn scale(cx: &App) -> f32 {
    f32::from(cx.theme().font_size) / BASE
}

/// [`ui`] where pixels are asked for, such as a dialog's width.
pub fn ui_px(v: f32, cx: &App) -> Pixels {
    px(v * scale(cx))
}

/// Scales the interface to `percent` of its size: every size in rem, and with it all of [`ui`].
pub fn set_scale(percent: u16, cx: &mut App) {
    let scale = f32::from(percent) / 100.0;
    Theme::update(cx, |theme| {
        theme.font_size = px(BASE * scale);
        theme.mono_font_size = px(13.0 * scale);
    });
}

/// The surface the panels sit on, around them and in the title bar: #e8e8e8 in the light
/// theme, #181818 in the dark one.
///
/// Always opaque. A system backdrop (Mica, the blurred desktop) was tried and dropped: with a
/// non-opaque window GPUI renders text without ClearType, and on Windows its antialiased
/// edges come out too dark over the backdrop.
pub fn backdrop(cx: &App) -> Hsla {
    if cx.theme().is_dark() { rgb(0x181818).into() } else { rgb(0xe8e8e8).into() }
}

/// The title bar: the backdrop's grey in both themes.
pub fn title_bar_background(cx: &App) -> Hsla {
    backdrop(cx)
}

/// The diagram and the file page's content: the theme's white in the light theme, #1e1e1e in
/// the dark one.
pub fn card_background(cx: &App) -> Hsla {
    let theme = cx.theme();
    if theme.is_dark() { rgb(0x1e1e1e).into() } else { theme.background }
}

/// The ribbon, the model tree, the properties and what floats over the diagram: #fafafa in the
/// light theme, #282828 in the dark one.
pub fn panel_background(cx: &App) -> Hsla {
    if cx.theme().is_dark() { rgb(0x282828).into() } else { rgb(0xfafafa).into() }
}

/// The hairline around the panels: #cccccc in the light theme, #404040 in the dark one.
pub fn panel_border(cx: &App) -> Hsla {
    if cx.theme().is_dark() { rgb(0x404040).into() } else { rgb(0xcccccc).into() }
}

/// A dialog's heading with what it sets below.
pub fn section(title: String, body: impl IntoElement) -> impl IntoElement {
    use gpui_kit::component::{StyledExt, v_flex};
    v_flex().gap_2().child(div().text_sm().font_semibold().child(title)).child(body)
}

/// A rounded card with a hairline border and no shadow.
pub fn card(cx: &App) -> Div {
    div().bg(card_background(cx)).rounded(RADIUS).border_1().border_color(panel_border(cx))
}

/// A panel on the backdrop, or a card over the diagram (which then adds `occlude()` to keep the
/// mouse from it). Not occluding by itself: that would also keep the mouse from whoever holds
/// the card, such as the ribbon's wheel handler.
pub fn panel_card(cx: &App) -> Div {
    div().bg(panel_background(cx)).rounded(RADIUS).border_1().border_color(panel_border(cx))
}

/// The context menu of a diagram view, opened on releasing the right button: where, in window
/// pixels, and the menu once built (on the next render, which has the window).
pub struct MenuAt {
    pub position: Point<Pixels>,
    pub menu: Option<(Entity<gpui_kit::component::menu::PopupMenu>, Subscription)>,
    /// The menu is being built after the frame: its builder reads the view, which must not be
    /// in the middle of an update (its render) then.
    pub building: bool,
}

impl MenuAt {
    pub fn new(position: Point<Pixels>) -> Self {
        Self { position, menu: None, building: false }
    }

    /// The built menu at its position, above everything else.
    pub fn overlay(&self) -> Option<AnyElement> {
        let (menu, _) = self.menu.as_ref()?;
        let menu = anchored()
            .position(self.position)
            .snap_to_window_with_margin(px(8.0))
            .child(menu.clone());
        Some(deferred(menu).with_priority(1).into_any_element())
    }
}

/// The line height of [`name_and_note`]'s texts, set on both so that the baseline offset is
/// computed with the height they are laid out in.
const NAME_AND_NOTE_LINE: Rems = rems(1.125);

/// A name (`text_sm`, of `weight`) and after it, smaller and muted, a note such as a version
/// or a kind (`text_xs`), on one baseline. Flex layout knows no text baselines
/// (`items_baseline` aligns the boxes' bottoms), so the note moves down by what its baseline
/// sits higher in its line, from the font's metrics; a semibold face has metrics of its own.
/// GPUI snaps boxes and glyph baselines to device pixels, so the offset is the difference of
/// the two baselines each rounded to device pixels: then both land on the same pixel row.
pub fn name_and_note(
    name: impl Into<SharedString>,
    note: impl Into<SharedString>,
    weight: FontWeight,
    window: &Window,
    cx: &App,
) -> Div {
    let text = window.text_system();
    let family = cx.theme().font_family.clone();
    let rem = window.rem_size();
    let line = NAME_AND_NOTE_LINE.to_pixels(rem).round();
    let scale = window.scale_factor();
    // Where a line puts its baseline: the ascent below half the leading. In device pixels,
    // rounded as GPUI places glyphs. Not `TextSystem::baseline_offset`, which takes the
    // descent with the sign the platform gives it (negative on Windows), unlike line layout.
    let baseline = |weight: FontWeight, size: Rems| {
        let font_id = text.resolve_font(&Font { weight, ..font(family.clone()) });
        let size = size.to_pixels(rem);
        let (ascent, descent) = (text.ascent(font_id, size), text.descent(font_id, size).abs());
        (f32::from((line - ascent - descent) / 2.0 + ascent) * scale).round()
    };
    let down =
        px((baseline(weight, rems(0.875)) - baseline(FontWeight::NORMAL, rems(0.75))) / scale);
    h_flex()
        .items_start()
        .line_height(NAME_AND_NOTE_LINE)
        .child(div().text_sm().font_weight(weight).child(name.into()))
        .child(div().mt(down).text_xs().text_color(cx.theme().muted_foreground).child(note.into()))
}

/// An icon from the app's assets, e.g. `icons::fluent("save")`.
pub fn icon(path: impl Into<SharedString>) -> Icon {
    Icon::empty().path(path)
}

/// Wraps a button of the title bar. To Windows the whole bar is the caption: a press nobody
/// handles starts moving the window, and the button never sees the release. Handling the press
/// here keeps it in the app; the button below has seen it already.
pub fn in_title_bar(button: impl IntoElement) -> Div {
    div().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(button)
}

/// An [`icon_button`] of the title bar, its icon as large as the ribbon's small ones.
pub fn title_bar_button(
    id: impl Into<ElementId>,
    path: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    action: Box<dyn Action>,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .px_1()
        // A child, not `Button::icon`, which sizes it after the button.
        .child(icon(path).size(crate::ribbon::SMALL_ICON_SIZE))
        .tooltip(tooltip)
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}

/// `button` pressed in while `on`, as the accent of the ribbon's selected tool.
pub fn toggled(button: Button, on: bool, cx: &App) -> Button {
    if !on {
        return button;
    }
    let (fill, accent) = crate::ribbon::selected_colors(cx);
    button.bg(fill).text_color(accent)
}

/// A borderless button with an icon that dispatches `action`; `tooltip` names it.
pub fn icon_button(
    id: impl Into<ElementId>,
    path: impl Into<SharedString>,
    tooltip: impl Into<SharedString>,
    action: Box<dyn Action>,
) -> Button {
    Button::new(id)
        .ghost()
        .small()
        .icon(icon(path))
        .tooltip(tooltip)
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
}
