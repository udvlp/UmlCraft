//! The settings dialog (Tools › Settings …, Ctrl+,): language, theme, the interface's size, how
//! classes show their members and that they are abstract, whether moved elements line up with
//! others, the keywords of new structograms, and whether to
//! look for new versions, in one place. Every change applies at once and is saved, so the dialog
//! only has to be closed.

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::DialogFooter;
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme, WindowExt, v_flex};
use gpui_kit::*;
use rust_i18n::t;
use umlcraft_nsd::Keywords;

use crate::main_view::MainView;
use crate::settings::{SCALES, languages};
use crate::shell::section;

/// Opens the dialog on the settings of `view`, unless a dialog is open already.
pub fn open(view: WeakEntity<MainView>, window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    // The builder runs again whenever the window is drawn, so the dialog always shows the
    // current settings, in the current language and theme.
    window.open_dialog(cx, move |dialog, _, cx| {
        let Some(main) = view.upgrade() else { return dialog };
        let settings = main.read(cx).settings();
        // 0 is the system's language, then those of `languages()`.
        let all_languages = languages();
        let language = settings
            .language
            .as_deref()
            .and_then(|l| all_languages.iter().position(|(code, _)| code == l))
            .map_or(0, |ix| ix + 1);
        let column = settings.visibility_column;
        let stereotype = settings.abstract_stereotype;
        let read_only = settings.read_only_constraint;
        let guillemets = settings.guillemets;
        let align = settings.aligns_to_nodes();
        // 0 follows the user interface, then those of `Keywords::all()`.
        let keywords = settings
            .structogram_keywords
            .as_deref()
            .and_then(|l| Keywords::all().position(|k| k.code() == l))
            .map_or(0, |ix| ix + 1);
        let update_check = settings.update_check == Some(true);
        let dark = settings.dark;
        let muted = cx.theme().muted_foreground;

        let (v1, v2, v3, v4) = (view.clone(), view.clone(), view.clone(), view.clone());
        let (v5, v6, v7) = (view.clone(), view.clone(), view.clone());
        let languages = RadioGroup::horizontal("settings-language")
            .child(t!("settings.system_language").to_string())
            .children(all_languages.iter().map(|(_, name)| name.clone()))
            .selected_index(Some(language))
            .on_change(move |&ix, window, cx| {
                let chosen = ix.checked_sub(1).and_then(|i| all_languages.get(i));
                let chosen = chosen.map(|(code, _)| code.clone());
                v1.update(cx, |this, cx| {
                    if this.settings().language != chosen {
                        this.set_language(chosen, window, cx);
                    }
                })
                .ok();
            });
        // 0 follows the system, then light and dark.
        let theme = RadioGroup::horizontal("settings-theme")
            .children([
                t!("settings.system_theme").to_string(),
                t!("settings.light").to_string(),
                t!("settings.dark").to_string(),
            ])
            .selected_index(Some(dark.map_or(0, |dark| 1 + usize::from(dark))))
            .on_change(move |&ix, window, cx| {
                let dark = ix.checked_sub(1).map(|i| i == 1);
                v2.update(cx, |this, cx| {
                    if this.settings().dark != dark {
                        this.set_dark(dark, window, cx);
                    }
                })
                .ok();
            });
        let v10 = view.clone();
        let scale = RadioGroup::horizontal("settings-scale")
            .children(SCALES.map(|percent| format!("{percent}\u{a0}%")))
            .selected_index(SCALES.iter().position(|&s| s == settings.scale()))
            .on_change(move |&ix, window, cx| {
                v10.update(cx, |this, cx| {
                    if this.settings().scale() != SCALES[ix] {
                        this.set_interface_scale(SCALES[ix], window, cx);
                    }
                })
                .ok();
            });
        let visibility_column = v_flex()
            .gap_1()
            .child(
                Switch::new("settings-visibility-column")
                    .checked(column)
                    .label(t!("settings.visibility_column").to_string())
                    .on_change(move |&on, _, cx| {
                        v3.update(cx, |this, cx| {
                            this.change_display(|d| d.visibility_column = on, cx);
                        })
                        .ok();
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("settings.visibility_column_detail").to_string()),
            );
        let abstract_mark = v_flex()
            .gap_1()
            .child(div().text_sm().child(t!("settings.abstract").to_string()))
            .child(
                RadioGroup::horizontal("settings-abstract")
                    .children([
                        t!("settings.abstract_keyword").to_string(),
                        t!("settings.abstract_stereotype").to_string(),
                    ])
                    .selected_index(Some(usize::from(stereotype)))
                    .on_change(move |&ix, _, cx| {
                        let on = ix == 1;
                        v4.update(cx, |this, cx| {
                            if this.settings().abstract_stereotype != on {
                                this.change_display(|d| d.abstract_stereotype = on, cx);
                            }
                        })
                        .ok();
                    }),
            );
        let read_only_mark = Switch::new("settings-read-only")
            .checked(read_only)
            .label(t!("settings.read_only").to_string())
            .on_change(move |&on, _, cx| {
                v5.update(cx, |this, cx| this.change_display(|d| d.read_only_constraint = on, cx))
                    .ok();
            });
        let classes =
            v_flex().gap_3().child(visibility_column).child(abstract_mark).child(read_only_mark);
        let (v8, v9) = (view.clone(), view.clone());
        let diagrams = v_flex()
            .gap_3()
            .child(
                Switch::new("settings-guillemets")
                    .checked(guillemets)
                    .label(t!("settings.guillemets").to_string())
                    .on_change(move |&on, _, cx| {
                        v8.update(cx, |this, cx| this.change_display(|d| d.guillemets = on, cx))
                            .ok();
                    }),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        Switch::new("settings-align")
                            .checked(align)
                            .label(t!("settings.align_to_nodes").to_string())
                            .on_change(move |&on, _, cx| {
                                v9.update(cx, |this, cx| this.set_align_to_nodes(on, cx)).ok();
                            }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t!("settings.align_to_nodes_detail").to_string()),
                    ),
            );
        let structograms = v_flex()
            .gap_1()
            .child(div().text_sm().child(t!("settings.keywords").to_string()))
            .child(
                RadioGroup::vertical("settings-keywords")
                    .child(t!("settings.keywords_ui").to_string())
                    .children(Keywords::all().map(keywords_label))
                    .selected_index(Some(keywords))
                    .on_change(move |&ix, _, cx| {
                        let chosen = ix.checked_sub(1).and_then(|i| Keywords::all().nth(i));
                        let chosen = chosen.map(|k| k.code().to_owned());
                        v6.update(cx, |this, cx| {
                            if this.settings().structogram_keywords != chosen {
                                this.set_structogram_keywords(chosen, cx);
                            }
                        })
                        .ok();
                    }),
            );
        let updates = v_flex()
            .gap_1()
            .child(
                Switch::new("settings-update-check")
                    .checked(update_check)
                    .label(t!("settings.update_check").to_string())
                    .on_change(move |&on, window, cx| {
                        v7.update(cx, |this, cx| this.set_update_check(on, window, cx)).ok();
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(muted)
                    .child(t!("settings.update_check_detail").to_string()),
            )
            .child(
                Button::new("settings-privacy")
                    .link()
                    .label(t!("update.privacy").to_string())
                    .on_click(|_, window, cx| crate::privacy_dialog::open(window, cx)),
            );

        dialog
            .title(t!("settings.title").to_string())
            .width(crate::shell::ui_px(440.0, cx))
            .child(
                v_flex()
                    .gap_5()
                    .pb_1()
                    .child(section(t!("settings.language").to_string(), languages))
                    .child(section(t!("settings.theme").to_string(), theme))
                    .child(section(t!("settings.interface_scale").to_string(), scale))
                    .child(section(t!("settings.diagrams").to_string(), diagrams))
                    .child(section(t!("settings.classes").to_string(), classes))
                    .child(section(t!("settings.structograms").to_string(), structograms))
                    .child(section(t!("settings.updates").to_string(), updates)),
            )
            .footer(
                DialogFooter::new().child(
                    Button::new("settings-close")
                        .primary()
                        .label(t!("settings.close").to_string())
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                ),
            )
    });
}

/// The choice of `k` for new structograms: its language's name and three of its keywords.
fn keywords_label(k: Keywords) -> String {
    let words = format!("{}, {}, {}", k.word("preWhile"), k.word("preFor"), k.word("preReturn"));
    t!("settings.keywords_in", name = k.name(), words = words).into_owned()
}
