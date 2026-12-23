//! The ribbon: tabs with labelled groups of large and small buttons, a panel above
//! the others. Tabs, groups and buttons are data (`tabs`, `groups`), built on every render from a
//! [`State`]; [`render`] draws them. Every button dispatches an action, so the ribbon holds no
//! state of its own besides the open tab, which the main view keeps.

use std::rc::Rc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, IconName, Selectable, Side, Sizable, StyledExt, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use umlcraft_model::{DfdNotation, DiagramKind, DiagramProps, ErNotation};
use umlcraft_notation::layout::{self, Direction};
use umlcraft_notation::palette::{EdgeTool, NodeTool, Tool};
use umlcraft_notation::tidy;

use crate::icons::{self, fluent};
use crate::shell::{self, ui};
use crate::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RibbonTab {
    #[default]
    Home,
    /// The tools of the active diagram's kind, or the elements of the structogram shown;
    /// there only while one is open.
    Diagram,
    View,
}

/// What the buttons show, read once per render from the workspace.
pub struct State {
    /// The diagram shown, if one is.
    pub props: Option<DiagramProps>,
    /// What the selection of the structogram shown allows, if one is shown.
    pub structogram: Option<crate::nsd::Allowed>,
    pub tool: Tool,
    pub has_selection: bool,
    pub can_align: bool,
    pub can_paste: bool,
    pub can_wrap: bool,
    /// The chosen theme; `None` follows the system's appearance.
    pub theme: Option<bool>,
    /// The size of the interface in percent.
    pub interface_scale: u16,
    /// The hand moves the view.
    pub hand: bool,
    /// The panels beside the diagram are shown: the model tree, the properties.
    pub panels: (bool, bool),
    /// The chosen language; `None` follows the system's.
    pub language: Option<String>,
}

impl State {
    /// The kind of the diagram shown.
    pub fn diagram(&self) -> Option<DiagramKind> {
        self.props.as_ref().map(|p| p.diagram)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Size {
    /// Icon above the label, the full height of the ribbon.
    Large,
    /// Icon beside the label, stacked three to a column.
    Small,
    /// Icon only, stacked like small buttons; the label is the tooltip.
    Icon,
}

/// A line of a button's menu.
pub enum MenuEntry {
    Command {
        label: String,
        icon: Option<SharedString>,
        action: Box<dyn Action>,
    },
    /// One of a choice, checked if it is the current one.
    Check {
        label: String,
        checked: bool,
        action: Box<dyn Action>,
    },
    /// A button of a collapsed group: its icon and label, greyed out when it is disabled,
    /// checked when it is selected.
    Button {
        label: String,
        icon: SharedString,
        action: Box<dyn Action>,
        enabled: bool,
        selected: bool,
    },
    /// The name of the entries below, which a collapsed group's menu button had.
    Heading(String),
    Separator,
}

pub struct Item {
    pub id: SharedString,
    pub icon: SharedString,
    pub label: String,
    /// Shown on hover; without one, the label.
    pub tooltip: Option<String>,
    pub size: Size,
    /// What a click does; without one, a click opens `menu`.
    pub action: Option<Box<dyn Action>>,
    /// More commands; with an action as well, the button is split in two.
    pub menu: Vec<MenuEntry>,
    pub enabled: bool,
    pub selected: bool,
}

impl Item {
    fn new(id: impl Into<SharedString>, icon: SharedString, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            tooltip: None,
            size: Size::Large,
            action: None,
            menu: Vec::new(),
            enabled: true,
            selected: false,
        }
    }

    fn action(mut self, action: impl Action) -> Self {
        self.action = Some(Box::new(action));
        self
    }

    fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    fn menu_entry(mut self, label: impl Into<String>, action: impl Action) -> Self {
        self.menu.push(MenuEntry::Command {
            label: label.into(),
            icon: None,
            action: Box::new(action),
        });
        self
    }

    fn menu_icon_entry(
        mut self,
        label: impl Into<String>,
        icon: SharedString,
        action: Box<dyn Action>,
    ) -> Self {
        self.menu.push(MenuEntry::Command { label: label.into(), icon: Some(icon), action });
        self
    }

    fn menu_check_entry(
        mut self,
        label: impl Into<String>,
        checked: bool,
        action: impl Action,
    ) -> Self {
        self.menu.push(MenuEntry::Check { label: label.into(), checked, action: Box::new(action) });
        self
    }

    fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }
}

pub struct Group {
    pub id: &'static str,
    pub caption: String,
    pub items: Vec<Item>,
}

fn group(id: &'static str, items: Vec<Item>) -> Group {
    Group { id, caption: t!(format!("ribbon.group.{id}")).to_string(), items }
}

/// The tabs in order, with their labels: Edit, View, then the diagram tab, named after the
/// diagram's kind.
pub fn tabs(state: &State) -> Vec<(RibbonTab, String)> {
    let mut tabs = vec![
        (RibbonTab::Home, t!("ribbon.tab.home").to_string()),
        (RibbonTab::View, t!("ribbon.tab.view").to_string()),
    ];
    if let Some(p) = &state.props {
        let key = match p.objects {
            true => crate::workspace::NewItem::ObjectDiagram.key(),
            false => diagram_key(p.diagram),
        };
        tabs.push((RibbonTab::Diagram, t!(key).to_string()));
    } else if state.structogram.is_some() {
        tabs.push((RibbonTab::Diagram, t!("kind.structogram").to_string()));
    }
    tabs
}

pub fn diagram_key(kind: DiagramKind) -> String {
    crate::workspace::NewItem::Diagram(kind).key()
}

pub fn groups(tab: RibbonTab, state: &State) -> Vec<Group> {
    match tab {
        RibbonTab::Home => home(state),
        RibbonTab::Diagram => match (&state.props, state.structogram) {
            (Some(p), _) => {
                // On a sequence diagram: whether it shows message numbers, and whether flat ones.
                let numbering = (p.diagram == DiagramKind::Sequence)
                    .then_some((!p.hide_message_numbers, p.flat_message_numbers));
                let notation = match p.diagram {
                    DiagramKind::EntityRelationship => {
                        notation_menu(&ER_NOTATIONS, p.notation, |notation| crate::SetErNotation {
                            notation,
                        })
                    }
                    DiagramKind::DataFlow => {
                        notation_menu(&DFD_NOTATIONS, p.dfd_notation, |notation| {
                            crate::SetDfdNotation { notation }
                        })
                    }
                    _ => Vec::new(),
                };
                let palette = umlcraft_notation::palette::diagram_palette(p);
                let tool = (!state.hand).then_some(state.tool);
                let tips = if p.diagram == DiagramKind::Timing { "timing_" } else { "" };
                diagram_with_tips(&palette, tool, numbering, notation, tips)
            }
            (None, Some(allowed)) => structogram(allowed),
            (None, None) => Vec::new(),
        },
        RibbonTab::View => view(state),
    }
}

fn home(state: &State) -> Vec<Group> {
    let selected = state.has_selection;
    let aligns = [
        ("align-left", "align_left", "menu.align_left", AlignLeft.boxed_clone()),
        ("align-center", "align_center_horizontal", "menu.align_center", AlignCenter.boxed_clone()),
        ("align-right", "align_right", "menu.align_right", AlignRight.boxed_clone()),
        ("align-top", "align_top", "menu.align_top", AlignTop.boxed_clone()),
        ("align-middle", "align_center_vertical", "menu.align_middle", AlignMiddle.boxed_clone()),
        ("align-bottom", "align_bottom", "menu.align_bottom", AlignBottom.boxed_clone()),
    ]
    .map(|(id, icon, label, action)| Item {
        action: Some(action),
        ..Item::new(id, fluent(icon), t!(label)).size(Size::Icon).enabled(state.can_align)
    });
    let mut line_style = Item::new("line-style", fluent("line_style"), t!("menu.line_style"))
        .size(Size::Small)
        .enabled(selected);
    for (shape, key) in LINE_SHAPES {
        line_style = line_style.menu_entry(t!(key), SetLineShape { shape });
    }
    let order = Item::new("order", icons::own_icon("bringToFront"), t!("ribbon.order"))
        .size(Size::Small)
        .enabled(selected)
        .menu_icon_entry(
            t!("menu.bring_to_front"),
            icons::own_icon("bringToFront"),
            BringToFront.boxed_clone(),
        )
        .menu_entry(t!("menu.bring_forward"), BringForward)
        .menu_entry(t!("menu.send_backward"), SendBackward)
        .menu_icon_entry(
            t!("menu.send_to_back"),
            icons::own_icon("sendToBack"),
            SendToBack.boxed_clone(),
        );
    vec![
        group(
            "new",
            vec![
                new_diagram(),
                Item::new("picture", fluent("image"), t!("ribbon.picture"))
                    .action(InsertPicture)
                    .size(Size::Small)
                    .enabled(state.props.is_some()),
            ],
        ),
        group(
            "clipboard",
            vec![
                Item::new("paste", fluent("clipboard_paste"), t!("ribbon.paste"))
                    .action(Paste)
                    .menu_entry(t!("menu.paste_reference"), PasteAsReference)
                    .enabled(state.can_paste),
                Item::new("cut", fluent("cut"), t!("ribbon.cut"))
                    .action(Cut)
                    .size(Size::Small)
                    .enabled(selected),
                Item::new("copy", fluent("copy"), t!("ribbon.copy"))
                    .action(Copy)
                    .size(Size::Small)
                    .enabled(selected),
                // The diagram shown as SVG and PNG.
                Item::new("copy-image", fluent("image_copy"), t!("ribbon.copy_as_image"))
                    .action(CopyImage)
                    .size(Size::Small)
                    .enabled(state.props.is_some() || state.structogram.is_some()),
            ],
        ),
        group(
            "edit",
            vec![
                Item::new("delete", fluent("delete"), t!("ribbon.delete"))
                    .action(DeleteSelection)
                    .enabled(selected),
                Item::new("remove", fluent("dismiss"), t!("ribbon.remove"))
                    .action(RemoveFromDiagram)
                    .size(Size::Small)
                    .enabled(selected),
                Item::new("select-all", fluent("select_all_on"), t!("ribbon.select_all"))
                    .action(SelectAll)
                    .size(Size::Small)
                    .enabled(state.props.is_some()),
            ],
        ),
        group(
            "arrange",
            aligns
                .into_iter()
                .chain([
                    line_style,
                    order,
                    Item::new("wrap", fluent("group"), t!("ribbon.wrap_in_fragment"))
                        .action(WrapInFragment)
                        .size(Size::Small)
                        .enabled(state.can_wrap),
                ])
                .collect(),
        ),
        group(
            "layout",
            vec![
                Item::new("auto-arrange", fluent("flowchart"), t!("ribbon.auto_arrange"))
                    .action(Arrange { direction: None })
                    .menu_entry(
                        t!("menu.arrange_down"),
                        Arrange { direction: Some(Direction::Down) },
                    )
                    .menu_entry(
                        t!("menu.arrange_right"),
                        Arrange { direction: Some(Direction::Right) },
                    )
                    .enabled(state.diagram().is_some_and(layout::can_arrange)),
                Item::new("tidy", fluent("broom"), t!("ribbon.tidy"))
                    .action(Tidy)
                    .size(Size::Small)
                    .enabled(state.diagram().is_some_and(tidy::can_tidy)),
                Item::new("route-lines", fluent("arrow_routing"), t!("ribbon.route_lines"))
                    .action(RouteLines)
                    .size(Size::Small)
                    .enabled(state.diagram().is_some_and(|k| k != DiagramKind::Sequence)),
            ],
        ),
        group(
            "check",
            vec![
                Item::new("check-model", fluent("task_list_square_ltr"), t!("ribbon.check_model"))
                    .action(CheckModel),
            ],
        ),
    ]
}

/// A button whose menu creates a diagram of the chosen kind or a structogram, in the
/// alphabetical order of their names in the language shown.
fn new_diagram() -> Item {
    let mut entries: Vec<(String, SharedString, Box<dyn Action>)> = Vec::new();
    for kind in DiagramKind::ALL {
        let action = NewDiagram { kind, objects: false };
        entries.push((t!(diagram_key(kind)).into(), icons::diagram_icon(kind), Box::new(action)));
        if kind == DiagramKind::Class {
            let action = NewDiagram { kind, objects: true };
            entries.push((
                t!("diagram.object").into(),
                icons::object_diagram_icon(),
                Box::new(action),
            ));
        }
    }
    entries.push((
        t!("kind.structogram").into(),
        icons::structogram_icon(),
        Box::new(NewStructogram),
    ));
    entries.sort_by_cached_key(|(label, ..)| sort_key(label));
    let item = Item::new("new-diagram", fluent("document_add"), t!("ribbon.new_diagram"));
    entries
        .into_iter()
        .fold(item, |item, (label, icon, action)| item.menu_icon_entry(label, icon, action))
}

/// `label` for sorting by the alphabet: without case, an umlaut or accented letter as its
/// base letter, ß as ss and œ, æ as oe, ae, as German and French dictionaries sort.
fn sort_key(label: &str) -> String {
    label
        .to_lowercase()
        .chars()
        .flat_map(|c| match c {
            'ä' | 'à' | 'â' => vec!['a'],
            'ç' => vec!['c'],
            'é' | 'è' | 'ê' | 'ë' => vec!['e'],
            'î' | 'ï' => vec!['i'],
            'ö' | 'ô' => vec!['o'],
            'ü' | 'ù' | 'û' => vec!['u'],
            'ß' => vec!['s', 's'],
            'œ' => vec!['o', 'e'],
            'æ' => vec!['a', 'e'],
            c => vec![c],
        })
        .collect()
}

/// Which group of the diagram tab a tool belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolGroup {
    Select,
    Elements,
    Relations,
    Notes,
}

pub fn tool_group(tool: Tool) -> ToolGroup {
    match tool {
        Tool::Select => ToolGroup::Select,
        Tool::Node(NodeTool::Note) | Tool::Edge(EdgeTool::NoteAnchor) | Tool::Text | Tool::Line => {
            ToolGroup::Notes
        }
        Tool::Node(_) | Tool::Topic => ToolGroup::Elements,
        Tool::Edge(_) | Tool::TopicLink => ToolGroup::Relations,
    }
}

pub fn tool_label(tool: Tool) -> String {
    match tool {
        Tool::Node(NodeTool::Note) => t!("tool.note").to_string(),
        _ => t!(format!("tool.{}", tool.key())).to_string(),
    }
}

#[cfg(test)]
fn diagram(
    tools: &[Tool],
    current: Tool,
    numbering: Option<(bool, bool)>,
    notation: Vec<Item>,
) -> Vec<Group> {
    diagram_with_tips(tools, Some(current), numbering, notation, "")
}

/// [`diagram`], with the tools' tips looked up under `tool_tip.{tips}{key}` first: timing
/// diagrams use the same tools in their own way (`timing_`). With the hand no tool is
/// `current`.
fn diagram_with_tips(
    tools: &[Tool],
    current: Option<Tool>,
    numbering: Option<(bool, bool)>,
    notation: Vec<Item>,
    tips: &str,
) -> Vec<Group> {
    let items = |which: ToolGroup, size: Size| -> Vec<Item> {
        tools
            .iter()
            .filter(|&&tool| tool_group(tool) == which)
            .map(|&tool| {
                let item = Item::new(
                    format!("tool-{}", tool.key()),
                    icons::tool_icon(tool),
                    tool_label(tool),
                )
                .action(SelectTool { tool })
                .size(size)
                .selected(Some(tool) == current);
                // Tools whose name alone does not say how they are used have a `tool_tip` text.
                let locale = rust_i18n::locale();
                let tip = |prefix: &str| {
                    let key = format!("tool_tip.{prefix}{}", tool.key());
                    crate::_rust_i18n_try_translate(&locale, key)
                };
                let own = (!tips.is_empty()).then(|| tip(tips)).flatten();
                match own.or_else(|| tip("")) {
                    Some(tip) => item.tooltip(tip.into_owned()),
                    None => item,
                }
            })
            .collect()
    };
    let numbering = numbering.map_or_else(Vec::new, |(shown, flat)| {
        vec![
            Item::new(
                "message-numbers",
                icons::own_icon("messageNumbers"),
                t!("ribbon.message_numbers"),
            )
            .tooltip(t!("prop.message_numbers"))
            .action(crate::ToggleMessageNumbers)
            .size(Size::Small)
            .selected(shown),
            Item::new(
                "flat-numbers",
                icons::own_icon("flatMessageNumbers"),
                t!("ribbon.flat_numbers"),
            )
            .tooltip(t!("prop.flat_message_numbers"))
            .action(crate::ToggleFlatNumbers)
            .size(Size::Small)
            .selected(flat)
            .enabled(shown),
        ]
    });
    [
        ("select", items(ToolGroup::Select, Size::Large)),
        ("elements", items(ToolGroup::Elements, Size::Large)),
        ("relations", items(ToolGroup::Relations, Size::Small)),
        ("notes", items(ToolGroup::Notes, Size::Small)),
        ("numbering", numbering),
        ("notation", notation),
    ]
    .into_iter()
    .filter(|(_, items)| !items.is_empty())
    .map(|(id, items)| group(id, items))
    .collect()
}

/// The notations an ER diagram can be drawn in: notation, key and icon.
const ER_NOTATIONS: [(ErNotation, &str, &str); 3] = [
    (ErNotation::Chen, "chen", "notationChen"),
    (ErNotation::Ie, "ie", "notationIe"),
    (ErNotation::Idef1x, "idef1x", "notationIdef1x"),
];

/// The notations a data flow diagram can be drawn in, as [`ER_NOTATIONS`].
const DFD_NOTATIONS: [(DfdNotation, &str, &str); 2] = [
    (DfdNotation::DeMarco, "demarco", "notationDemarco"),
    (DfdNotation::GaneSarson, "gane_sarson", "notationGaneSarson"),
];

/// A button for each of `notations`, the `current` one checked, whose click runs the action
/// `action` makes of its notation.
fn notation_menu<N: std::marker::Copy + PartialEq, A: Action>(
    notations: &[(N, &str, &str)],
    current: N,
    action: impl Fn(N) -> A,
) -> Vec<Item> {
    notations
        .iter()
        .map(|&(notation, key, icon)| {
            Item::new(
                format!("notation-{key}"),
                icons::own_icon(icon),
                t!(format!("ribbon.notation.{key}")),
            )
            .tooltip(t!(format!("tool_tip.notation_{key}")))
            .action(action(notation))
            .size(Size::Small)
            .selected(notation == current)
        })
        .collect()
}

/// Inserting elements after the selection (before it with Shift in the context menu), and
/// what the selection allows.
fn structogram(allowed: crate::nsd::Allowed) -> Vec<Group> {
    use umlcraft_nsd::ElementKind as K;
    let insert = |kinds: &[K]| -> Vec<Item> {
        kinds
            .iter()
            .map(|&kind| {
                Item::new(
                    format!("nsd-{}", kind.tag()),
                    icons::nsd_kind_icon(kind),
                    crate::nsd::kind_name(kind),
                )
                .action(crate::nsd::InsertElement { kind, after: true })
                .size(Size::Small)
            })
            .collect()
    };
    let mut color = Item::new("nsd-color", icons::nsd_icon("color"), t!("nsd.color"))
        .size(Size::Small)
        .enabled(allowed.span);
    for (i, c) in crate::nsd::PALETTE.into_iter().enumerate() {
        color = color.menu_entry(t!(format!("nsd.color_{i}")), crate::nsd::SetColor { color: c });
    }
    vec![
        group("nsd_simple", insert(&[K::Instruction, K::Call, K::Jump])),
        group("nsd_branches", insert(&[K::Alternative, K::Case, K::Try, K::Parallel])),
        group("nsd_loops", insert(&[K::For, K::While, K::Repeat, K::Forever])),
        group(
            "nsd_element",
            vec![
                Item::new("nsd-edit", fluent("pen"), t!("nsd.edit"))
                    .action(crate::nsd::EditElement)
                    .enabled(allowed.edit),
                color,
                Item::new("nsd-disabled", icons::nsd_icon("disabled"), t!("nsd.disabled"))
                    .action(crate::nsd::ToggleDisabled)
                    .size(Size::Small)
                    .enabled(allowed.span)
                    .selected(allowed.disabled),
                Item::new("nsd-add-branch", icons::nsd_icon("addBranch"), t!("nsd.add_branch"))
                    .action(crate::nsd::AddBranch)
                    .size(Size::Small)
                    .enabled(allowed.branching),
                Item::new(
                    "nsd-remove-branch",
                    icons::nsd_icon("removeBranch"),
                    t!("nsd.remove_branch"),
                )
                .action(crate::nsd::RemoveBranch)
                .size(Size::Small)
                .enabled(allowed.branching),
            ],
        ),
    ]
}

fn view(state: &State) -> Vec<Group> {
    // The theme chosen, not the one a click switches to.
    let (theme_icon, theme_label) = match state.theme {
        None => ("dark_theme", t!("settings.system_theme")),
        Some(false) => ("weather_sunny", t!("ribbon.light")),
        Some(true) => ("weather_moon", t!("ribbon.dark")),
    };
    vec![
        group(
            "zoom",
            vec![
                Item::new("zoom-fit", fluent("zoom_fit"), t!("toolbar.zoom_fit")).action(ZoomToFit),
                Item::new("zoom-in", fluent("zoom_in"), t!("menu.zoom_in"))
                    .action(ZoomIn)
                    .size(Size::Small),
                Item::new("zoom-out", fluent("zoom_out"), t!("menu.zoom_out"))
                    .action(ZoomOut)
                    .size(Size::Small),
                Item::new("zoom-reset", fluent("ratio_one_to_one"), t!("menu.zoom_reset"))
                    .action(ResetZoom)
                    .size(Size::Small),
                Item::new("hand", fluent("hand_left"), t!("tool.hand"))
                    .action(UseHand)
                    .tooltip(t!("tool_tip.hand"))
                    .selected(state.hand),
            ],
        ),
        group(
            "panels",
            vec![
                Item::new("model-tree", fluent("panel_left"), t!("ribbon.model_tree"))
                    .action(ToggleModelTree)
                    .selected(state.panels.0),
                Item::new("properties", fluent("panel_right"), t!("ribbon.properties"))
                    .action(ToggleProperties)
                    .selected(state.panels.1),
            ],
        ),
        group(
            "appearance",
            vec![
                Item::new("theme", fluent(theme_icon), theme_label)
                    .menu_check_entry(
                        t!("settings.system_theme"),
                        state.theme.is_none(),
                        SetTheme { dark: None },
                    )
                    .menu_check_entry(
                        t!("ribbon.light"),
                        state.theme == Some(false),
                        SetTheme { dark: Some(false) },
                    )
                    .menu_check_entry(
                        t!("ribbon.dark"),
                        state.theme == Some(true),
                        SetTheme { dark: Some(true) },
                    ),
                language_menu(state.language.as_deref()),
                scale_menu(state.interface_scale),
                Item::new("settings", fluent("settings"), t!("toolbar.settings"))
                    .action(OpenSettings),
            ],
        ),
    ]
}

/// The button for the interface's size: it shows the size chosen, its menu the others.
fn scale_menu(chosen: u16) -> Item {
    let item = Item::new("interface-scale", fluent("text_font_size"), format!("{chosen}\u{a0}%"))
        .tooltip(t!("settings.interface_scale"));
    crate::settings::SCALES.into_iter().fold(item, |item, percent| {
        let label = format!("{percent}\u{a0}%");
        item.menu_check_entry(label, percent == chosen, SetInterfaceScale { percent })
    })
}

/// The language button: it shows the language chosen, each in its own name, and its menu
/// chooses the system's or one of the locale files.
fn language_menu(chosen: Option<&str>) -> Item {
    let system = t!("settings.system_language").into_owned();
    let languages = crate::settings::languages();
    let label = chosen
        .and_then(|code| languages.iter().find(|(c, _)| c == code))
        .map_or_else(|| system.clone(), |(_, name)| name.clone());
    let item = Item::new("language", fluent("local_language"), label).menu_check_entry(
        system,
        chosen.is_none(),
        SetLanguage { code: None },
    );
    languages.into_iter().fold(item, |item, (code, name)| {
        let checked = chosen == Some(code.as_str());
        item.menu_check_entry(name, checked, SetLanguage { code: Some(code) })
    })
}

// ----- Width --------------------------------------------------------------------------------

// The sizes [`render`] lays the groups out with, in pixels.
const LARGE_MIN: f32 = 56.0;
/// A button's padding on both sides (`px_1p5`).
const BUTTON_PADDING: f32 = 12.0;
/// A small button's icon.
const SMALL_ICON: f32 = 20.0;
/// Between a small button's icon and its label (`gap_1p5`).
const SMALL_GAP: f32 = 6.0;
/// Between the large buttons and columns of a group (`gap_1`).
const COLUMN_GAP: f32 = 4.0;
/// A group's padding on both sides (`px_3`) and the line after it.
const GROUP_PADDING: f32 = 25.0;
/// A caret and the gap before it.
const CARET: f32 = 14.0;

/// How wide a text is in the user interface's font at a size, as the ribbon draws it.
pub fn text_width(window: &Window, cx: &App) -> impl Fn(&str, Pixels) -> f32 {
    let text = window.text_system().clone();
    let family = cx.theme().font_family.clone();
    move |label, size| {
        if label.is_empty() {
            return 0.0;
        }
        let run = TextRun { len: label.len(), font: font(family.clone()), ..Default::default() };
        f32::from(text.shape_line(label.to_owned().into(), size, &[run], None).width())
    }
}

/// A large button's label on two lines, broken as Office does: a single word stays on the
/// first line, a longer label breaks at the space that leaves its longer line shortest.
pub fn label_lines(label: &str) -> (&str, &str) {
    label
        .match_indices(' ')
        .map(|(i, _)| (&label[..i], &label[i + 1..]))
        .min_by_key(|(first, second)| first.chars().count().max(second.chars().count()))
        .unwrap_or((label, ""))
}

/// How wide the groups are with labels, each text measured by `measure` (text, font size).
#[cfg(test)]
fn width(groups: &[Group], measure: impl Fn(&str, Pixels) -> f32) -> f32 {
    groups.iter().map(|g| group_width(g, &measure)).sum()
}

/// How wide a group is, its line after it included.
fn group_width(g: &Group, measure: impl Fn(&str, Pixels) -> f32) -> f32 {
    let label_width = |label: &str| measure(label, px(LABEL));
    // The widths of the group's large buttons and columns of small ones, in order.
    let mut parts: Vec<f32> = Vec::new();
    let mut column: Vec<f32> = Vec::new();
    let flush = |column: &mut Vec<f32>, parts: &mut Vec<f32>| {
        if let Some(widest) = column.iter().copied().reduce(f32::max) {
            parts.push(widest);
        }
        column.clear();
    };
    for item in &g.items {
        let caret = if item.menu.is_empty() { 0.0 } else { CARET };
        match item.size {
            Size::Large => {
                flush(&mut column, &mut parts);
                let (first, second) = label_lines(&item.label);
                let label = label_width(first).max(label_width(second) + caret);
                parts.push((label + BUTTON_PADDING).max(LARGE_MIN));
            }
            Size::Small | Size::Icon => {
                let label = match item.size {
                    Size::Small => SMALL_GAP + label_width(&item.label),
                    _ => 0.0,
                };
                // A small button with a menu and no action of its own has a caret.
                let caret = if item.action.is_none() { caret } else { 0.0 };
                column.push(SMALL_ICON + label + caret + BUTTON_PADDING);
                if column.len() == 3 {
                    flush(&mut column, &mut parts);
                }
            }
        }
    }
    flush(&mut column, &mut parts);
    let gaps = COLUMN_GAP * parts.len().saturating_sub(1) as f32;
    let buttons = parts.iter().sum::<f32>() + gaps;
    buttons.max(measure(&g.caption, px(CAPTION))) + GROUP_PADDING
}

/// How a group shrinks, one step after the other: its large buttons become small ones, its
/// small buttons lose their labels, it folds into one button. Each step tells whether it
/// changed the group.
const STEPS: [fn(&mut Group) -> bool; 3] = [small_buttons, without_labels, collapsed];

/// The groups `make` builds as they fit into `room` pixels, and whether they show icons only.
/// As in Office the groups shrink one at a time from the right until the ribbon fits: first
/// the large buttons of a group with several become small ones, their labels beside their
/// icons, three to a column, group after group; then the small buttons lose their labels,
/// group after group; then the groups fold into a button each. Shrinking a group on the left
/// may leave room for one on the right: from the left, each group then takes back what fits.
/// When even folded groups are too wide, the ribbon shows icons only.
pub fn fit(
    make: impl Fn() -> Vec<Group>,
    room: f32,
    measure: impl Fn(&str, Pixels) -> f32,
) -> (Vec<Group>, bool) {
    let groups = make();
    let n = groups.len();
    // The width of each group after each step (`widths[group][level]`, level 0 as built), and
    // which groups each step changed (`changed[step]`).
    let mut widths: Vec<Vec<f32>> = groups.iter().map(|g| vec![group_width(g, &measure)]).collect();
    if widths.iter().map(|w| w[0]).sum::<f32>() <= room {
        return (groups, false);
    }
    let mut shrunk = groups;
    let mut changed: Vec<Vec<bool>> = Vec::new();
    for step in STEPS {
        let mut row = Vec::new();
        for (g, w) in shrunk.iter_mut().zip(&mut widths) {
            row.push(step(g));
            w.push(group_width(g, &measure));
        }
        changed.push(row);
    }

    let total = |levels: &[usize]| -> f32 { levels.iter().zip(&widths).map(|(&l, w)| w[l]).sum() };
    let mut levels = vec![0; n];
    let mut fits = false;
    'shrink: for (step, changed) in changed.iter().enumerate() {
        for i in (0..n).rev() {
            levels[i] = step + 1;
            if changed[i] && total(&levels) <= room {
                fits = true;
                break 'shrink;
            }
        }
    }
    if !fits {
        return (make(), true);
    }
    for i in 0..n {
        while levels[i] > 0 {
            let mut fewer = levels.clone();
            fewer[i] -= 1;
            if total(&fewer) > room {
                break;
            }
            levels = fewer;
        }
    }

    let mut groups = make();
    for (g, &level) in groups.iter_mut().zip(&levels) {
        for step in &STEPS[..level] {
            step(g);
        }
    }
    (groups, false)
}

/// Turns the large buttons of a group with more than two into small ones; whether any changed.
/// A large split button or menu has no small form: it keeps its size.
fn small_buttons(group: &mut Group) -> bool {
    let large = |i: &Item| i.size == Size::Large && i.menu.is_empty();
    if group.items.iter().filter(|i| large(i)).count() <= 2 {
        return false;
    }
    for item in group.items.iter_mut().filter(|i| large(i)) {
        item.size = Size::Small;
    }
    true
}

/// Folds a group of several buttons into one large button named after the group, which opens
/// the group's buttons as a menu, as Office does last; whether the group had several. The
/// button shows the selected tool's icon, else the first button's, and is selected with it.
fn collapsed(group: &mut Group) -> bool {
    if group.items.len() < 2 {
        return false;
    }
    let items = std::mem::take(&mut group.items);
    let shown = items.iter().find(|i| i.selected).unwrap_or(&items[0]);
    let mut button = Item::new(format!("group-{}-collapsed", group.id), shown.icon.clone(), "");
    button.label = std::mem::take(&mut group.caption);
    button.selected = items.iter().any(|i| i.selected);
    for item in items {
        match item.action {
            Some(action) => button.menu.push(MenuEntry::Button {
                label: item.label,
                icon: item.icon,
                action,
                enabled: item.enabled,
                selected: item.selected,
            }),
            // A menu button's entries under its name, between lines.
            None if item.enabled => {
                if !button.menu.is_empty() {
                    button.menu.push(MenuEntry::Separator);
                }
                button.menu.push(MenuEntry::Heading(item.label));
            }
            None => continue,
        }
        if !item.menu.is_empty() {
            button.menu.extend(item.menu);
        }
    }
    group.items = vec![button];
    true
}

/// Takes the labels off a group's small buttons; whether any had one.
fn without_labels(group: &mut Group) -> bool {
    let mut changed = false;
    for item in group.items.iter_mut().filter(|i| i.size == Size::Small) {
        item.size = Size::Icon;
        changed = true;
    }
    changed
}

// ----- Drawing ------------------------------------------------------------------------------

/// Room for a large button: its icon and two lines of label.
const HEIGHT: f32 = 84.0;
/// The tab strip above the ribbon card.
/// The size of the buttons' labels, between the tabs' and the captions'.
const LABEL: f32 = 13.0;
/// The size of the groups' captions below their buttons.
const CAPTION: f32 = 11.0;
/// A line of a large button's label.
const LABEL_LINE: Rems = ui(16.0);
/// The lower part of a split button, with the label.
const SPLIT_LOWER: f32 = 36.0;
/// A large button's icon; with icons only, a smaller one.
const LARGE_ICON: Rems = ui(28.0);
const COMPACT_ICON: Rems = ui(22.0);
/// A small button's icon, and the title bar's.
pub const SMALL_ICON_SIZE: Rems = ui(20.0);

/// Background and text of the open tab and of a selected button: navy on a pale blue in the
/// light theme, pale blue on a dark blue in the dark one (the theme's own blue is too loud).
pub(crate) fn selected_colors(cx: &App) -> (Hsla, Hsla) {
    let hue = 213.0 / 360.0;
    if cx.theme().is_dark() {
        (hsla(hue, 0.45, 0.27, 1.0), hsla(hue, 0.85, 0.86, 1.0))
    } else {
        (hsla(hue, 0.80, 0.91, 1.0), hsla(hue, 0.62, 0.30, 1.0))
    }
}

/// Sends `action` to the view shown (`focus`), wherever the keyboard focus is, as the menus do:
/// after a click in the tree a structogram's commands still reach the structogram.
fn dispatch(
    action: &dyn Action,
    focus: &FocusHandle,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let action = action.boxed_clone();
    let focus = focus.clone();
    move |_, window, cx| focus.dispatch_action(action.as_ref(), window, cx)
}

type Entries = Rc<Vec<MenuEntry>>;

fn entries_menu(
    entries: Entries,
    focus: FocusHandle,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |mut menu, _, _| {
        for entry in entries.iter() {
            menu = match entry {
                MenuEntry::Command { label, icon: Some(icon), action } => menu.menu_with_icon(
                    label.clone(),
                    shell::icon(icon.clone()),
                    action.boxed_clone(),
                ),
                MenuEntry::Command { label, icon: None, action } => {
                    menu.menu(label.clone(), action.boxed_clone())
                }
                MenuEntry::Check { label, checked, action } => {
                    menu.menu_with_check(label.clone(), *checked, action.boxed_clone())
                }
                MenuEntry::Button { label, icon, action, enabled, selected } => menu.item(
                    PopupMenuItem::new(label.clone())
                        .icon(shell::icon(icon.clone()))
                        .action(action.boxed_clone())
                        .disabled(!enabled)
                        .checked(*selected),
                ),
                MenuEntry::Heading(label) => menu.label(label.clone()),
                MenuEntry::Separator => menu.separator(),
            };
        }
        // A button keeps its icon, its check goes to the right.
        if entries.iter().any(|e| matches!(e, MenuEntry::Button { .. })) {
            menu = menu.check_side(Side::Right);
        }
        menu.action_context(focus.clone())
    }
}

fn large_button(mut item: Item, compact: bool, focus: &FocusHandle, cx: &App) -> AnyElement {
    let icon = shell::icon(item.icon.clone()).size(if compact { COMPACT_ICON } else { LARGE_ICON });
    let menu: Entries = Rc::new(std::mem::take(&mut item.menu));
    let caret = (!menu.is_empty())
        .then(|| Icon::new(IconName::ChevronDown).size_3().text_color(cx.theme().muted_foreground));
    // Two lines, a caret after the second, as Office labels its large buttons, so that their
    // icons stay level; with icons only, the caret alone.
    let label = if compact {
        v_flex().items_center().children(caret)
    } else {
        let (first, second) = label_lines(&item.label);
        v_flex()
            .items_center()
            .text_size(ui(LABEL))
            .line_height(LABEL_LINE)
            .child(div().h(LABEL_LINE).child(first.to_string()))
            .child(h_flex().h(LABEL_LINE).gap_0p5().child(second.to_string()).children(caret))
    };
    let content = |label: Div| v_flex().items_center().gap_1().child(icon.clone()).child(label);
    let (selected_bg, selected_text) = selected_colors(cx);
    let base = |id: SharedString| {
        Button::new(id)
            .ghost()
            .min_w(ui(if compact { 38.0 } else { LARGE_MIN }))
            .px_1p5()
            .disabled(!item.enabled)
            .selected(item.selected)
            .when(item.selected, |b| b.bg(selected_bg).text_color(selected_text))
            .tooltip(item.tooltip.clone().unwrap_or_else(|| item.label.clone()))
    };
    match &item.action {
        Some(action) if menu.is_empty() => base(item.id.clone())
            .h(ui(HEIGHT - 8.0))
            .child(content(label))
            .on_click(dispatch(action.as_ref(), focus))
            .into_any_element(),
        // Split: the upper part runs the action, the lower one, the label, opens the menu.
        Some(action) => v_flex()
            .child(
                base(item.id.clone())
                    .h(ui(HEIGHT - 8.0 - SPLIT_LOWER))
                    .child(icon.clone())
                    .on_click(dispatch(action.as_ref(), focus)),
            )
            .child(
                base(format!("{}-menu", item.id).into())
                    .h(ui(SPLIT_LOWER))
                    .accessibility_label(t!("ribbon.menu_label", label = item.label))
                    .child(label)
                    .dropdown_menu(entries_menu(menu, focus.clone())),
            )
            .into_any_element(),
        None => base(item.id.clone())
            .h(ui(HEIGHT - 8.0))
            .child(content(label))
            .dropdown_menu(entries_menu(menu, focus.clone()))
            .into_any_element(),
    }
}

fn small_button(mut item: Item, compact: bool, focus: &FocusHandle, cx: &App) -> AnyElement {
    let label = item.size == Size::Small && !compact;
    let (selected_bg, selected_text) = selected_colors(cx);
    let button = Button::new(item.id.clone())
        .ghost()
        .xsmall()
        .h(ui(24.0))
        .px_1p5()
        .text_size(ui(LABEL))
        // The icon as large as fits the row of 24 px, for the fine UML line ends. A child, not
        // `Button::icon`, which sizes it after the button.
        .child(
            h_flex()
                .gap_1p5()
                .child(shell::icon(item.icon.clone()).size(SMALL_ICON_SIZE))
                .when(label, |this| this.child(item.label.clone())),
        )
        .tooltip(item.tooltip.clone().unwrap_or_else(|| item.label.clone()))
        .disabled(!item.enabled)
        .selected(item.selected)
        .when(item.selected, |b| b.bg(selected_bg).text_color(selected_text));
    match &item.action {
        Some(action) => button.on_click(dispatch(action.as_ref(), focus)).into_any_element(),
        None => {
            let menu: Entries = Rc::new(std::mem::take(&mut item.menu));
            button
                .dropdown_caret(true)
                .dropdown_menu(entries_menu(menu, focus.clone()))
                .into_any_element()
        }
    }
}

fn group_view(group: Group, compact: bool, focus: &FocusHandle, cx: &App) -> impl IntoElement {
    let mut row = h_flex().gap_1().items_start().h(ui(HEIGHT - 8.0));
    let mut column: Vec<AnyElement> = Vec::new();
    let flush = |row: Div, column: &mut Vec<AnyElement>| {
        if column.is_empty() {
            row
        } else {
            // Icons line up at the left of the column, the column in the middle of the row.
            row.child(
                v_flex()
                    .h_full()
                    .gap_0p5()
                    .items_start()
                    .justify_center()
                    .children(column.drain(..)),
            )
        }
    };
    for item in group.items {
        match item.size {
            Size::Large => {
                row = flush(row, &mut column);
                row = row.child(large_button(item, compact, focus, cx));
            }
            Size::Small | Size::Icon => {
                column.push(small_button(item, compact, focus, cx));
                if column.len() == 3 {
                    row = flush(row, &mut column);
                }
            }
        }
    }
    row = flush(row, &mut column);

    let caption = div()
        .h(ui(18.0))
        .flex()
        .items_center()
        .text_size(ui(CAPTION))
        .text_color(cx.theme().muted_foreground)
        .child(group.caption);
    v_flex()
        .id(SharedString::from(format!("group-{}", group.id)))
        .flex_shrink_0()
        .items_center()
        .px_3()
        .child(row)
        .child(caption)
}

/// A tab of the strip: its label and below it a short bar, blue under the open tab and grey
/// under the one the mouse is over.
fn tab_view(id: SharedString, label: &str, selected: bool, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (_, accent) = selected_colors(cx);
    v_flex()
        .id(id)
        .group("ribbon-tab")
        .px_2()
        .pt_1()
        .text_sm()
        .cursor_pointer()
        .when(selected, |this| this.text_color(accent))
        // Every tab is as wide as its label in bold, an invisible copy holding the place, so
        // that selecting one does not shift the others.
        .child(
            div()
                .relative()
                .child(
                    div().font_semibold().text_color(transparent_black()).child(label.to_owned()),
                )
                .child(
                    h_flex()
                        .absolute()
                        .inset_0()
                        .justify_center()
                        .when(selected, |this| this.font_semibold())
                        .child(label.to_owned()),
                ),
        )
        .child(
            div()
                .mt(px(1.0))
                .h(px(2.0))
                .rounded_full()
                .when(selected, |this| this.bg(accent))
                .when(!selected, |this| this.group_hover("ribbon-tab", |s| s.bg(theme.border))),
        )
}

/// How wide [`tab_strip`] is with tabs of these labels, at an interface scale of 100 %.
pub fn strip_width<'a>(
    labels: impl Iterator<Item = &'a str>,
    measure: impl Fn(&str, Pixels) -> f32,
) -> f32 {
    // Each has its padding and a gap; the bold label is a little wider than the measured one.
    labels.map(|label| measure(label, px(14.0)) * 1.08 + 20.0).sum()
}

/// The tabs, in the title bar: File, which opens the file page, then the ribbon's own tabs.
/// `active` is none while the file page is open or the ribbon folded.
pub fn tab_strip(
    file_label: &str,
    tabs: &[(RibbonTab, String)],
    active: Option<RibbonTab>,
    file_open: bool,
    cx: &App,
) -> Div {
    let file = tab_view("ribbon-tab-file".into(), file_label, file_open, cx)
        .on_click(|_, window, cx| window.dispatch_action(Box::new(OpenFilePage), cx));
    h_flex().flex_none().gap_1().child(file).children(tabs.iter().map(|(tab, label)| {
        let tab = *tab;
        let id = SharedString::from(format!("ribbon-tab-{tab:?}"));
        tab_view(id, label, active == Some(tab), cx)
            // A double click folds the ribbon to its tabs, or unfolds it.
            .on_click(move |event, window, cx| {
                if event.click_count() >= 2 {
                    window.dispatch_action(Box::new(ToggleRibbon), cx);
                } else {
                    window.dispatch_action(Box::new(SelectRibbonTab { tab }), cx);
                }
            })
    }))
}

/// The ribbon card: the open tab's groups.
pub fn render(groups: Vec<Group>, compact: bool, focus: &FocusHandle, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    // A short line between groups, from the buttons' top to the captions' bottom.
    let line = || div().flex_none().w(px(1.0)).my_1().bg(theme.border);
    let mut row = h_flex().px_1().pt_1().pb_0p5().items_stretch();
    for (i, group) in groups.into_iter().enumerate() {
        if i > 0 {
            row = row.child(line());
        }
        row = row.child(group_view(group, compact, focus, cx));
    }
    shell::panel_card(cx).id("ribbon").min_w_0().overflow_hidden().child(row)
}

#[cfg(test)]
mod tests {
    // No glob import: gpui_kit's `test` macro would shadow the built-in `#[test]`.
    use super::{
        Group, MenuEntry, RibbonTab, Size, State, diagram, diagram_key, fit, groups, label_lines,
        sort_key, tabs, view, width,
    };
    use umlcraft_model::{DiagramKind, DiagramProps, ElementKind, ErNotation};
    use umlcraft_notation::palette::{self, EdgeTool, Tool};

    fn props(kind: DiagramKind) -> DiagramProps {
        match ElementKind::diagram(kind) {
            ElementKind::Diagram(p) => p,
            _ => unreachable!(),
        }
    }

    #[test]
    fn new_diagram_lists_its_kinds_by_the_alphabet() {
        let sorted = |locale: &str| {
            let mut keys: Vec<String> = DiagramKind::ALL.into_iter().map(diagram_key).collect();
            keys.extend(["diagram.object".to_owned(), "kind.structogram".to_owned()]);
            let mut labels: Vec<String> =
                keys.iter().map(|k| rust_i18n::t!(k.as_str(), locale = locale).into()).collect();
            labels.sort_by_cached_key(|l| sort_key(l));
            labels
        };
        assert_eq!(
            sorted("de"),
            [
                "Aktivitätsdiagramm",
                "Anforderungsdiagramm",
                "Anforderungstabelle",
                "Anwendungsfalldiagramm",
                "CRUD-Matrix",
                "Datenflussdiagramm",
                "ER-Diagramm",
                "Flussdiagramm",
                "Klassendiagramm",
                "Kommunikationsdiagramm",
                "Komponentendiagramm",
                "Kompositionsstrukturdiagramm",
                "Mindmap",
                "Objektdiagramm",
                "Sequenzdiagramm",
                "Struktogramm",
                "Timing-Diagramm",
                "Traceability-Map",
                "Verteilungsdiagramm",
                "Zustandsdiagramm",
            ]
        );
        assert_eq!(
            sorted("en"),
            [
                "Activity diagram",
                "Class diagram",
                "Communication diagram",
                "Component diagram",
                "Composite structure diagram",
                "CRUD matrix",
                "Data flow diagram",
                "Deployment diagram",
                "ER diagram",
                "Flowchart",
                "Mind map",
                "Object diagram",
                "Requirement diagram",
                "Requirement table",
                "Sequence diagram",
                "State machine diagram",
                "Structogram",
                "Timing diagram",
                "Traceability map",
                "Use case diagram",
            ]
        );
        // "é" sorts as "e", not after "z".
        assert_eq!(
            sorted("fr"),
            [
                "Carte de traçabilité",
                "Carte mentale",
                "Diagramme d'activité",
                "Diagramme d'états-transitions",
                "Diagramme d'exigences",
                "Diagramme d'objets",
                "Diagramme de cas d'utilisation",
                "Diagramme de classes",
                "Diagramme de communication",
                "Diagramme de composants",
                "Diagramme de déploiement",
                "Diagramme de flux de données",
                "Diagramme de séquence",
                "Diagramme de structure composite",
                "Diagramme de timing",
                "Diagramme entité-association",
                "Matrice CRUD",
                "Organigramme",
                "Structogramme",
                "Tableau des exigences",
            ]
        );
    }

    #[test]
    fn sorting_folds_accents_to_their_letter() {
        assert_eq!(sort_key("Été"), "ete");
        assert_eq!(sort_key("Œuvre, ça, Übung, Straße"), "oeuvre, ca, ubung, strasse");
    }

    #[test]
    fn every_tool_of_every_diagram_kind_is_in_one_group() {
        let every = DiagramKind::ALL.into_iter().flat_map(|kind| {
            ErNotation::ALL.map(|notation| DiagramProps { notation, ..props(kind) })
        });
        for p in every {
            let tools = palette::diagram_palette(&p);
            let notations = super::notation_menu(&super::ER_NOTATIONS, p.notation, |notation| {
                crate::SetErNotation { notation }
            });
            let groups = diagram(&tools, Tool::Select, None, notations);
            for tool in tools {
                let id = format!("tool-{}", tool.key());
                let found = groups.iter().flat_map(|g| &g.items).filter(|i| i.id == id).count();
                assert_eq!(found, 1, "{:?} {:?}: {tool:?}", p.diagram, p.notation);
            }
        }
    }

    #[test]
    fn an_object_diagram_starts_its_groups_with_object_and_link() {
        let tools =
            palette::diagram_palette(&DiagramProps { objects: true, ..props(DiagramKind::Class) });
        let groups = diagram(&tools, Tool::Select, None, Vec::new());
        let first = |id: &str| groups.iter().find(|g| g.id == id).map(|g| g.items[0].id.clone());
        assert_eq!(first("elements").as_deref(), Some("tool-object"));
        assert_eq!(first("relations").as_deref(), Some("tool-link"));
    }

    #[test]
    fn labels_break_where_the_longer_line_is_shortest() {
        assert_eq!(label_lines("Einfügen"), ("Einfügen", ""));
        assert_eq!(label_lines("Neues Diagramm"), ("Neues", "Diagramm"));
        assert_eq!(label_lines("Wrap in a fragment"), ("Wrap in a", "fragment"));
        assert_eq!(label_lines("Linien neu führen"), ("Linien", "neu führen"));
    }

    #[test]
    fn the_view_tab_chooses_the_language_from_a_menu() {
        let state = State {
            props: None,
            structogram: None,
            tool: Tool::Select,
            has_selection: false,
            can_align: false,
            can_paste: false,
            can_wrap: false,
            theme: None,
            interface_scale: 100,
            hand: false,
            panels: (true, true),
            language: Some("de".into()),
        };
        let groups = view(&state);
        let item = groups.iter().flat_map(|g| &g.items).find(|i| i.id == "language").unwrap();
        // Like the theme: the button shows the choice and opens the menu.
        assert!(item.action.is_none());
        assert_eq!(item.label, "Deutsch");
        let entries: Vec<(&str, bool)> = item
            .menu
            .iter()
            .filter_map(|e| match e {
                MenuEntry::Check { label, checked, .. } => Some((label.as_str(), *checked)),
                _ => None,
            })
            .collect();
        // The system's language first, then every locale file.
        assert_eq!(entries.len(), crate::settings::languages().len() + 1);
        assert!(!entries[0].1);
        assert!(entries.contains(&("Deutsch", true)));
        assert!(entries.contains(&("English", false)));
    }

    #[test]
    fn the_diagram_tab_is_there_only_with_a_diagram() {
        let mut state = State {
            props: None,
            structogram: None,
            tool: Tool::Select,
            has_selection: false,
            can_align: false,
            can_paste: false,
            can_wrap: false,
            theme: None,
            interface_scale: 100,
            hand: false,
            panels: (true, true),
            language: None,
        };
        assert!(!tabs(&state).iter().any(|(t, _)| *t == RibbonTab::Diagram));
        state.props = Some(props(DiagramKind::Class));
        // Edit and View come first and keep their place; the diagram's tab follows them.
        let order: Vec<RibbonTab> = tabs(&state).into_iter().map(|(t, _)| t).collect();
        assert_eq!(order, [RibbonTab::Home, RibbonTab::View, RibbonTab::Diagram]);
        state.props = None;
        state.structogram = Some(crate::nsd::Allowed::default());
        assert!(tabs(&state).iter().any(|(t, _)| *t == RibbonTab::Diagram));
    }

    /// The ribbon's width follows the measured labels, not their number of characters: a
    /// narrower font makes a narrower ribbon.
    #[test]
    fn the_width_comes_from_the_measured_labels() {
        let state = State {
            props: None,
            structogram: None,
            tool: Tool::Select,
            has_selection: false,
            can_align: false,
            can_paste: false,
            can_wrap: false,
            theme: None,
            interface_scale: 100,
            hand: false,
            panels: (true, true),
            language: None,
        };
        let groups = groups(RibbonTab::Home, &state);
        let by = |px: f32| width(&groups, |text: &str, _| text.chars().count() as f32 * px);
        assert!(by(6.0) < by(7.0));
        // Without text, what is left are the buttons' icons and paddings.
        assert!(by(0.0) > 0.0 && by(0.0) < by(6.0));
    }

    #[test]
    fn labels_go_one_step_at_a_time() {
        let make = || {
            let tools = palette::diagram_palette(&props(DiagramKind::Class));
            diagram(&tools, Tool::Select, None, Vec::new())
        };
        let measure = |text: &str, _| text.chars().count() as f32 * 7.0;
        let sizes = |groups: &[Group], id: &str| -> Vec<Size> {
            let g = groups.iter().find(|g| g.id == id).unwrap();
            g.items.iter().map(|i| i.size).collect()
        };
        let full = width(&make(), measure);
        let (groups, compact) = fit(make, full, measure);
        assert!(!compact && sizes(&groups, "elements").contains(&Size::Large));

        // A little less room: the elements become small buttons, labelled; Select stays large.
        let (groups, compact) = fit(make, full - 1.0, measure);
        assert!(!compact);
        assert!(sizes(&groups, "elements").iter().all(|&s| s == Size::Small));
        assert_eq!(sizes(&groups, "select"), [Size::Large]);
        assert!(sizes(&groups, "relations").iter().all(|&s| s == Size::Small));
        let small = width(&groups, measure);

        // Less still: the small buttons lose their labels group by group from the right, the
        // notes first, the relationships still labelled.
        let (groups, compact) = fit(make, small - 1.0, measure);
        assert!(!compact);
        assert!(sizes(&groups, "notes").iter().all(|&s| s == Size::Icon));
        assert!(sizes(&groups, "relations").iter().all(|&s| s == Size::Small));
        assert!(sizes(&groups, "elements").iter().all(|&s| s == Size::Small));

        // Then the relationships, then the elements; with less room still, icons only.
        let icons = |groups: &mut Vec<Group>, id: &str| {
            let g = groups.iter_mut().find(|g| g.id == id).unwrap();
            g.items.iter_mut().for_each(|i| i.size = Size::Icon);
        };
        let mut all = groups;
        icons(&mut all, "relations");
        let (groups, _) = fit(make, width(&all, measure), measure);
        assert!(sizes(&groups, "relations").iter().all(|&s| s == Size::Icon));
        assert!(sizes(&groups, "elements").iter().all(|&s| s == Size::Small));
        icons(&mut all, "elements");

        // Then the groups fold into a button each from the right, the notes first: a menu of
        // their buttons, with their icons; the selected tool's group is selected.
        let (groups, compact) = fit(make, width(&all, measure) - 1.0, measure);
        assert!(!compact);
        let notes = groups.iter().find(|g| g.id == "notes").unwrap();
        assert_eq!(notes.items.len(), 1);
        assert!(notes.caption.is_empty() && !notes.items[0].label.is_empty());
        assert!(notes.items[0].action.is_none() && !notes.items[0].selected);
        assert!(notes.items[0].menu.iter().all(|e| matches!(e, MenuEntry::Button { .. })));
        assert!(sizes(&groups, "relations").iter().all(|&s| s == Size::Icon));

        // Only when every group is folded and still too wide, icons only.
        let mut folded = make();
        folded.iter_mut().for_each(|g| {
            super::collapsed(g);
        });
        let (groups, compact) = fit(make, width(&folded, measure), measure);
        assert!(!compact && groups.iter().all(|g| g.items.len() == 1));
        assert!(groups.iter().find(|g| g.id == "select").unwrap().items[0].action.is_some());
        let (_, compact) = fit(make, 100.0, measure);
        assert!(compact);
    }

    #[test]
    fn a_folded_group_shows_its_selected_tool() {
        let tools = palette::diagram_palette(&props(DiagramKind::Class));
        let mut groups = diagram(&tools, Tool::Edge(EdgeTool::Generalization), None, Vec::new());
        let relations = groups.iter_mut().find(|g| g.id == "relations").unwrap();
        let icon = relations.items.iter().find(|i| i.selected).unwrap().icon.clone();
        assert!(super::collapsed(relations));
        assert!(relations.items[0].selected);
        assert_eq!(relations.items[0].icon, icon);
        let checked = relations.items[0]
            .menu
            .iter()
            .filter(|e| matches!(e, MenuEntry::Button { selected: true, .. }));
        assert_eq!(checked.count(), 1);
    }

    #[test]
    fn groups_take_back_what_fits() {
        // An activity diagram's many elements lose their labels last; the room that leaves
        // gives the notes and relationships theirs back.
        let make = || {
            let tools = palette::diagram_palette(&props(DiagramKind::Activity));
            diagram(&tools, Tool::Select, None, Vec::new())
        };
        let measure = |text: &str, _| text.chars().count() as f32 * 7.0;
        let mut bare = make();
        bare.iter_mut().for_each(|g| {
            super::small_buttons(g);
            super::without_labels(g);
        });
        let (groups, compact) = fit(make, width(&bare, measure) + 150.0, measure);
        assert!(!compact);
        let elements = groups.iter().find(|g| g.id == "elements").unwrap();
        assert!(elements.items.iter().all(|i| i.size == Size::Icon));
        let notes = groups.iter().find(|g| g.id == "notes").unwrap();
        assert!(notes.items.iter().all(|i| i.size == Size::Small));
    }
}
