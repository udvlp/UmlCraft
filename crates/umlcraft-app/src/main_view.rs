//! Main window: title bar with the ribbon's tabs, ribbon, model tree, the canvas with the
//! diagram or structogram, properties panel, the cards over the canvas and toasts. Also owns
//! file handling (new, open, save, recent files, imports and exports).

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::list::ListItem;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::tree::{TreeEvent, TreeItem, TreeState, tree};
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, IconName, Sizable, StyledExt, TITLE_BAR_HEIGHT, Theme,
    ThemeMode, TitleBar, WindowExt, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use umlcraft_format::FILE_EXTENSION;
use umlcraft_model::{DiagramKind, Document, ElementData, ElementKind, Id, Model};
use umlcraft_notation::clipboard::Clip;
use umlcraft_notation::palette::{NodeTool, Tool};
use umlcraft_notation::scene::{self, Alignment, Preview};
use umlcraft_notation::zorder::ZOrder;
use umlcraft_reverse::Problem;

use crate::canvas::{AppMeasure, DiagramCanvas, Display, DraggedElement, FontMeasure};
use crate::labels;
use crate::nsd::{NsdView, source};
use crate::properties::PropertiesPanel;
use crate::ribbon::{self, RibbonTab};
use crate::settings::Settings;
use crate::workspace::{DIAGRAM_BLOCKS, NewItem, Workspace, member_moves};
use crate::*;

mod check_panel;
mod file_page;
use file_page::FilePage;

/// Something to do once the user has dealt with unsaved changes.
type Continuation = Box<dyn FnOnce(&mut MainView, &mut Window, &mut Context<MainView>)>;

/// Work running in the background, shown over the diagram (`busy_card`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Busy {
    Opening,
    ExportingAstah,
    ImportingAstah,
    ImportingStarUml,
    ImportingSource,
    ImportingSql,
}

/// Another tool whose projects open as new UmlCraft projects.
#[derive(Clone, Copy)]
enum Foreign {
    Astah,
    StarUml,
}

impl Foreign {
    /// A metaclass the import names, without the tool's prefixes: `UClassImp` and
    /// `UMLStateMachine` give `Class` and `StateMachine`.
    fn class_label(self, class: &str) -> &str {
        match self {
            Self::Astah => astah_class_label(class),
            Self::StarUml => {
                class.strip_prefix("UML").filter(|rest| !rest.is_empty()).unwrap_or(class)
            }
        }
    }
}

/// What an import of another tool's project brought.
struct Imported {
    model: umlcraft_model::Model,
    skipped: std::collections::BTreeMap<String, usize>,
    failed: std::collections::BTreeMap<String, usize>,
    lost_presentations: usize,
}

/// The check for a new version the user asked for in the About dialog.
#[derive(Clone, PartialEq, Eq)]
pub enum ManualUpdate {
    Idle,
    Checking,
    UpToDate,
    /// A newer release, e.g. `0.15.3`.
    Found(String),
    /// GitHub could not be reached.
    Failed,
}

/// The download of a new version to install, started from the title bar or the About dialog.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum UpdateDownload {
    Idle,
    /// Downloading, with the percentage done if GitHub gave the size.
    Running(Option<u8>),
    /// The download or the start of the installation failed; the release page has to do.
    Failed,
}

/// At most this many problem files are listed after a source import.
const LISTED_PROBLEMS: usize = 20;

/// What the model tree needs to know about an item to build its context menu.
struct TreeMeta {
    id: Id,
    kind: ElementKind,
    icon: Option<SharedString>,
    is_root: bool,
    /// Whether a member can move up and down; none for other elements.
    moves: Option<[bool; 2]>,
}

pub struct MainView {
    workspace: Entity<Workspace>,
    canvas: Entity<DiagramCanvas>,
    properties: Entity<PropertiesPanel>,
    tree: Entity<TreeState>,
    settings: Settings,
    /// Copied content and the diagram it came from.
    clipboard: Option<(Id, Clip)>,
    paste_count: u32,
    tree_meta: Rc<HashMap<SharedString, TreeMeta>>,
    /// Tree nodes folded or unfolded by hand; the others follow `labels::tree_folded`.
    collapsed: HashSet<SharedString>,
    expanded: HashSet<SharedString>,
    tree_revision: Option<(u64, String)>,
    tree_selection: Option<SharedString>,
    /// Set once the user agreed to close despite unsaved changes.
    close_confirmed: bool,
    busy: Option<Busy>,
    /// Set to stop the running export to Astah.
    cancel_export: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
    /// Counts replaced documents, so background work can tell whether its document is still
    /// the open one.
    generation: u64,
    /// Takes commands while no diagram is shown and the canvas is not drawn.
    focus: FocusHandle,
    ribbon_tab: RibbonTab,
    /// The diagram the ribbon last saw active; opening another one shows its tools.
    ribbon_diagram: Option<Id>,
    /// The first click of a double click on a tab unfolded the ribbon.
    ribbon_unfolded_by_click: bool,
    /// Pixels a touchpad scrolled over the ribbon that did not yet make a tab.
    ribbon_wheel: f32,
    /// The file page shown over the window, opened by the File tab.
    file_page: Option<FilePage>,
    /// The widths of the model tree and the properties.
    tree_width: Pixels,
    properties_width: Pixels,
    /// The model check's results under the canvas, while they are open, and their height.
    check: Option<check_panel::CheckResults>,
    check_height: Pixels,
    /// The views of the structograms opened so far, kept while they exist.
    structograms: HashMap<Id, Entity<NsdView>>,
    /// What the import of a structogram from code could not show, for its view.
    structogram_notes: HashMap<Id, Vec<String>>,
    /// The diagram or structogram shown last, to focus a structogram once it shows.
    shown: Option<Id>,
    /// How the check for a new version asked for in the About dialog went.
    manual_update: ManualUpdate,
    update_download: UpdateDownload,
    /// Where `umlcraft-cli mcp` reaches the open project; announced while it lives.
    _live: Option<umlcraft_mcp::live::LiveServer>,
    _subscriptions: Vec<Subscription>,
}

impl MainView {
    pub fn new(settings: Settings, window: &mut Window, cx: &mut Context<Self>) -> Self {
        apply_theme(&settings, window, cx);
        let (display, keywords) = (settings.display(), settings.keywords());
        let workspace = cx.new(|cx| {
            Workspace::new(blank_document(), None)
                .with_measure(AppMeasure::new(cx, display))
                .with_keywords(keywords)
        });
        let canvas = cx.new(|cx| {
            let mut canvas = DiagramCanvas::new(workspace.clone(), cx);
            canvas.display = display;
            canvas.align_to_nodes = settings.aligns_to_nodes();
            // Inside the card's 1 px border.
            canvas.corner_radius = f32::from(shell::RADIUS) - 1.0;
            canvas
        });
        let properties = cx.new(|cx| PropertiesPanel::new(workspace.clone(), window, cx));
        let tree = cx.new(|cx| TreeState::new(cx));
        install_menus(cx);

        let subscriptions = vec![
            // What went wrong in an edit shows as a toast, once; the next failure, even the
            // same one, shows again.
            cx.observe_in(&workspace, window, |_, workspace, window, cx| {
                if let Some(message) = workspace.update(cx, |ws, _| ws.message.take()) {
                    toast(Notification::error(message), window, cx);
                }
            }),
            cx.subscribe(&tree, |this, _, event: &TreeEvent, _| match event {
                TreeEvent::Expanded(id) => {
                    this.collapsed.remove(id);
                    this.expanded.insert(id.clone());
                }
                TreeEvent::Collapsed(id) => {
                    this.expanded.remove(id);
                    this.collapsed.insert(id.clone());
                }
            }),
            cx.observe(&tree, |this, tree, cx| this.on_tree_changed(tree, cx)),
            // The zoom pill shows the zoom.
            cx.observe(&canvas, |_, _, cx| cx.notify()),
            cx.observe_in(&workspace, window, |this, _, window, cx| {
                this.sync_from_workspace(window, cx);
            }),
            // Without a theme of its own, the window turns light or dark with the system.
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.settings.dark.is_none() {
                    apply_theme(&this.settings, window, cx);
                }
            }),
        ];

        let weak = cx.entity().downgrade();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.should_close(window, cx)).unwrap_or(true)
        });
        // Calls of the MCP server, one after the other on the main thread.
        let live = crate::live::start().map(|(server, calls)| {
            cx.spawn_in(window, async move |this, cx| {
                while let Ok(request) = calls.recv().await {
                    let served =
                        this.update_in(cx, |this, window, cx| this.serve_mcp(request, window, cx));
                    if served.is_err() {
                        break;
                    }
                }
            })
            .detach();
            server
        });
        let mut view = Self {
            workspace,
            canvas,
            properties,
            tree,
            settings,
            tree_meta: Rc::default(),
            collapsed: HashSet::new(),
            expanded: HashSet::new(),
            tree_revision: None,
            tree_selection: None,
            close_confirmed: false,
            busy: None,
            cancel_export: None,
            generation: 0,
            clipboard: None,
            paste_count: 0,
            focus: cx.focus_handle(),
            ribbon_tab: RibbonTab::Home,
            ribbon_diagram: None,
            ribbon_unfolded_by_click: false,
            ribbon_wheel: 0.0,
            file_page: None,
            tree_width: TREE_WIDTH,
            properties_width: PROPERTIES_WIDTH,
            check: None,
            check_height: CHECK_HEIGHT,
            structograms: HashMap::new(),
            structogram_notes: HashMap::new(),
            shown: None,
            manual_update: ManualUpdate::Idle,
            update_download: UpdateDownload::Idle,
            _live: live,
            _subscriptions: subscriptions,
        };
        if !crate::canvas::choose_diagram_font(cx) {
            toast(Notification::warning(t!("status.no_diagram_font").to_string()), window, cx);
        }
        view.sync_from_workspace(window, cx);
        view.check_for_update(false, window, cx);
        view
    }

    // ----- Workspace ↔ tree and window title -------------------------------------------------

    fn sync_from_workspace(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.workspace.update(cx, |ws, _| ws.validate());
        let ws = self.workspace.read(cx);
        let revision = (ws.doc.revision(), rust_i18n::locale().to_string());
        // Typing into a structogram changes its content only, which the tree does not show.
        if let (Some((shown, locale)), Some((before, after))) =
            (&self.tree_revision, ws.content_edit)
            && (*shown, after) == (before, revision.0)
            && *locale == revision.1
        {
            self.tree_revision = Some(revision.clone());
        }
        if self.tree_revision.as_ref() != Some(&revision) {
            let model = ws.doc.model();
            let mut meta = HashMap::new();
            let folds = TreeFolds { collapsed: &self.collapsed, expanded: &self.expanded };
            let root = tree_item(model, model.root(), &folds, &mut meta);
            self.tree_meta = Rc::new(meta);
            self.tree_selection = None;
            self.tree.update(cx, |tree, cx| tree.set_items(vec![root], cx));
            self.tree_revision = Some(revision);
        }

        let ws = self.workspace.read(cx);
        let wanted =
            ws.selected_element.or(ws.active_diagram).map(|id| SharedString::from(id.to_string()));
        if wanted != self.tree_selection {
            self.tree_selection = wanted.clone();
            self.tree.update(cx, |tree, cx| {
                let item = wanted.map(|id| TreeItem::new(id, ""));
                tree.set_selected_item(item.as_ref(), cx);
            });
        }

        self.sync_structograms(window, cx);
        let ws = self.workspace.read(cx);
        if ws.active_diagram != self.ribbon_diagram {
            self.ribbon_diagram = ws.active_diagram;
            self.ribbon_tab = match ws.active_diagram {
                Some(_) => RibbonTab::Diagram,
                None if self.ribbon_tab == RibbonTab::Diagram => RibbonTab::Home,
                None => self.ribbon_tab,
            };
        }

        let name = ws.file_name().unwrap_or_else(|| ws.project_name());
        let dirty = if ws.doc.is_dirty() { "*" } else { "" };
        let version = env!("CARGO_PKG_VERSION");
        window.set_window_title(&format!("{name}{dirty} – UmlCraft {version}"));
        cx.notify();
    }

    /// Makes a view for the structogram shown, focuses it when it comes up, and drops the
    /// views of structograms that are gone.
    fn sync_structograms(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let active = ws.active_diagram;
        self.structograms.retain(|&id, _| crate::workspace::is_structogram(model, id));
        let shown = active.filter(|&id| crate::workspace::is_structogram(model, id));
        if let Some(id) = shown
            && !self.structograms.contains_key(&id)
        {
            let notes = self.structogram_notes.remove(&id).unwrap_or_default();
            let workspace = self.workspace.clone();
            let focus = self.canvas.focus_handle(cx);
            let view = cx.new(|cx| NsdView::new(workspace, id, notes, focus, cx));
            self.structograms.insert(id, view);
        }
        // The canvas draws the structogram shown through its editor.
        let editor = shown.and_then(|id| Some((id, self.structograms.get(&id)?.clone())));
        let shown_editor = editor.as_ref().map(|(_, e)| e.clone());
        self.canvas.update(cx, |c, cx| c.show_structogram(editor, cx));
        // Its selected element is edited in the properties panel.
        self.properties.update(cx, |p, cx| p.show_structogram(shown_editor, window, cx));
        if active != self.shown {
            self.shown = active;
            if let Some(view) = self.active_structogram(cx) {
                view.focus_handle(cx).focus(window, cx);
            }
        }
    }

    /// The view of the structogram shown, if a structogram is shown.
    fn active_structogram(&self, cx: &App) -> Option<Entity<NsdView>> {
        self.structograms.get(&self.workspace.read(cx).active_diagram?).cloned()
    }

    /// Where commands from the ribbon, the menus and shortcuts go: the structogram shown, else
    /// the canvas, and with no diagram shown this view itself (the canvas is not drawn then,
    /// and an action sent to it reaches nobody).
    fn view_focus(&self, cx: &App) -> FocusHandle {
        if self.workspace.read(cx).active_diagram.is_none() {
            return self.focus.clone();
        }
        match self.active_structogram(cx) {
            Some(view) => view.focus_handle(cx),
            None => self.canvas.focus_handle(cx),
        }
    }

    fn on_tree_changed(&mut self, tree: Entity<TreeState>, cx: &mut Context<Self>) {
        let selected = tree.read(cx).selected_item().map(|item| item.id.clone());
        if selected == self.tree_selection {
            return;
        }
        self.tree_selection = selected.clone();
        let Some(id) = selected.and_then(|s| s.parse::<Id>().ok()) else { return };
        self.workspace.update(cx, |ws, cx| {
            if crate::workspace::is_shown(ws.doc.model(), id) {
                ws.open_diagram(id);
                ws.clear_selection();
            } else {
                ws.select_element(id);
            }
            cx.notify();
        });
    }

    fn tree_command(&mut self, cmd: &TreeCommand, window: &mut Window, cx: &mut Context<Self>) {
        let target = cmd.target;
        match cmd.command {
            TreeCommandKind::New(item) => self.workspace.update(cx, |ws, cx| {
                ws.add_item(target, item);
                cx.notify();
            }),
            TreeCommandKind::Open => self.workspace.update(cx, |ws, cx| {
                ws.open_diagram(target);
                cx.notify();
            }),
            TreeCommandKind::ShowContents => self.workspace.update(cx, |ws, cx| {
                ws.show_contents(target);
                cx.notify();
            }),
            TreeCommandKind::Rename => {
                self.workspace.update(cx, |ws, cx| {
                    ws.select_element(target);
                    cx.notify();
                });
                self.properties.update(cx, |p, cx| p.focus_name(target, window, cx));
            }
            TreeCommandKind::MoveUp | TreeCommandKind::MoveDown => {
                let down = cmd.command == TreeCommandKind::MoveDown;
                self.with_workspace(cx, |ws| ws.move_member(target, down));
            }
            TreeCommandKind::Delete => self.workspace.update(cx, |ws, cx| {
                ws.delete_element(target);
                cx.notify();
            }),
        }
    }

    /// Moves the member selected, on the diagram or in the tree, one place up or down. Text
    /// being typed into it is kept.
    fn move_member(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_edits(window, cx);
        self.with_workspace(cx, |ws| {
            if let Some(member) = ws.selected_element {
                ws.move_member(member, down);
            }
        });
    }

    /// Deletes the element selected in the tree, as the tree's menu does; the project itself
    /// stays.
    fn delete_from_tree(&mut self, _: &DeleteFromTree, _: &mut Window, cx: &mut Context<Self>) {
        let selected = self.tree.read(cx).selected_item().map(|item| item.id.clone());
        let Some(meta) = selected.and_then(|id| self.tree_meta.get(&id)) else { return };
        if meta.is_root {
            return;
        }
        let target = meta.id;
        self.with_workspace(cx, move |ws| ws.delete_element(target));
    }

    // ----- Files ---------------------------------------------------------------------------

    /// Commits text typed into the canvas or the properties panel but not yet confirmed, so
    /// that saving, exporting and the unsaved-changes check see it.
    fn flush_edits(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.canvas.update(cx, |canvas, cx| canvas.commit_edit(cx));
        self.properties.update(cx, |properties, cx| properties.flush(cx));
    }

    /// Runs `then` right away, or after asking what to do with unsaved changes.
    fn confirm_discard(&mut self, window: &mut Window, cx: &mut Context<Self>, then: Continuation) {
        self.flush_edits(window, cx);
        if !self.workspace.read(cx).doc.is_dirty() {
            then(self, window, cx);
            return;
        }
        let message = t!("dialog.unsaved").to_string();
        let detail = t!("dialog.unsaved_detail").to_string();
        let answers = [
            t!("dialog.save").to_string(),
            t!("dialog.discard").to_string(),
            t!("dialog.cancel").to_string(),
        ];
        let answers: Vec<&str> = answers.iter().map(String::as_str).collect();
        let rx = window.prompt(PromptLevel::Warning, &message, Some(&detail), &answers, cx);
        cx.spawn_in(window, async move |this, cx| {
            let Ok(answer) = rx.await else { return };
            this.update_in(cx, move |this, window, cx| match answer {
                0 => this.save(false, window, cx, Some(then)),
                1 => then(this, window, cx),
                _ => {}
            })
            .ok();
        })
        .detach();
    }

    /// Runs a call of the MCP server against the open project and answers it.
    fn serve_mcp(
        &mut self,
        request: umlcraft_mcp::live::Request,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The CLI gave up waiting for it and told the client so: it must not run now.
        if !request.take() {
            return;
        }
        // Text the user is typing belongs to the project that is saved or replaced.
        if matches!(request.name.as_str(), "save_file" | "open_file" | "new_document") {
            self.flush_edits(window, cx);
        }
        // These need the window, not the project; the first two answer later. Their arguments
        // are checked here as `tools::call` checks the others.
        if matches!(request.name.as_str(), "screenshot" | "set_window" | "set_view")
            && let Some(why) =
                umlcraft_mcp::tools::check_arguments(&request.name, &request.arguments)
        {
            return request.answer(umlcraft_mcp::Reply::error(why));
        }
        match request.name.as_str() {
            "screenshot" => return crate::live::screenshot(request, window, cx),
            "set_window" => return crate::live::set_window(request, window, cx),
            "set_view" => {
                let reply = self.set_view(&request.arguments, window, cx);
                return request.answer(reply);
            }
            _ => {}
        }
        let mut effects = crate::live::Effects::default();
        let reply = self.workspace.update(cx, |ws, cx| {
            let mut host = crate::live::AppHost { ws, effects: &mut effects };
            // A panicking tool answers with an error; the app and its project go on.
            let reply = umlcraft_mcp::tools::call_guarded(
                &mut host,
                &request.access,
                &request.name,
                &request.arguments,
            );
            ws.validate();
            cx.notify();
            reply
        });
        if let Some((doc, path)) = effects.replace {
            if let Some(path) = &path {
                self.remember(path, cx);
            }
            self.replace_document(doc, path, cx);
        }
        if let Some(path) = effects.saved {
            self.remember(&path, cx);
        }
        // An AI client changed how diagrams are drawn: the settings say so from now on.
        if let Some(display) = effects.display {
            self.settings.set_display(display);
            self.apply_display(cx);
        }
        if let Some((id, selection)) = effects.structogram_selection {
            // The call may have just shown the structogram: its editor comes up first.
            self.sync_structograms(window, cx);
            if let Some(view) = self.structograms.get(&id).cloned() {
                view.update(cx, |v, cx| v.select_for_client(selection, cx));
            }
        }
        request.answer(reply);
    }

    /// The `set_view` tool: theme, language and zoom, as the View tab sets them.
    fn set_view(
        &mut self,
        args: &serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> umlcraft_mcp::Reply {
        use serde_json::Value;
        let theme = args.get("theme").and_then(Value::as_str);
        let language = args.get("language").and_then(Value::as_str);
        let zoom = args.get("zoom");
        let dark = match theme {
            None => None,
            Some("system") => Some(None),
            Some("light") => Some(Some(false)),
            Some("dark") => Some(Some(true)),
            Some(other) => {
                return umlcraft_mcp::Reply::error(format!(
                    "`theme` is light, dark or system, not `{other}`"
                ));
            }
        };
        let language = match language {
            None => None,
            Some("system") => Some(None),
            Some(code) if crate::settings::languages().iter().any(|(c, _)| c == code) => {
                Some(Some(code.to_owned()))
            }
            Some(other) => {
                let codes: Vec<String> =
                    crate::settings::languages().into_iter().map(|(code, _)| code).collect();
                return umlcraft_mcp::Reply::error(format!(
                    "`language` is {} or system, not `{other}`",
                    codes.join(", ")
                ));
            }
        };
        let zoom = match zoom {
            None => None,
            Some(Value::String(fit)) if fit == "fit" => Some(None),
            Some(value) => match value.as_f64() {
                Some(percent) if percent > 0.0 => Some(Some(percent as f32 / 100.0)),
                _ => return umlcraft_mcp::Reply::error("`zoom` is \"fit\" or a percentage"),
            },
        };
        if let Some(dark) = dark {
            self.set_dark(dark, window, cx);
        }
        if let Some(language) = language {
            self.set_language(language, window, cx);
        }
        if let Some(zoom) = zoom {
            match zoom {
                None => self.canvas.update(cx, |c, cx| c.zoom_to_fit(cx)),
                Some(factor) => self.canvas.update(cx, |c, cx| {
                    c.reset_zoom(cx);
                    c.zoom_by(factor, cx);
                }),
            }
        }
        let zoom = self.canvas.read(cx).zoom();
        umlcraft_mcp::Reply::json(serde_json::json!({
            "theme": if cx.theme().is_dark() { "dark" } else { "light" },
            "language": &*rust_i18n::locale(),
            "zoom": (zoom * 1000.0).round() / 10.0,
        }))
    }

    fn replace_document(&mut self, doc: Document, path: Option<PathBuf>, cx: &mut Context<Self>) {
        let (display, keywords) = (self.settings.display(), self.settings.keywords());
        self.workspace.update(cx, |ws, cx| {
            *ws = Workspace::new(doc, path)
                .with_measure(AppMeasure::new(cx, display))
                .with_keywords(keywords);
            cx.notify();
        });
        self.canvas.update(cx, |canvas, cx| canvas.forget_document(cx));
        self.properties.update(cx, |properties, cx| properties.forget_document(cx));
        self.collapsed.clear();
        self.expanded.clear();
        self.tree_revision = None;
        self.generation += 1;
        // What was copied refers to elements that are gone.
        self.clipboard = None;
        // A project starts on Home; one with a diagram shown moves on to that diagram's tab.
        self.ribbon_tab = RibbonTab::Home;
        self.ribbon_diagram = None;
        self.structograms.clear();
        self.structogram_notes.clear();
    }

    fn new_project(&mut self, _: &NewProject, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(
            window,
            cx,
            Box::new(|this, _, cx| this.replace_document(blank_document(), None, cx)),
        );
    }

    fn open_sample(&mut self, _: &OpenSample, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(
            window,
            cx,
            Box::new(|this, _, cx| {
                let measure = AppMeasure::new(cx, this.settings.display());
                this.replace_document(umlcraft_mcp::sample::velo(&measure), None, cx)
            }),
        );
    }

    fn open_project(&mut self, _: &OpenProject, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_and_open(window, cx);
    }

    /// Opening an `.asta` file imports it, so this is the same as "Open".
    fn import_astah(&mut self, _: &ImportAstah, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_and_open(window, cx);
    }

    /// Opening an `.mdj` file imports it, so this is the same as "Open".
    fn import_star_uml(&mut self, _: &ImportStarUml, window: &mut Window, cx: &mut Context<Self>) {
        self.prompt_and_open(window, cx);
    }

    /// Adds the diagrams of a file of Mermaid code, or of the Mermaid blocks of a Markdown
    /// file, to the open project.
    fn import_mermaid(&mut self, _: &ImportMermaid, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let text = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b).into_owned());
            this.update_in(cx, |this, window, cx| match text {
                Ok(text) => {
                    let name = path.file_stem().map(|s| s.to_string_lossy().into_owned());
                    this.run_mermaid(&text, name.as_deref(), window, cx);
                }
                Err(err) => this.show_error(
                    &t!("dialog.mermaid_import_failed"),
                    &err.to_string(),
                    window,
                    cx,
                ),
            })
            .ok();
        })
        .detach();
    }

    /// Adds the diagrams of the Mermaid code on the clipboard to the open project.
    fn paste_mermaid(&mut self, _: &PasteMermaid, window: &mut Window, cx: &mut Context<Self>) {
        match cx.read_from_clipboard().and_then(|item| item.text()) {
            Some(text) => self.run_mermaid(&text, None, window, cx),
            None => self.inform(
                PromptLevel::Info,
                &t!("dialog.mermaid_import_failed"),
                &t!("dialog.mermaid_no_text"),
                window,
                cx,
            ),
        }
    }

    /// Imports Mermaid code with the MCP tool that AI clients use, as one undo step, and tells
    /// what was left out.
    fn run_mermaid(
        &mut self,
        text: &str,
        name: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_while_busy(window, cx) {
            return;
        }
        self.flush_edits(window, cx);
        let owner = self.structogram_owner(cx);
        let mut args = serde_json::json!({ "text": text, "owner": owner.to_string() });
        if let Some(name) = name {
            args["name"] = serde_json::json!(name);
        }
        let mut effects = crate::live::Effects::default();
        let reply = self.workspace.update(cx, |ws, cx| {
            let depth = ws.doc.undo_depth();
            let mut host = crate::live::AppHost { ws, effects: &mut effects };
            let access = umlcraft_mcp::host::Access::default();
            let reply =
                umlcraft_mcp::tools::call_guarded(&mut host, &access, "import_mermaid", &args);
            // The user's own step, not an AI client's.
            if !reply.is_error {
                ws.doc.squash_since(depth, t!("edit.import_mermaid").to_string());
            }
            ws.validate();
            cx.notify();
            reply
        });
        let text: String = reply
            .content
            .iter()
            .filter_map(|c| match c {
                umlcraft_mcp::Content::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        if reply.is_error {
            return self.show_error(&t!("dialog.mermaid_import_failed"), &text, window, cx);
        }
        let Ok(result) = serde_json::from_str::<serde_json::Value>(&text) else { return };
        let mut left_out: Vec<String> = result["skipped"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| format!("{}: {}", s["line"], s["text"].as_str().unwrap_or_default()))
            .collect();
        left_out.extend(
            result["failed"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|f| f.as_str())
                .map(str::to_owned),
        );
        if !left_out.is_empty() {
            // The first ones; the rest counted.
            let more = left_out.len().saturating_sub(12);
            left_out.truncate(12);
            if more > 0 {
                left_out.push(format!("… (+{more})"));
            }
            let detail = left_out.join("\n");
            self.inform(
                PromptLevel::Info,
                &t!("dialog.mermaid_import_partial"),
                &detail,
                window,
                cx,
            );
        }
    }

    /// The file first, then unsaved changes: an ER diagram leaves the project open.
    fn prompt_and_open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update_in(cx, |this, window, cx| this.ask_to_open(path, window, cx)).ok();
        })
        .detach();
    }

    /// Where new structograms go: the selected package, else the project.
    fn structogram_owner(&self, cx: &App) -> Id {
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        ws.selected_element
            .filter(|&id| model.get(id).is_some_and(|e| matches!(e.kind(), ElementKind::Package)))
            .unwrap_or(model.root())
    }

    fn new_structogram(&mut self, _: &NewStructogram, _: &mut Window, cx: &mut Context<Self>) {
        let owner = self.structogram_owner(cx);
        self.with_workspace(cx, |ws| {
            ws.add_item(owner, NewItem::Structogram);
        });
    }

    /// Adds structograms from Structorizer files to the project.
    fn import_structogram(
        &mut self,
        _: &ImportStructogram,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            this.update_in(cx, |this, window, cx| {
                let mut diagrams = Vec::new();
                let mut failed = Vec::new();
                for path in paths {
                    match crate::nsd::read(&path) {
                        Ok(diagram) => diagrams.push(diagram),
                        Err(reason) => failed.push(format!("{}: {reason}", path.display())),
                    }
                }
                let owner = this.structogram_owner(cx);
                this.with_workspace(cx, |ws| {
                    ws.add_structograms(owner, &diagrams);
                });
                if !failed.is_empty() {
                    this.show_error(&crate::nsd::open_failed(), &failed.join("\n"), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Opens a Structorizer file as a new project that holds it, to be saved next to it.
    fn open_structogram(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let diagram = match crate::nsd::read(&path) {
            Ok(diagram) => diagram,
            Err(detail) => {
                self.forget_recent(&path, cx);
                self.show_error(&crate::nsd::open_failed(), &detail, window, cx);
                return;
            }
        };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let mut doc = Document::new(Model::new(stem));
        let root = doc.model().root();
        let kind = ElementKind::Structogram(umlcraft_model::StructogramProps::new(&diagram));
        doc.edit("", |tx| tx.create(root, ElementData::new("", kind)))
            .expect("a model can always own a structogram");
        doc.clear_history();
        doc.mark_unsaved();
        self.replace_document(doc, None, cx);
        self.workspace.update(cx, |ws, cx| {
            ws.draft = Some(with_project_extension(path.with_extension("")));
            cx.notify();
        });
        self.remember(&path, cx);
    }

    /// Opens `path` once unsaved changes are saved or discarded, e.g. for a file the system
    /// hands over.
    pub fn ask_to_open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // Projects open in the background, one at a time; structograms open at once.
        if !crate::nsd::is_structogram(&path) && self.refuse_while_busy(window, cx) {
            return;
        }
        self.confirm_discard(
            window,
            cx,
            Box::new(move |this, window, cx| this.open(path, window, cx)),
        );
    }

    fn open_recent(&mut self, action: &OpenRecent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.settings.recent.get(action.index).cloned() else { return };
        self.ask_to_open(path, window, cx);
    }

    /// Opens a project, or imports an `.asta` or `.nsd` file as a new project.
    pub fn open(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // Relative paths (from the command line) would not open from elsewhere later.
        let path = std::path::absolute(&path).unwrap_or(path);
        if crate::nsd::is_structogram(&path) {
            self.open_structogram(path, window, cx);
            return;
        }
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("asta")) {
            self.import(&path, Foreign::Astah, window, cx);
            return;
        }
        if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("mdj")) {
            self.import(&path, Foreign::StarUml, window, cx);
            return;
        }
        if self.refuse_while_busy(window, cx) {
            return;
        }
        // Read in the background, so a large file does not freeze the window.
        self.busy = Some(Busy::Opening);
        cx.notify();
        let generation = self.generation;
        let revision = self.workspace.read(cx).doc.revision();
        cx.spawn_in(window, async move |this, cx| {
            let file = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move {
                    let (model, version) = umlcraft_format::load_versioned(&file)?;
                    let mut doc = Document::new(model);
                    // Version 1 stored no geometry for sequence diagrams.
                    if version < 2 {
                        umlcraft_notation::sequence_edit::upgrade_document(&mut doc);
                    }
                    Ok(doc)
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let replaces = result.is_ok();
                let then: Continuation =
                    Box::new(move |this, window, cx| this.apply_open(path, result, window, cx));
                this.finish_load(generation, revision, replaces, then, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Whether a file job runs in the background; then says so, as the next has to wait.
    fn refuse_while_busy(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.busy.is_none() {
            return false;
        }
        toast(Notification::warning(t!("status.busy").to_string()), window, cx);
        true
    }

    /// Ends a load started at `generation` with the project at `revision`, and runs `then`
    /// with what was loaded. Nothing happens if another project was opened meanwhile, the
    /// user's later choice. The open project stays editable during a load, so if it was
    /// edited meanwhile and the load would replace it (`replaces`), the user is asked again.
    fn finish_load(
        &mut self,
        generation: u64,
        revision: u64,
        replaces: bool,
        then: Continuation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.busy = None;
        cx.notify();
        if self.generation != generation {
            return;
        }
        // Text typed meanwhile and not yet confirmed is an edit too.
        if replaces {
            self.flush_edits(window, cx);
        }
        if replaces && self.workspace.read(cx).doc.revision() != revision {
            self.confirm_discard(window, cx, then);
        } else {
            then(self, window, cx);
        }
    }

    fn apply_open(
        &mut self,
        path: PathBuf,
        result: Result<Document, umlcraft_format::FormatError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(doc) => {
                self.replace_document(doc, Some(path.clone()), cx);
                self.remember(&path, cx);
            }
            Err(err) => {
                self.forget_recent(&path, cx);
                let detail = crate::errors::format_error(&err);
                self.show_error(&t!("dialog.open_failed"), &detail, window, cx)
            }
        }
    }

    /// A recent file that no longer opens leaves the list.
    fn forget_recent(&mut self, path: &Path, cx: &mut Context<Self>) {
        if self.settings.remove_recent(path) {
            self.settings.save();
            self.reload_menus(cx);
        }
    }

    /// Imports an Astah or StarUML project in the background as a new, not yet saved project.
    /// Says so when parts of it could not be carried over.
    fn import(
        &mut self,
        path: &Path,
        format: Foreign,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_while_busy(window, cx) {
            return;
        }
        self.busy = Some(match format {
            Foreign::Astah => Busy::ImportingAstah,
            Foreign::StarUml => Busy::ImportingStarUml,
        });
        cx.notify();
        let generation = self.generation;
        let revision = self.workspace.read(cx).doc.revision();
        let path = path.to_owned();
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    match format {
                        Foreign::Astah => umlcraft_asta::import(&path)
                            .map(|i| Imported {
                                model: i.model,
                                skipped: i.skipped,
                                failed: i.failed,
                                lost_presentations: i.lost_presentations,
                            })
                            .map_err(|e| crate::errors::asta_error(&e)),
                        Foreign::StarUml => umlcraft_mdj::import(&path)
                            .map(|i| Imported {
                                model: i.model,
                                skipped: i.skipped,
                                failed: i.failed,
                                lost_presentations: i.lost_presentations,
                            })
                            .map_err(|e| crate::errors::mdj_error(&e)),
                    }
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                let replaces = result.is_ok();
                let then: Continuation =
                    Box::new(move |this, window, cx| this.apply_import(format, result, window, cx));
                this.finish_load(generation, revision, replaces, then, window, cx);
            })
            .ok();
        })
        .detach();
    }

    fn apply_import(
        &mut self,
        format: Foreign,
        result: Result<Imported, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(imported) => {
                let mut doc = Document::new(imported.model);
                doc.mark_unsaved();
                self.replace_document(doc, None, cx);
                let kinds = |counts: &std::collections::BTreeMap<String, usize>| {
                    let list: Vec<String> = counts
                        .iter()
                        .map(|(class, n)| format!("{} ({n})", format.class_label(class)))
                        .collect();
                    list.join(", ")
                };
                let count: usize = imported.skipped.values().sum::<usize>()
                    + imported.failed.values().sum::<usize>();
                let mut lines = Vec::new();
                if !imported.skipped.is_empty() {
                    lines
                        .push(t!("dialog.import_partial_detail", kinds = kinds(&imported.skipped)));
                }
                if !imported.failed.is_empty() {
                    lines.push(t!("dialog.import_failed_detail", kinds = kinds(&imported.failed)));
                }
                if imported.lost_presentations > 0 {
                    let lost = imported.lost_presentations;
                    lines.push(t!("dialog.import_lost_shapes", count = lost));
                }
                if !lines.is_empty() {
                    let message = match (format, count > 0) {
                        (Foreign::Astah, true) => t!("dialog.import_partial", count = count),
                        (Foreign::Astah, false) => t!("dialog.import_shapes_partial"),
                        (Foreign::StarUml, true) => t!("dialog.mdj_import_partial", count = count),
                        (Foreign::StarUml, false) => t!("dialog.mdj_shapes_partial"),
                    };
                    let detail = lines.join("\n");
                    self.inform(PromptLevel::Info, &message, &detail, window, cx);
                }
            }
            Err(detail) => {
                let message = match format {
                    Foreign::Astah => t!("dialog.import_failed"),
                    Foreign::StarUml => t!("dialog.mdj_import_failed"),
                };
                self.show_error(&message, &detail, window, cx)
            }
        }
    }

    /// Asks for a file, then has the installed Astah build it in the background. Exporting
    /// needs Astah, whose API writes the file; without it, says how to provide one.
    fn export_astah(&mut self, _: &ExportAstah, window: &mut Window, cx: &mut Context<Self>) {
        let Some(astah) = astah() else {
            let (message, detail) = (t!("dialog.astah_missing"), t!("dialog.astah_missing_detail"));
            self.inform(PromptLevel::Info, &message, &detail, window, cx);
            return;
        };
        if self.refuse_while_busy(window, cx) {
            return;
        }
        self.flush_edits(window, cx);
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let project = ws.project_name();
        let suggested = ws
            .path
            .as_deref()
            .and_then(Path::file_stem)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| sanitize_file_name(&project));
        let directory = start_directory(ws.path.as_deref());
        let export = umlcraft_asta_export::Export::new(model);
        let rx = cx.prompt_for_new_path(&directory, Some(&format!("{suggested}.asta")));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let path = with_extension(path, "asta");
            let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            // Another job may have started while the dialog was open.
            let started = this.update_in(cx, |this, window, cx| {
                if this.refuse_while_busy(window, cx) {
                    return false;
                }
                this.busy = Some(Busy::ExportingAstah);
                this.cancel_export = Some(cancel.clone());
                cx.notify();
                true
            });
            if !matches!(started, Ok(true)) {
                return;
            }
            let target = path.clone();
            let result = cx
                .background_executor()
                .spawn(async move { export.run_cancellable(astah, &target, &cancel) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                this.cancel_export = None;
                cx.notify();
                // Cancelled by the user: nothing to report.
                if !matches!(result, Err(umlcraft_asta_export::ExportError::Cancelled)) {
                    this.report_export(result, &path, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// Asks for source files or a folder, parses them in the background, offers their methods
    /// for structograms and merges classes and structograms into the open project as one undo
    /// step, as Astah's Tools › Java › Import Java does for the classes.
    fn import_source(
        &mut self,
        action: &ImportSource,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_while_busy(window, cx) {
            return;
        }
        let language = action.language;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: !action.folder,
            directories: action.folder,
            multiple: true,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            // Another job may have started while the dialog was open.
            let started = this.update_in(cx, |this, window, cx| {
                if this.refuse_while_busy(window, cx) {
                    return None;
                }
                this.busy = Some(Busy::ImportingSource);
                cx.notify();
                Some(this.generation)
            });
            let Ok(Some(generation)) = started else { return };
            let found = cx
                .background_executor()
                .spawn(async move {
                    let files = umlcraft_reverse::collect_sources_for(language, &paths)?;
                    std::io::Result::Ok(source::parse(language, &files))
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                cx.notify();
                match found {
                    Ok(_) if this.generation != generation => this.import_discarded(window, cx),
                    Ok(found) => this.choose_structograms(found, generation, window, cx),
                    Err(err) => this.show_error(
                        &t!("dialog.import_source_failed"),
                        &err.to_string(),
                        window,
                        cx,
                    ),
                }
            })
            .ok();
        })
        .detach();
    }

    /// Counts the projects opened, so background work can tell whether the one it started in
    /// is still open.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Imports the tables of an SQL dump into the project and opens their ER diagram, unless
    /// another project was opened since `generation`, when the import began. The tables are
    /// mapped and laid out on a copy of the project in the background, which takes seconds for
    /// hundreds of tables, and the result is applied as one step; if the project changed in the
    /// meantime, the import runs again on it. What was found goes to a toast; hints and
    /// problems to a message.
    pub fn import_sql(
        &mut self,
        schema: umlcraft_erm_sql::Schema,
        options: umlcraft_erm_sql::Options,
        file: String,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.generation != generation {
            let message = t!("dialog.import_sql_discarded");
            let detail = t!("dialog.import_sql_discarded_detail");
            self.inform(PromptLevel::Info, &message, &detail, window, cx);
            return;
        }
        if self.refuse_while_busy(window, cx) {
            return;
        }
        let ws = self.workspace.read(cx);
        let model = ws.doc.model().clone();
        let revision = ws.doc.revision();
        let measure = AppMeasure::new(cx, self.settings.display());
        self.busy = Some(Busy::ImportingSql);
        cx.notify();
        let (bg_schema, bg_options) = (schema.clone(), options.clone());
        cx.spawn_in(window, async move |this, cx| {
            let planned =
                cx.background_executor()
                    .spawn(async move {
                        crate::sql::plan_import(model, &bg_schema, &bg_options, &measure)
                    })
                    .await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                if this.generation != generation {
                    let message = t!("dialog.import_sql_discarded");
                    let detail = t!("dialog.import_sql_discarded_detail");
                    this.inform(PromptLevel::Info, &message, &detail, window, cx);
                    return;
                }
                let result = this.workspace.update(cx, |ws, cx| {
                    let result = match planned {
                        Ok((import, ops)) if ws.doc.revision() == revision => {
                            ws.apply_sql_import(import, ops)
                        }
                        // Changed meanwhile, or the copy refused: import into the project as
                        // it is now.
                        _ => ws.import_sql(&schema, &options),
                    };
                    cx.notify();
                    result
                });
                this.sql_imported(result, &file, window, cx);
            })
            .ok();
        })
        .detach();
    }

    /// Reports the outcome of an SQL import.
    fn sql_imported(
        &mut self,
        result: Result<umlcraft_erm_sql::Import, umlcraft_model::ModelError>,
        file: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(import) => {
                let (summary, mut lines) = crate::sql::report_text(&import.report, file);
                if lines.is_empty() {
                    toast(Notification::success(summary), window, cx);
                    return;
                }
                if lines.len() > LISTED_PROBLEMS {
                    let more = lines.len() - LISTED_PROBLEMS;
                    lines.truncate(LISTED_PROBLEMS);
                    lines.push(t!("dialog.more_files", count = more).to_string());
                }
                self.inform(PromptLevel::Info, &summary, &lines.join("\n"), window, cx);
            }
            Err(err) => {
                let detail =
                    crate::errors::model_error(Some(self.workspace.read(cx).doc.model()), &err);
                self.show_error(&t!("sql.failed"), &detail, window, cx);
            }
        }
    }

    /// Offers the dialects for the open ER diagram as SQL, the one it was imported from
    /// first.
    fn export_sql(&mut self, _: &ExportSql, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_edits(window, cx);
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let shown = ws.active_diagram.filter(|&d| umlcraft_notation::er::is_er(model, d));
        let Some(diagram) = shown else {
            let detail = t!("sql.export_not_er_detail");
            self.inform(PromptLevel::Info, &t!("sql.export_not_er"), &detail, window, cx);
            return;
        };
        let dialect = umlcraft_erm_sql::imported_dialect(model, diagram)
            .unwrap_or(umlcraft_erm_sql::Dialect::ALL[0]);
        crate::sql::export(cx.entity().downgrade(), diagram, dialect, window, cx);
    }

    /// Writes the entities of the ER diagram `diagram` as SQL for `dialect` to a file the user
    /// picks. What went into it goes to a notification, what was left out to a message.
    pub fn write_sql(
        &mut self,
        diagram: Id,
        dialect: umlcraft_erm_sql::Dialect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let out = match umlcraft_erm_sql::ddl(model, diagram, dialect) {
            Ok(out) => out,
            Err(err) => {
                let detail = crate::errors::model_error(Some(model), &err);
                self.show_error(&t!("sql.export_failed"), &detail, window, cx);
                return;
            }
        };
        let name = model.element(diagram).map(|e| e.name().to_owned()).unwrap_or_default();
        let suggested = format!("{}.sql", sanitize_file_name(&name));
        let directory = start_directory(ws.path.as_deref());
        let rx = cx.prompt_for_new_path(&directory, Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let path = with_extension(path, "sql");
            let (target, sql) = (path.clone(), out.sql.clone());
            let written =
                cx.background_executor().spawn(async move { std::fs::write(&target, sql) }).await;
            this.update_in(cx, |this, window, cx| match written {
                Ok(()) => {
                    let file = path.file_name().unwrap_or_default().to_string_lossy();
                    let (summary, lines) = crate::sql::export_text(&out, &file);
                    if lines.is_empty() {
                        toast(Notification::success(summary), window, cx);
                    } else {
                        this.inform(PromptLevel::Info, &summary, &lines.join("\n"), window, cx);
                    }
                }
                Err(err) => {
                    this.show_error(&t!("sql.export_failed"), &err.to_string(), window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    /// The project the import was meant for has been replaced in the meantime.
    fn import_discarded(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = t!("dialog.import_source_discarded");
        let detail = t!("dialog.import_source_discarded_detail");
        self.inform(PromptLevel::Info, &message, &detail, window, cx);
    }

    /// Offers the methods of the files read for structograms; the import goes on with those
    /// chosen, or with the classes alone.
    fn choose_structograms(
        &mut self,
        found: source::Found,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if found.files.is_empty() && found.parsed.failed.is_empty() {
            let extensions = found.language.extensions().iter().map(|e| format!(".{e}"));
            let detail = t!(
                "dialog.import_source_none_detail",
                extensions = extensions.collect::<Vec<_>>().join(", ")
            );
            self.inform(PromptLevel::Info, &t!("dialog.import_source_none"), &detail, window, cx);
            return;
        }
        if found.methods.is_empty() {
            self.apply_source(&found, Vec::new(), window, cx);
            return;
        }
        let existing = source::imported(self.workspace.read(cx).doc.model());
        let found = Arc::new(found);
        let this = cx.entity().downgrade();
        let job = found.clone();
        let chosen = move |picked: Vec<usize>, window: &mut Window, cx: &mut App| {
            this.update(cx, |this, cx| {
                this.build_structograms(job.clone(), picked, generation, window, cx)
            })
            .ok();
        };
        source::offer(&found, &existing, chosen, window, cx);
    }

    /// Builds the structograms of the methods `picked` in the background, then imports.
    fn build_structograms(
        &mut self,
        found: Arc<source::Found>,
        picked: Vec<usize>,
        generation: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.generation != generation {
            self.import_discarded(window, cx);
            return;
        }
        if picked.is_empty() {
            self.apply_source(&found, Vec::new(), window, cx);
            return;
        }
        // Another job may have started while the methods were chosen.
        if self.refuse_while_busy(window, cx) {
            return;
        }
        self.busy = Some(Busy::ImportingSource);
        cx.notify();
        let (author, date) = (crate::nsd::user_name(), crate::nsd::today());
        let origin = source::made_origin(found.language);
        let keywords = self.settings.keywords();
        cx.spawn_in(window, async move |this, cx| {
            let job = found.clone();
            let built = cx
                .background_executor()
                .spawn(async move {
                    let made = umlcraft_nsd_code::Made {
                        author: &author,
                        date: &date,
                        origin: &origin,
                        keywords,
                    };
                    source::build(&job, &picked, &made)
                })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.busy = None;
                cx.notify();
                if this.generation != generation {
                    this.import_discarded(window, cx);
                } else {
                    this.apply_source(&found, built, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn apply_source(
        &mut self,
        found: &source::Found,
        built: Vec<source::Built>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = self.workspace.update(cx, |ws, cx| {
            let result = ws.import_source(found, built);
            cx.notify();
            result
        });
        match result {
            Ok((report, made)) => {
                let structograms = made.len();
                for (id, report) in made {
                    // A view shown already keeps its notes; the next one shows the new ones.
                    self.structograms.remove(&id);
                    self.structogram_notes.insert(id, source::notes(&report));
                }
                self.report_source_import(&report, structograms, window, cx)
            }
            Err(err) => {
                let detail =
                    crate::errors::model_error(Some(self.workspace.read(cx).doc.model()), &err);
                self.show_error(&t!("dialog.import_source_failed"), &detail, window, cx)
            }
        }
    }

    /// Says what a source import did: in a toast if all went well, else in a message
    /// listing the files that failed and those whose encoding was guessed.
    fn report_source_import(
        &mut self,
        report: &umlcraft_reverse::Report,
        structograms: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut summary = t!(
            "status.imported",
            files = report.files,
            created = report.created,
            updated = report.updated,
            associations = report.associations
        )
        .to_string();
        if structograms > 0 {
            summary.push(' ');
            summary.push_str(&t!("status.imported_structograms", count = structograms));
        }
        if !report.has_problems() {
            toast(Notification::success(summary), window, cx);
            return;
        }
        let name = |path: &Path| {
            path.file_name()
                .map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
        };
        let mut lines: Vec<String> = report
            .failed
            .iter()
            .map(|f| {
                let file = name(&f.path);
                match &f.problem {
                    Problem::Syntax(e) if e.missing => t!(
                        "dialog.syntax_missing",
                        file = file,
                        line = e.line,
                        column = e.column,
                        token = e.token
                    )
                    .to_string(),
                    Problem::Syntax(e) => t!(
                        "dialog.syntax_error",
                        file = file,
                        line = e.line,
                        column = e.column,
                        token = e.token
                    )
                    .to_string(),
                    Problem::Read(error) => {
                        t!("dialog.read_error", file = file, error = error).to_string()
                    }
                }
            })
            .chain(report.guessed_encodings.iter().map(|(path, encoding)| {
                t!("dialog.encoding_guessed", file = name(path), encoding = encoding).to_string()
            }))
            .collect();
        if lines.len() > LISTED_PROBLEMS {
            let more = lines.len() - LISTED_PROBLEMS;
            lines.truncate(LISTED_PROBLEMS);
            lines.push(t!("dialog.more_files", count = more).to_string());
        }
        if !report.skipped.is_empty() {
            let skipped: Vec<String> = report
                .skipped
                .iter()
                .map(|(skip, n)| format!("{} ({n})", t!(format!("skipped.{}", skip.key()))))
                .collect();
            lines.push(String::new());
            lines.push(t!("dialog.import_source_skipped", items = skipped.join(", ")).to_string());
        }
        let message = if report.failed.is_empty() {
            summary
        } else {
            t!("dialog.import_source_partial", count = report.failed.len()).to_string()
        };
        self.inform(PromptLevel::Info, &message, &lines.join("\n"), window, cx);
    }

    /// Writes the open diagram as an SVG image, drawn as on the canvas in the light theme.
    fn export_svg(&mut self, _: &ExportSvg, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_structogram(cx) {
            Some(view) => view.update(cx, |view, cx| view.export_image(false, window, cx)),
            None => self.export_image(false, window, cx),
        }
    }

    fn export_png(&mut self, _: &ExportPng, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_structogram(cx) {
            Some(view) => view.update(cx, |view, cx| view.export_image(true, window, cx)),
            None => self.export_image(true, window, cx),
        }
    }

    /// Writes the open diagram or structogram as a PDF, on a sheet of the user's paper.
    fn export_pdf(&mut self, _: &ExportPdf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(shown) = self.workspace.read(cx).active_diagram else { return };
        self.write_pdf(vec![shown], None, window, cx);
    }

    /// Asks how to export the open sequence diagram as a template of its lifelines.
    fn export_lifelines(
        &mut self,
        _: &ExportLifelines,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ws = self.workspace.read(cx);
        let Some(diagram) = ws.active_diagram.filter(|&d| shows_lifelines(ws.doc.model(), d))
        else {
            return;
        };
        crate::lifelines_dialog::open(cx.entity().downgrade(), diagram, window, cx);
    }

    /// Writes the lifelines of the sequence diagram `diagram` and its frame alone, the lines
    /// `length` long if given, as an image or PDF by `extension`.
    pub fn write_lifelines(
        &mut self,
        diagram: Id,
        length: Option<f32>,
        extension: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.flush_edits(window, cx);
        let measure = FontMeasure::new(window, self.settings.display());
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let mut scene = scene::build(model, diagram, &Preview::default(), &measure);
        umlcraft_notation::sequence::lifelines_only(&mut scene, length);
        let units = umlcraft_notation::svg::FINE_UNITS;
        let svg = umlcraft_notation::svg::render_scaled(&scene, &measure, units);
        let name = model.get(diagram).map(|e| e.name().to_owned()).unwrap_or_default();
        // Not the name the whole diagram is suggested under, which it must not replace.
        let stem = sanitize_file_name(&t!("lifelines.file_name", name = name));
        let project = ws.path.clone();
        let failed = if extension == "pdf" { "dialog.pdf_failed" } else { "dialog.image_failed" };
        let bytes = move || match extension {
            "pdf" => crate::png::pdf(&[svg], &name),
            "png" => Ok(crate::png::from_svg(&svg, crate::png::SCALE)?),
            _ => Ok(svg.into()),
        };
        write_export(project.as_deref(), &stem, extension, failed, bytes, window, cx);
    }

    /// Writes every diagram and structogram of the project into one PDF, a page each, in the
    /// order of the model tree.
    fn export_all_pdf(&mut self, _: &ExportAllPdf, window: &mut Window, cx: &mut Context<Self>) {
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let all: Vec<Id> = model
            .subtree(model.root())
            .into_iter()
            .filter(|&id| {
                model.diagram_kind(id).is_some()
                    || model.get(id).is_some_and(|e| e.kind().as_structogram().is_some())
            })
            .collect();
        let project = model.get(model.root()).map(|e| e.name().to_owned()).unwrap_or_default();
        self.write_pdf(all, Some(project), window, cx);
    }

    /// Writes `pages`, diagrams and structograms, as a PDF, drawn as on the canvas in the light
    /// theme; the file is named `name`, else after the first page.
    fn write_pdf(
        &mut self,
        pages: Vec<Id>,
        name: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.flush_edits(window, cx);
        let measure = FontMeasure::new(window, self.settings.display());
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let mut svgs = Vec::new();
        let mut titles = Vec::new();
        for id in pages {
            let (svg, title) = match model.get(id).and_then(|e| e.kind().as_structogram()) {
                Some(p) => {
                    let metrics = umlcraft_nsd::Metrics::for_platform();
                    let layout = umlcraft_nsd::layout::Layout::of(&p.structogram, metrics);
                    let palette = &umlcraft_nsd::svg::Palette::PLAIN;
                    let svg =
                        umlcraft_nsd::svg::render_with(&p.structogram, &layout, metrics, palette);
                    (svg, p.structogram.text().join(" "))
                }
                None => {
                    let scene = scene::build(model, id, &Preview::default(), &measure);
                    let units = umlcraft_notation::svg::FINE_UNITS;
                    let svg = umlcraft_notation::svg::render_scaled(&scene, &measure, units);
                    (svg, model.get(id).map(|e| e.name().to_owned()).unwrap_or_default())
                }
            };
            svgs.push(svg);
            if !title.trim().is_empty() {
                titles.push(title);
            }
        }
        if svgs.is_empty() {
            return;
        }
        let stem =
            sanitize_file_name(&name.or_else(|| titles.first().cloned()).unwrap_or_default());
        let title = titles.join(", ");
        let project = ws.path.clone();
        let bytes = move || crate::png::pdf(&svgs, &title);
        write_export(project.as_deref(), &stem, "pdf", "dialog.pdf_failed", bytes, window, cx);
    }

    // ----- Finding --------------------------------------------------------------------------

    /// Ctrl+P: an element or diagram of the project by its name, gone to when chosen.
    fn quick_open(&mut self, _: &QuickOpen, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_edits(window, cx);
        let ws = self.workspace.read(cx);
        let model = ws.doc.model();
        let mut entries = Vec::new();
        element_entries(model, model.root(), "", &mut entries);
        let view = cx.entity().downgrade();
        let focus = self.view_focus(cx);
        let placeholder = t!("finder.elements").to_string();
        let go = move |target: &finder::Target, window: &mut Window, cx: &mut App| {
            if let finder::Target::Element(id) = *target {
                view.update(cx, |this, cx| this.go_to(id, window, cx)).ok();
            }
        };
        finder::open(entries, placeholder, focus, go, window, cx);
    }

    /// Ctrl+Shift+P: a command of the File page or the ribbon, run when chosen.
    fn command_palette(&mut self, _: &CommandPalette, window: &mut Window, cx: &mut Context<Self>) {
        let entries = self.command_entries(cx);
        let view = cx.entity().downgrade();
        let focus = self.view_focus(cx);
        let placeholder = t!("finder.commands").to_string();
        let to = focus.clone();
        let run = move |target: &finder::Target, window: &mut Window, cx: &mut App| {
            if let finder::Target::Command(action) = target {
                view.update(cx, |this, cx| this.close_file_page(cx)).ok();
                to.dispatch_action(action.as_ref(), window, cx);
            }
        };
        finder::open(entries, placeholder, focus, run, window, cx);
    }

    /// The commands the palette offers: those of the File page, then of the ribbon's tabs, each
    /// where it is found. Disabled ones are left out.
    fn command_entries(&self, cx: &App) -> Vec<finder::Entry> {
        let mut out = Vec::new();
        let file = t!("menu.file").to_string();
        let mut push = |icon: Option<SharedString>, label: String, detail: String, action| {
            let label = label.trim().to_owned();
            out.push(finder::Entry {
                icon,
                label,
                detail,
                target: finder::Target::Command(action),
            });
        };
        for (_, icon, key, action) in file_page::saving_commands() {
            push(Some(icon), t!(key).to_string(), file.clone(), action);
        }
        for page in [FilePage::New, FilePage::Import, FilePage::Export] {
            let place = format!("{file} › {}", t!(page_key(page)));
            for c in self.page_commands(page, cx).into_iter().filter(|c| c.enabled) {
                let label = t!(format!("file_page.{}", c.key)).to_string();
                push(Some(c.icon), label, place.clone(), c.action);
            }
            if page == FilePage::Import {
                for (language, _, name) in file_page::SOURCE_LANGUAGES {
                    for folder in [false, true] {
                        let what =
                            if folder { t!("file_page.folder") } else { t!("file_page.files") };
                        let label = format!("{}: {what}", t!(name));
                        let action = Box::new(ImportSource { language, folder });
                        push(Some(icons::language_icon(language)), label, place.clone(), action);
                    }
                }
            }
        }
        for (_, icon, key, action) in file_page::closing_commands() {
            push(Some(icon), t!(key).to_string(), file.clone(), action);
        }
        let state = self.ribbon_state(cx);
        for (tab, tab_label) in ribbon::tabs(&state) {
            for group in ribbon::groups(tab, &state) {
                let place = format!("{tab_label} › {}", group.caption);
                for item in group.items.into_iter().filter(|item| item.enabled) {
                    if let Some(action) = item.action {
                        push(Some(item.icon.clone()), item.label.clone(), place.clone(), action);
                    }
                    let mut within = format!("{place} › {}", item.label);
                    for entry in item.menu {
                        match entry {
                            ribbon::MenuEntry::Command { label, icon, action } => push(
                                icon.or(Some(item.icon.clone())),
                                label,
                                within.clone(),
                                action,
                            ),
                            ribbon::MenuEntry::Check { label, action, .. } => {
                                push(None, label, within.clone(), action)
                            }
                            ribbon::MenuEntry::Button {
                                label,
                                icon,
                                action,
                                enabled: true,
                                ..
                            } => push(Some(icon), label, within.clone(), action),
                            ribbon::MenuEntry::Heading(heading) => {
                                within = format!("{place} › {} › {heading}", item.label);
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        out
    }

    /// Shows `id`: a diagram or structogram opens; an element is selected, on the diagram shown
    /// if it is there, else on the first diagram that shows it, and brought into view.
    fn go_to(&mut self, id: Id, window: &mut Window, cx: &mut Context<Self>) {
        self.close_file_page(cx);
        let shown = self.workspace.update(cx, |ws, cx| {
            let model = ws.doc.model();
            let rect = if crate::workspace::is_shown(model, id) {
                ws.open_diagram(id);
                ws.clear_selection();
                None
            } else {
                let on =
                    |d: Id| model.view(d).is_some_and(|v| v.presentations_of(id).next().is_some());
                let diagram = ws.active_diagram.filter(|&d| on(d)).or_else(|| {
                    model
                        .subtree(model.root())
                        .into_iter()
                        .find(|&d| crate::workspace::is_shown(model, d) && on(d))
                });
                let rect = diagram
                    .and_then(|d| model.view(d))
                    .and_then(|v| v.presentations_of(id).find_map(|p| p.bounds()));
                if let Some(d) = diagram {
                    ws.open_diagram(d);
                }
                ws.select_element(id);
                rect
            };
            cx.notify();
            rect
        });
        if let Some(rect) = shown {
            self.canvas.update(cx, |canvas, cx| canvas.reveal(rect, cx));
        }
        window.focus(&self.view_focus(cx), cx);
    }

    /// Puts the open diagram on the clipboard as SVG and as PNG, drawn as on the canvas in the
    /// light theme.
    fn copy_image(&mut self, _: &CopyImage, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_structogram(cx) {
            Some(view) => view.update(cx, |view, cx| view.copy_image(window, cx)),
            None => {
                let Some((svg, _)) = self.diagram_svg(window, cx) else { return };
                crate::png::copy(svg, crate::png::SCALE, window, cx);
            }
        }
    }

    /// The open diagram as an SVG image, drawn as on the canvas in the light theme, and the
    /// diagram's name.
    fn diagram_svg(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<(String, String)> {
        self.flush_edits(window, cx);
        let ws = self.workspace.read(cx);
        let diagram = ws.active_diagram?;
        let model = ws.doc.model();
        let measure = FontMeasure::new(window, self.settings.display());
        let scene = scene::build(model, diagram, &Preview::default(), &measure);
        // Fine units keep the letters evenly spaced in programs such as Word.
        let svg = umlcraft_notation::svg::render_scaled(
            &scene,
            &measure,
            umlcraft_notation::svg::FINE_UNITS,
        );
        let name = model.element(diagram).map(|e| e.name().to_owned()).unwrap_or_default();
        Some((svg, name))
    }

    /// Writes the open diagram as an SVG image, or rasterized as PNG, drawn as on the canvas
    /// in the light theme.
    fn export_image(&mut self, png: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((svg, name)) = self.diagram_svg(window, cx) else { return };
        let extension = if png { "png" } else { "svg" };
        let bytes = move || {
            anyhow::Ok(if png {
                crate::png::from_svg(&svg, crate::png::SCALE)?
            } else {
                svg.into()
            })
        };
        let project = self.workspace.read(cx).path.clone();
        let stem = sanitize_file_name(&name);
        write_export(
            project.as_deref(),
            &stem,
            extension,
            "dialog.image_failed",
            bytes,
            window,
            cx,
        );
    }

    fn report_export(
        &mut self,
        result: Result<umlcraft_asta_export::Report, umlcraft_asta_export::ExportError>,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(report) if report.is_complete() => {
                let detail = path.display().to_string();
                self.inform(PromptLevel::Info, &t!("dialog.export_done"), &detail, window, cx);
            }
            Ok(report) => {
                let count: usize = report.dropped.values().sum();
                let mut lines: Vec<String> = report
                    .dropped
                    .iter()
                    .map(|(key, n)| format!("{} ({n})", labels::export_dropped(key)))
                    .collect();
                lines.extend(report.problems);
                let message = t!("dialog.export_partial", count = count);
                let detail = t!("dialog.export_partial_detail", items = lines.join("\n"));
                self.inform(PromptLevel::Info, &message, &detail, window, cx);
            }
            Err(umlcraft_asta_export::ExportError::License) => {
                let detail = t!("dialog.astah_unlicensed");
                self.show_error(&t!("dialog.export_failed"), &detail, window, cx);
            }
            Err(err) => {
                let detail = crate::errors::export_error(&err);
                self.show_error(&t!("dialog.export_failed"), &detail, window, cx)
            }
        }
    }

    fn save_project(&mut self, _: &SaveProject, window: &mut Window, cx: &mut Context<Self>) {
        self.save(false, window, cx, None);
    }

    fn save_project_as(&mut self, _: &SaveProjectAs, window: &mut Window, cx: &mut Context<Self>) {
        self.save(true, window, cx, None);
    }

    /// Saves to the current file, or asks for one (always with `save_as`). Runs `then` after a
    /// successful save.
    fn save(
        &mut self,
        save_as: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: Option<Continuation>,
    ) {
        self.flush_edits(window, cx);
        let ws = self.workspace.read(cx);
        let current = ws.path.clone();
        // A project never saved may know where it would go (next to the file it came from).
        let draft = current.clone().or_else(|| ws.draft.clone());
        if let Some(path) = current.clone().filter(|_| !save_as) {
            if self.write(path, window, cx)
                && let Some(then) = then
            {
                then(self, window, cx);
            }
            return;
        }
        let project = ws.project_name();
        let suggested = draft
            .as_deref()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| format!("{}.{FILE_EXTENSION}", sanitize_file_name(&project)));
        // The dialog leaves the window usable: another project may be opened meanwhile.
        let generation = self.generation;
        let rx = cx.prompt_for_new_path(&start_directory(draft.as_deref()), Some(&suggested));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(path))) = rx.await else { return };
            let path = with_project_extension(path);
            this.update_in(cx, move |this, window, cx| {
                if this.generation != generation {
                    return;
                }
                if this.write(path, window, cx)
                    && let Some(then) = then
                {
                    then(this, window, cx);
                }
            })
            .ok();
        })
        .detach();
    }

    fn write(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match umlcraft_format::save(self.workspace.read(cx).doc.model(), &path) {
            Ok(()) => {
                self.workspace.update(cx, |ws, cx| {
                    ws.path = Some(path.clone());
                    ws.doc.mark_saved();
                    cx.notify();
                });
                self.remember(&path, cx);
                true
            }
            Err(err) => {
                self.show_error(
                    &t!("dialog.save_failed"),
                    &crate::errors::format_error(&err),
                    window,
                    cx,
                );
                false
            }
        }
    }

    fn remember(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.settings.remember(path);
        self.reload_menus(cx);
    }

    fn show_error(&self, message: &str, detail: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.inform(PromptLevel::Critical, message, detail, window, cx);
    }

    /// Shows a message with an OK button. The answer has to be awaited even though nobody
    /// needs it: dropping the receiver cancels the dialog before it appears.
    fn inform(
        &self,
        level: PromptLevel,
        message: &str,
        detail: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rx = window.prompt(level, message, Some(detail), &[t!("dialog.ok").as_ref()], cx);
        cx.spawn_in(window, async move |_, _| {
            rx.await.ok();
        })
        .detach();
    }

    fn quit(&mut self, _: &Quit, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm_discard(window, cx, Box::new(|_, _, cx| cx.quit()));
    }

    fn should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.flush_edits(window, cx);
        if self.close_confirmed || !self.workspace.read(cx).doc.is_dirty() {
            return true;
        }
        self.confirm_discard(
            window,
            cx,
            Box::new(|this, window, _| {
                this.close_confirmed = true;
                window.remove_window();
            }),
        );
        false
    }

    // ----- Edit and view ---------------------------------------------------------------------

    fn with_workspace(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Workspace)) {
        self.workspace.update(cx, |ws, cx| {
            f(ws);
            cx.notify();
        });
    }

    fn align(&mut self, alignment: Alignment, cx: &mut Context<Self>) {
        self.with_workspace(cx, |ws| ws.align_selection(alignment));
    }

    /// Asks for an SVG file and puts its picture on the open diagram, in the middle of the view.
    fn insert_picture(&mut self, _: &InsertPicture, window: &mut Window, cx: &mut Context<Self>) {
        if self.workspace.read(cx).active_diagram.is_none() {
            return;
        }
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            this.update_in(cx, |this, _, cx| {
                let at = this.canvas.read(cx).view_center();
                this.with_workspace(cx, |ws| {
                    ws.add_picture(&path, at);
                });
            })
            .ok();
        })
        .detach();
    }

    fn order(&mut self, order: ZOrder, cx: &mut Context<Self>) {
        self.with_workspace(cx, |ws| ws.reorder_selection(order));
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(copied) = self.workspace.read(cx).copy_selection() {
            self.clipboard = Some(copied);
            self.paste_count = 0;
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        self.with_workspace(cx, Workspace::delete_selection);
    }

    /// Pastes duplicates. In the diagram copied from, each paste lands a bit further down and
    /// right; elsewhere at the pointer.
    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        self.paste_clip(false, window, cx);
    }

    fn paste_as_reference(
        &mut self,
        _: &PasteAsReference,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.paste_clip(true, window, cx);
    }

    fn paste_clip(&mut self, as_reference: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((source, clip)) = self.clipboard.clone() else { return };
        let Some(origin) = clip.bounds() else { return };
        let same_diagram = self.workspace.read(cx).active_diagram == Some(source);
        let offset = if same_diagram && !as_reference {
            self.paste_count += 1;
            let step = 20.0 * self.paste_count as f32;
            umlcraft_model::Point::new(step, step)
        } else {
            let at = self.canvas.read(cx).paste_position(window);
            umlcraft_model::Point::new(at.x - origin.x, at.y - origin.y)
        };
        self.with_workspace(cx, |ws| ws.paste(&clip, offset, as_reference));
    }

    fn set_theme(&mut self, theme: &SetTheme, window: &mut Window, cx: &mut Context<Self>) {
        self.set_dark(theme.dark, window, cx);
    }

    fn choose_interface_scale(
        &mut self,
        choice: &SetInterfaceScale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_interface_scale(choice.percent, window, cx);
    }

    fn choose_language(
        &mut self,
        choice: &SetLanguage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_language(choice.code.clone(), window, cx);
    }

    fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        crate::settings_dialog::open(cx.entity().downgrade(), window, cx);
    }

    fn open_about(&mut self, _: &OpenAbout, window: &mut Window, cx: &mut Context<Self>) {
        if self.manual_update != ManualUpdate::Checking {
            self.manual_update = ManualUpdate::Idle;
        }
        crate::about_dialog::open(cx.entity().downgrade(), window, cx);
    }

    // ----- Settings --------------------------------------------------------------------------

    fn select_tool(&mut self, action: &SelectTool, _: &mut Window, cx: &mut Context<Self>) {
        let tool = action.tool;
        self.canvas.update(cx, |canvas, _| canvas.hand = false);
        self.workspace.update(cx, |ws, cx| {
            ws.tool = tool;
            cx.notify();
        });
    }

    /// Takes the hand, which moves the view, or lays it down again.
    fn use_hand(&mut self, _: &UseHand, _: &mut Window, cx: &mut Context<Self>) {
        self.canvas.update(cx, |canvas, cx| {
            canvas.hand = !canvas.hand;
            cx.notify();
        });
        self.workspace.update(cx, |ws, cx| {
            ws.tool = Tool::Select;
            cx.notify();
        });
        cx.notify();
    }

    fn toggle_model_tree(
        &mut self,
        _: &ToggleModelTree,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.model_tree_hidden = !self.settings.model_tree_hidden;
        self.panels_changed(window, cx);
    }

    fn toggle_properties(
        &mut self,
        _: &ToggleProperties,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.properties_hidden = !self.settings.properties_hidden;
        self.panels_changed(window, cx);
    }

    /// What had the focus may be in a panel now hidden, where no key reaches it: the view shown
    /// takes it.
    fn panels_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.view_focus(cx).focus(window, cx);
        self.settings.save();
        cx.notify();
    }

    fn new_diagram(&mut self, action: &NewDiagram, _: &mut Window, cx: &mut Context<Self>) {
        let item = match action.objects {
            true => NewItem::ObjectDiagram,
            false => NewItem::Diagram(action.kind),
        };
        self.workspace.update(cx, |ws, cx| {
            let model = ws.doc.model();
            // A selected package takes the diagram; anything else (a class, say) does not.
            let owner = ws
                .selected_element
                .filter(|&id| {
                    model.get(id).is_some_and(|e| {
                        matches!(e.kind(), ElementKind::Package) && item.applies_to(e.kind())
                    })
                })
                .unwrap_or(model.root());
            ws.add_item(owner, item);
            cx.notify();
        });
    }

    fn select_ribbon_tab(
        &mut self,
        action: &SelectRibbonTab,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ribbon_tab = action.tab;
        // From the file page, the tab leads back to the diagram; the ribbon stays as it was.
        if self.file_page.is_some() {
            self.close_file_page(cx);
            self.ribbon_unfolded_by_click = false;
            return;
        }
        // Choosing a tab of a folded ribbon unfolds it; the second click of a double click
        // must not fold it again.
        self.ribbon_unfolded_by_click = self.settings.ribbon_collapsed;
        if self.settings.ribbon_collapsed {
            self.settings.ribbon_collapsed = false;
            self.settings.save();
        }
        cx.notify();
    }

    fn toggle_ribbon(&mut self, _: &ToggleRibbon, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.ribbon_unfolded_by_click) {
            return;
        }
        self.settings.ribbon_collapsed = !self.settings.ribbon_collapsed;
        self.settings.save();
        cx.notify();
    }

    /// What the ribbon's buttons show and allow, from the workspace and the view shown.
    fn ribbon_state(&self, cx: &App) -> ribbon::State {
        let ws = self.workspace.read(cx);
        let props =
            ws.active_diagram.and_then(|d| ws.doc.model().get(d)).and_then(|e| match e.kind() {
                ElementKind::Diagram(p) => Some(p.clone()),
                _ => None,
            });
        let diagram = props.as_ref().map(|p| p.diagram);
        let structogram = self.active_structogram(cx).map(|view| view.read(cx).allowed());
        // A structogram's selection is its own; it pastes what the system's clipboard holds.
        let has_selection = match structogram {
            Some(allowed) => allowed.span,
            None => !ws.selection.is_empty(),
        };
        ribbon::State {
            props,
            structogram,
            tool: ws.tool,
            has_selection,
            can_align: ws.selected_nodes().len() > 1,
            can_paste: structogram.is_some() || (self.clipboard.is_some() && diagram.is_some()),
            can_wrap: has_selection && diagram == Some(DiagramKind::Sequence),
            theme: self.settings.dark,
            interface_scale: self.settings.scale(),
            hand: self.canvas.read(cx).hand,
            panels: (!self.settings.model_tree_hidden, !self.settings.properties_hidden),
            language: self.settings.language.clone(),
        }
    }

    /// The ribbon's tabs, and the open one: the chosen one, unless it is not offered now.
    fn ribbon_tabs(&self, state: &ribbon::State) -> (Vec<(RibbonTab, String)>, RibbonTab) {
        let tabs = ribbon::tabs(state);
        let chosen = tabs.iter().any(|(t, _)| *t == self.ribbon_tab);
        (tabs, if chosen { self.ribbon_tab } else { RibbonTab::Home })
    }

    /// The ribbon's tabs for the title bar.
    fn tab_strip(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (tabs, active) = self.ribbon_tabs(&self.ribbon_state(cx));
        let file_open = self.file_page.is_some();
        let active = (!file_open && !self.settings.ribbon_collapsed).then_some(active);
        ribbon::tab_strip(&t!("menu.file"), &tabs, active, file_open, cx)
            .id("ribbon-tabs")
            .on_scroll(cx.listener(Self::step_ribbon))
    }

    /// Below the title bar, unless folded, the ribbon card.
    fn ribbon(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.settings.ribbon_collapsed {
            return None;
        }
        let state = self.ribbon_state(cx);
        let (_, active) = self.ribbon_tabs(&state);
        // The gaps and the window's edges take about 40 px. The ribbon measures at an interface
        // scale of 100 %, so the room is what it would be then.
        let room = (f32::from(window.viewport_size().width) - 40.0) / shell::scale(cx);
        let (groups, compact) =
            ribbon::fit(|| ribbon::groups(active, &state), room, ribbon::text_width(window, cx));
        let focus = self.view_focus(cx);
        Some(
            div()
                .id("ribbon-area")
                .px(shell::GAP)
                .pt_0p5()
                .child(ribbon::render(groups, compact, &focus, cx))
                .on_scroll(cx.listener(Self::step_ribbon)),
        )
    }

    /// As in Word: the wheel over the ribbon or its tabs steps through the tabs, down to the
    /// right.
    fn step_ribbon(&mut self, event: &ScrollEvent, window: &mut Window, cx: &mut Context<Self>) {
        let away = self.settings.ribbon_collapsed || self.file_page.is_some();
        if away || !window.is_window_active() {
            return;
        }
        let steps = match event.delta {
            // One notch, however many lines the system scrolls for it, is one tab.
            ScrollDelta::Lines(lines) if lines.y == 0.0 => 0,
            ScrollDelta::Lines(lines) => -lines.y.signum() as i32,
            ScrollDelta::Pixels(pixels) => {
                // A touchpad scrolls in small steps: one tab per line's height.
                self.ribbon_wheel -= f32::from(pixels.y);
                let line = f32::from(window.line_height());
                let steps = (self.ribbon_wheel / line).trunc();
                self.ribbon_wheel -= steps * line;
                steps as i32
            }
        };
        let (tabs, active) = self.ribbon_tabs(&self.ribbon_state(cx));
        let Some(ix) = tabs.iter().position(|(t, _)| *t == active) else { return };
        let next = (ix as i32 + steps).clamp(0, tabs.len() as i32 - 1) as usize;
        if next != ix {
            self.ribbon_tab = tabs[next].0;
            cx.notify();
        }
        cx.stop_propagation();
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Switches to a dark or light theme, or with `None` to the system's appearance.
    pub fn set_dark(&mut self, dark: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.dark = dark;
        apply_theme(&self.settings, window, cx);
        self.settings.save();
    }

    /// Shows the interface at `percent` of its size; the diagram keeps its own zoom.
    pub fn set_interface_scale(
        &mut self,
        percent: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.interface_scale = Some(percent);
        apply_theme(&self.settings, window, cx);
        self.settings.save();
        cx.notify();
    }

    /// Switches the user interface to `language`, or with `None` to the system's language.
    pub fn set_language(
        &mut self,
        language: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.language = language;
        rust_i18n::set_locale(&self.settings.ui_language());
        self.settings.save();
        self.apply_keywords(cx);
        self.reload_menus(cx);
        self.sync_from_workspace(window, cx);
        // The fields' lists (Select items) take the new language too.
        self.properties.update(cx, |p, cx| {
            p.sync(window, cx);
            cx.notify();
        });
        window.refresh();
    }

    /// Writes new structograms with the keywords of a language (`de`, `en`), or as the user
    /// interface.
    pub fn set_structogram_keywords(&mut self, language: Option<String>, cx: &mut Context<Self>) {
        self.settings.structogram_keywords = language;
        self.settings.save();
        self.apply_keywords(cx);
    }

    fn apply_keywords(&mut self, cx: &mut Context<Self>) {
        let keywords = self.settings.keywords();
        self.workspace.update(cx, |ws, _| ws.keywords = keywords);
    }

    /// Changes how diagrams are drawn (visibility column, «abstract», `{readOnly}`,
    /// guillemets), for drawing, sizing boxes and exporting.
    pub fn change_display(&mut self, change: impl FnOnce(&mut Display), cx: &mut Context<Self>) {
        let mut display = self.settings.display();
        change(&mut display);
        self.settings.set_display(display);
        self.apply_display(cx);
    }

    /// Moved nodes line up with the others when they come close, or not.
    pub fn set_align_to_nodes(&mut self, on: bool, cx: &mut Context<Self>) {
        self.settings.align_to_nodes = Some(on);
        self.settings.save();
        self.canvas.update(cx, |canvas, _| canvas.align_to_nodes = on);
        cx.notify();
    }

    /// Lets UmlCraft ask GitHub for new versions, or not; agreeing checks at once.
    pub fn set_update_check(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.update_check = Some(on);
        self.settings.save();
        self.check_for_update(false, window, cx);
        cx.notify();
    }

    pub fn manual_update(&self) -> &ManualUpdate {
        &self.manual_update
    }

    /// Asks GitHub for the latest release in the background: when `asked` (the About dialog's
    /// button), at once and reporting how it went, else only if the user agreed and the last
    /// check is a day ago. A newer release shows in the title bar.
    pub fn check_for_update(&mut self, asked: bool, window: &mut Window, cx: &mut Context<Self>) {
        if asked {
            if self.manual_update == ManualUpdate::Checking {
                return;
            }
            self.manual_update = ManualUpdate::Checking;
            cx.notify();
        } else if !self.settings.update_due(update::now()) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let latest = cx.background_executor().spawn(async { update::fetch_latest() }).await;
            this.update(cx, |this, cx| {
                match latest {
                    Ok(tag) => {
                        let version = tag.trim().trim_start_matches('v').to_owned();
                        this.settings.latest_version = Some(version);
                        this.settings.last_update_check = Some(update::now());
                        this.settings.save();
                        if asked {
                            this.manual_update = match this.settings.available_update() {
                                Some(version) => ManualUpdate::Found(version),
                                None => ManualUpdate::UpToDate,
                            };
                        }
                    }
                    // Offline, the next start tries again; only the user's own check says so.
                    Err(_) if asked => this.manual_update = ManualUpdate::Failed,
                    Err(_) => {}
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn update_download(&self) -> UpdateDownload {
        self.update_download
    }

    /// Downloads `version` and installs it once the user saved or dropped their changes; UmlCraft
    /// quits for that and starts again. Where it cannot install itself, or after the download
    /// failed, it opens the release page instead.
    pub fn install_update(&mut self, version: String, window: &mut Window, cx: &mut Context<Self>) {
        let install = match (self.update_download, update::install()) {
            (UpdateDownload::Running(_), _) => return,
            (UpdateDownload::Idle, Some(install)) => install,
            _ => {
                cx.open_url(&update::release_url(&version));
                return;
            }
        };
        self.update_download = UpdateDownload::Running(None);
        cx.notify();
        let (progress_tx, progress) = async_channel::unbounded();
        let job = cx.background_executor().spawn(async move {
            let mut shown = None;
            update::download(install, &version, |done, total| {
                let percent = total.filter(|&t| t > 0).map(|t| (done * 100 / t).min(100) as u8);
                if percent != shown {
                    shown = percent;
                    let _ = progress_tx.try_send(percent);
                }
            })
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(percent) = progress.recv().await {
                let shown = this.update(cx, |this, cx| {
                    this.update_download = UpdateDownload::Running(percent);
                    cx.notify();
                });
                if shown.is_err() {
                    return;
                }
            }
            let downloaded = job.await;
            this.update_in(cx, move |this, window, cx| {
                // Cancelling the question leaves the update for another click, which takes the
                // file downloaded now.
                this.update_download = UpdateDownload::Idle;
                cx.notify();
                let Ok(package) = downloaded else {
                    this.update_download = UpdateDownload::Failed;
                    return;
                };
                this.confirm_discard(
                    window,
                    cx,
                    Box::new(move |this, _, cx| match update::apply(install, &package) {
                        Ok(()) => cx.quit(),
                        Err(_) => {
                            this.update_download = UpdateDownload::Failed;
                            cx.notify();
                        }
                    }),
                );
            })
            .ok();
        })
        .detach();
    }

    /// The update button's label for `version` while it downloads, or its plain label.
    pub fn update_label(&self, version: &str, plain: String) -> String {
        match self.update_download {
            UpdateDownload::Running(Some(percent)) => {
                t!("update.progress", version = version, percent = percent).to_string()
            }
            UpdateDownload::Running(None) => {
                t!("update.downloading", version = version).to_string()
            }
            UpdateDownload::Failed => t!("update.failed", version = version).to_string(),
            UpdateDownload::Idle => plain,
        }
    }

    /// Saves the settings and draws, sizes and exports diagrams as they say from now on.
    fn apply_display(&mut self, cx: &mut Context<Self>) {
        self.settings.save();
        let display = self.settings.display();
        self.canvas.update(cx, |canvas, cx| {
            canvas.display = display;
            cx.notify();
        });
        self.workspace.update(cx, |ws, cx| {
            ws.measure = Box::new(AppMeasure::new(cx, display));
            cx.notify();
        });
    }

    fn reload_menus(&mut self, cx: &mut Context<Self>) {
        install_menus(cx);
        cx.notify();
    }

    // ----- Rendering -------------------------------------------------------------------------

    /// All above the ribbon in one row: logo, save, undo and redo, the ribbon's tabs, the
    /// project's name, the search, and the panels, about and settings; the window's controls on
    /// the right are the title bar's own.
    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (tabs, _) = self.ribbon_tabs(&self.ribbon_state(cx));
        let file = t!("menu.file");
        let labels = tabs.iter().map(|(_, label)| label.as_str()).chain([file.as_ref()]);
        let tabs_width = ribbon::strip_width(labels, ribbon::text_width(window, cx));
        let tabs = self.tab_strip(cx).into_any_element();
        let update = self.settings.available_update();
        // What the bar has beside the window's controls, which must not be pushed out of the
        // window; and what is left of it beside the logo, Save and the tabs, at an interface
        // scale of 100 %.
        let bar = window.viewport_size().width - WINDOW_CONTROLS;
        let mut room = f32::from(bar) / shell::scale(cx) - 86.0 - tabs_width;
        if update.is_some() {
            room -= 140.0;
        }
        let shown = TitleBarFit::new(room);
        let ws = self.workspace.read(cx);
        // The step's name, e.g. "Undo Delete".
        let named = |label: Option<&str>, key: &str, plain: &str| match label {
            Some(what) if !what.is_empty() => t!(key, what = what).to_string(),
            _ => t!(plain).to_string(),
        };
        let undo_tip = named(ws.doc.undo_label(), "toolbar.undo_named", "toolbar.undo");
        let redo_tip = named(ws.doc.redo_label(), "toolbar.redo_named", "toolbar.redo");
        let project = ws.file_name().unwrap_or_else(|| ws.project_name());
        let find_tip = if cfg!(target_os = "macos") {
            t!("finder.button_tip_mac")
        } else {
            t!("finder.button_tip")
        }
        .to_string();
        let panel = |id: &'static str,
                     icon: &str,
                     hidden: bool,
                     tips: [&str; 2],
                     action: Box<dyn Action>| {
            let tip = t!(tips[usize::from(hidden)]).to_string();
            let button =
                shell::title_bar_button(id, icons::fluent(icon), tip.clone(), action.boxed_clone());
            shell::in_title_bar(button.tooltip_with_action(tip, action.as_ref(), None))
        };
        let muted = cx.theme().muted_foreground;
        let divider = || div().w(px(1.0)).h(shell::ui(16.0)).mx_1().bg(cx.theme().border);
        // A grey strip of its own above the diagram, with no line.
        // The window's controls keep their size: the bar grows with the interface, but does not
        // get lower than they are.
        let height = TITLE_BAR_HEIGHT.max(shell::ui_px(f32::from(TITLE_BAR_HEIGHT), cx));
        // On Linux the bar's own close button would drop the window without asking
        // `on_window_should_close`.
        let view = cx.entity().downgrade();
        let close = move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            if view.update(cx, |this, cx| this.should_close(window, cx)).unwrap_or(true) {
                window.remove_window();
            }
        };
        let title_bar = TitleBar::new().on_close_window(close);
        title_bar.h(height).bg(shell::title_bar_background(cx)).border_b_0().child(
            h_flex()
                .flex_1()
                .max_w(bar)
                .overflow_hidden()
                .gap_1()
                .child(img(icons::LOGO).flex_none().size(shell::ui(18.0)).mr_1())
                .child(shell::in_title_bar(shell::title_bar_button(
                    "save",
                    icons::fluent("save"),
                    t!("toolbar.save"),
                    Box::new(SaveProject),
                )))
                .when(shown.undo, |this| {
                    this.child(shell::in_title_bar(
                        shell::title_bar_button(
                            "undo",
                            icons::fluent("arrow_undo"),
                            undo_tip,
                            Box::new(Undo),
                        )
                        .disabled(!ws.doc.can_undo()),
                    ))
                    .child(shell::in_title_bar(
                        shell::title_bar_button(
                            "redo",
                            icons::fluent("arrow_redo"),
                            redo_tip,
                            Box::new(Redo),
                        )
                        .disabled(!ws.doc.can_redo()),
                    ))
                })
                .child(divider())
                .child(shell::in_title_bar(tabs))
                .child(h_flex().flex_1().min_w_0().justify_center().gap_1().px_2().text_sm().when(
                    shown.name,
                    |this| {
                        this.child(div().min_w_0().truncate().child(project))
                            .when(ws.doc.is_dirty(), |this| {
                                this.child(div().text_color(muted).child("•"))
                            })
                    },
                ))
                .when(shown.search, |this| {
                    this.child(shell::in_title_bar(if shown.search_field {
                        Button::new("find")
                            .outline()
                            .small()
                            .w(shell::ui(220.0))
                            .child(
                                h_flex()
                                    .w_full()
                                    .gap_2()
                                    .text_color(muted)
                                    .child(shell::icon("icons/search.svg").size(shell::ui(14.0)))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_left()
                                            .truncate()
                                            .child(t!("finder.button")),
                                    )
                                    .children(gpui_kit::component::kbd::Kbd::binding_for_action(
                                        &QuickOpen, None, window,
                                    )),
                            )
                            .tooltip(find_tip)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(QuickOpen), cx)
                            })
                    } else {
                        shell::title_bar_button(
                            "find",
                            "icons/search.svg",
                            find_tip,
                            Box::new(QuickOpen),
                        )
                    }))
                })
                .when_some(update, |this, version| {
                    let plain = t!("toolbar.update", version = version).to_string();
                    let label = self.update_label(&version, plain);
                    let tip = match (self.update_download, update::install()) {
                        (UpdateDownload::Failed, _) | (_, None) => t!("toolbar.update_tip"),
                        _ => t!("toolbar.update_install_tip"),
                    };
                    let running = matches!(self.update_download, UpdateDownload::Running(_));
                    this.child(shell::in_title_bar(
                        Button::new("update")
                            .primary()
                            .small()
                            .label(label)
                            .tooltip(tip.to_string())
                            .disabled(running)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.install_update(version.clone(), window, cx);
                            })),
                    ))
                })
                .when(shown.panels, |this| {
                    this.child(panel(
                        "toggle-model-tree",
                        "panel_left",
                        self.settings.model_tree_hidden,
                        ["toolbar.hide_model_tree", "toolbar.show_model_tree"],
                        Box::new(ToggleModelTree),
                    ))
                    .child(panel(
                        "toggle-properties",
                        "panel_right",
                        self.settings.properties_hidden,
                        ["toolbar.hide_properties", "toolbar.show_properties"],
                        Box::new(ToggleProperties),
                    ))
                })
                .when(shown.app, |this| {
                    this.child(shell::in_title_bar(shell::title_bar_button(
                        "about",
                        icons::fluent("info"),
                        t!("toolbar.about"),
                        Box::new(OpenAbout),
                    )))
                    .child(
                        shell::in_title_bar(shell::title_bar_button(
                            "settings",
                            icons::fluent("settings"),
                            t!("toolbar.settings"),
                            Box::new(OpenSettings),
                        ))
                        .mr_1(),
                    )
                }),
        )
    }

    /// Until the user answered: whether UmlCraft may ask GitHub for new versions, with a link
    /// to what that tells GitHub.
    fn update_question(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        if self.settings.update_check.is_some() {
            return None;
        }
        let answer = |on: bool| {
            cx.listener(move |this: &mut Self, _: &ClickEvent, window, cx| {
                this.set_update_check(on, window, cx);
            })
        };
        let bar = h_flex()
            .gap_2()
            .px_3()
            .py_1()
            .text_sm()
            .child(div().flex_1().child(t!("update.question").to_string()))
            .child(
                Button::new("update-privacy")
                    .link()
                    .small()
                    .label(t!("update.privacy").to_string())
                    .on_click(|_, window, cx| crate::privacy_dialog::open(window, cx)),
            )
            .child(
                Button::new("update-yes")
                    .primary()
                    .small()
                    .label(t!("update.yes").to_string())
                    .on_click(answer(true)),
            )
            .child(
                Button::new("update-no")
                    .ghost()
                    .small()
                    .label(t!("update.no").to_string())
                    .on_click(answer(false)),
            );
        Some(div().px(shell::GAP).pt(shell::GAP).child(shell::card(cx).child(bar)))
    }

    fn model_browser(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let meta = self.tree_meta.clone();
        let menu_meta = self.tree_meta.clone();
        let muted = cx.theme().muted_foreground;
        let drop_highlight = cx.theme().list_active;
        let workspace = self.workspace.clone();
        let tree_state = self.tree.clone();
        let count = self.workspace.read(cx).doc.model().len();
        let header = panel_header(None, t!("panel.model"), Some(count.to_string()), cx);
        v_flex().size_full().child(header).child(
            div().flex_1().min_h_0().py_1().key_context("ModelTree").child(
                tree(&self.tree, move |ix, entry, selected, window, cx| {
                    let item = entry.item();
                    let meta = meta.get(&item.id);
                    let kind = meta.map(|m| m.kind.type_name()).unwrap_or_default();
                    // Members and other elements without an icon keep the names in line.
                    let icon = match meta.and_then(|m| m.icon.clone()) {
                        Some(icon) => shell::icon(icon).size_4().into_any_element(),
                        None => div().size_4().into_any_element(),
                    };
                    // A chevron says whether the item opens (right) or is open (down), as in
                    // the Explorer; items without children keep its room empty.
                    let chevron = match (entry.is_folder(), entry.is_expanded()) {
                        (false, _) => div().size_4().into_any_element(),
                        (true, expanded) => {
                            let name = if expanded {
                                IconName::ChevronDown
                            } else {
                                IconName::ChevronRight
                            };
                            Icon::new(name).size_4().text_color(muted).into_any_element()
                        }
                    };
                    // A click on the chevron reaches the tree, which selects the item and opens
                    // or closes it; a click on the name only selects it.
                    let tree = tree_state.clone();
                    let name = h_flex()
                        .id(("tree-name", ix))
                        .flex_1()
                        .min_w_0()
                        .pl_1()
                        .gap_2()
                        .child(icon)
                        .child(
                            shell::name_and_note(
                                item.label.clone(),
                                t!(format!("kind.{kind}")).to_string(),
                                FontWeight::NORMAL,
                                window,
                                cx,
                            )
                            .gap_2(),
                        )
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            tree.update(cx, |tree, cx| tree.set_selected_index(Some(ix), cx));
                        });
                    let mut row = div()
                        .id(("tree-row", ix))
                        .w_full()
                        .child(h_flex().overflow_hidden().child(chevron).child(name));
                    // Every element but the root can be dragged: into another tree item (to
                    // change its owner) or onto the canvas (to show it there).
                    if let Some(meta) = meta.filter(|m| !m.is_root) {
                        let dragged = DraggedElement { id: meta.id, label: item.label.clone() };
                        row = row.on_drag(dragged, |d, _, _, cx| cx.new(|_| d.clone()));
                    }
                    if let Some(target) = meta.map(|m| m.id) {
                        let workspace = workspace.clone();
                        row = row
                            .drag_over::<DraggedElement>(move |style, _, _, _| {
                                style.bg(drop_highlight)
                            })
                            .on_drop(move |d: &DraggedElement, _, cx| {
                                let id = d.id;
                                workspace.update(cx, |ws, cx| {
                                    ws.move_into(id, target);
                                    cx.notify();
                                });
                            });
                    }
                    ListItem::new(ix)
                        .selected(selected)
                        // One level in is a chevron and its gap: a child's chevron sits below
                        // its parent's icon.
                        .pl(shell::ui(4.0 + 20.0 * entry.depth() as f32))
                        .child(row)
                })
                .context_menu(move |_, entry, menu, window, cx| {
                    match menu_meta.get(&entry.item().id) {
                        Some(meta) => tree_menu(meta, menu, window, cx),
                        None => menu,
                    }
                }),
            ),
        )
    }

    /// The diagram or structogram shown, both on the canvas; the zoom over it is the main
    /// view's. Without a diagram the canvas shows its empty grid.
    fn diagram_area(&self) -> impl IntoElement {
        let content = self.canvas.clone().into_any_element();
        let body = div().relative().flex_1().min_h_0().child(content);
        // Nothing of the diagram area draws over the panels beside it.
        v_flex().size_full().overflow_hidden().child(body)
    }

    /// The properties panel under a heading that names what it shows, like "CLASS".
    fn properties_area(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let ws = self.workspace.read(cx);
        let shown = ws.shown_element().and_then(|id| ws.doc.model().get(id));
        let kind = shown.map(|e| e.kind());
        let structogram = self.properties.read(cx).structogram_heading(cx);
        let header = match kind {
            // The structogram's selected element, or the structogram itself.
            _ if structogram.is_some() => {
                panel_header(None, structogram.unwrap_or_default().to_uppercase(), None, cx)
            }
            Some(kind) => panel_header(
                shown.and_then(icons::element_icon),
                t!(format!("kind.{}", kind.type_name())).to_uppercase(),
                None,
                cx,
            ),
            None => panel_header(None, t!("panel.properties").to_string(), None, cx),
        };
        v_flex().size_full().child(header).child(
            div()
                .id("properties-scroll")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(self.properties.clone()),
        )
    }

    /// The arrow and the hand, then zoom out, the zoom (resets it), zoom in and zoom to fit,
    /// floating over the canvas.
    fn zoom_pill(&self, zoom: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let zoom = (zoom * 100.0).round();
        let hand = self.canvas.read(cx).hand;
        let arrow = !hand && self.workspace.read(cx).tool == Tool::Select;
        let arrow = shell::toggled(
            shell::icon_button(
                "use-arrow",
                icons::fluent("cursor"),
                t!("tool_tip.arrow"),
                Box::new(SelectTool { tool: Tool::Select }),
            ),
            arrow,
            cx,
        );
        let hand = shell::toggled(
            shell::icon_button(
                "use-hand",
                icons::fluent("hand_left"),
                t!("tool_tip.hand"),
                Box::new(UseHand),
            ),
            hand,
            cx,
        );
        shell::panel_card(cx)
            .occlude()
            .rounded_full()
            .flex()
            .items_center()
            .gap_0p5()
            .px_1()
            .py_0p5()
            .child(arrow)
            .child(hand)
            .child(div().w(px(1.0)).h(shell::ui(16.0)).mx_1().bg(cx.theme().border))
            .child(shell::icon_button(
                "zoom-out",
                icons::fluent("zoom_out"),
                t!("menu.zoom_out"),
                Box::new(ZoomOut),
            ))
            .child(
                Button::new("zoom-reset")
                    .ghost()
                    .small()
                    .label(format!("{zoom} %"))
                    .tooltip(if cfg!(target_os = "macos") {
                        t!("toolbar.zoom_reset_mac")
                    } else {
                        t!("toolbar.zoom_reset")
                    })
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(ResetZoom), cx)),
            )
            .child(shell::icon_button(
                "zoom-in",
                icons::fluent("zoom_in"),
                t!("menu.zoom_in"),
                Box::new(ZoomIn),
            ))
            .child(shell::icon_button(
                "zoom-fit",
                icons::fluent("zoom_fit"),
                t!("toolbar.zoom_fit"),
                Box::new(ZoomToFit),
            ))
    }

    /// While a file is opened, imported or exported: what is happening, floating over the
    /// diagram above the zoom; an export to Astah can be cancelled there.
    fn busy_card(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let text = match self.busy? {
            Busy::Opening => t!("status.opening"),
            Busy::ExportingAstah => t!("status.exporting"),
            Busy::ImportingSource => t!("status.importing"),
            Busy::ImportingAstah => t!("status.importing_astah"),
            Busy::ImportingStarUml => t!("status.importing_mdj"),
            Busy::ImportingSql => t!("status.importing_sql"),
        };
        let cancel = (self.busy == Some(Busy::ExportingAstah)).then(|| {
            let cancel = self.cancel_export.clone();
            Button::new("cancel-export")
                .ghost()
                .xsmall()
                .label(t!("status.cancel").to_string())
                .on_click(move |_, _, _| {
                    if let Some(cancel) = &cancel {
                        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                })
        });
        Some(
            shell::panel_card(cx)
                .occlude()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1p5()
                .text_sm()
                .child(text.to_string())
                .children(cancel)
                .into_any_element(),
        )
    }
}

/// How many new elements or diagrams the tree's menu lists itself, not in a menu of their own.
const MAX_FLAT: usize = 6;

/// The menu that adds one of `items` to `target`, each with its icon.
fn new_items_menu(
    target: Id,
    items: Vec<NewItem>,
) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static {
    move |menu, _, _| {
        items.iter().fold(menu, |menu, &item| {
            let action = Box::new(TreeCommand { target, command: TreeCommandKind::New(item) });
            let key = item.key();
            let label = t!(key.as_str());
            match icons::new_item_icon(item) {
                Some(icon) => menu.menu_with_icon(label, shell::icon(icon), action),
                None => menu.menu(label, action),
            }
        })
    }
}

/// The menu of an element in the model tree.
fn tree_menu(
    meta: &TreeMeta,
    menu: PopupMenu,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let target = meta.id;
    let command = |command| Box::new(TreeCommand { target, command });
    let mut menu = menu;
    if meta.kind.as_diagram().is_some() || matches!(meta.kind, ElementKind::Structogram(_)) {
        menu = menu.menu(t!("menu.open_diagram"), command(TreeCommandKind::Open)).separator();
    }
    if matches!(meta.kind, ElementKind::Package | ElementKind::Model) {
        menu =
            menu.menu(t!("menu.show_contents"), command(TreeCommandKind::ShowContents)).separator();
    }
    let items = [
        NewItem::Element(NodeTool::Package),
        NewItem::Element(NodeTool::Subsystem),
        NewItem::Element(NodeTool::Class),
        NewItem::Element(NodeTool::Interface),
        NewItem::Element(NodeTool::Enumeration),
        NewItem::Element(NodeTool::DataType),
        NewItem::Element(NodeTool::Actor),
        NewItem::Element(NodeTool::UseCase),
        NewItem::Element(NodeTool::SystemBoundary),
        NewItem::Element(NodeTool::Partition),
        NewItem::Element(NodeTool::State),
        NewItem::Element(NodeTool::Component),
        NewItem::Element(NodeTool::Artifact),
        NewItem::Element(NodeTool::DeploymentNode),
        NewItem::Element(NodeTool::Port),
        NewItem::Element(NodeTool::ErEntity),
        NewItem::Element(NodeTool::ErRelationship),
        NewItem::Element(NodeTool::ErAttribute),
        NewItem::Attribute,
        NewItem::Operation,
        NewItem::Literal,
        NewItem::ExtensionPoint,
        NewItem::TemplateParameter,
    ];
    let elements: Vec<NewItem> = items.into_iter().filter(|i| i.applies_to(&meta.kind)).collect();
    let blocks: Vec<(&str, Vec<NewItem>)> = DIAGRAM_BLOCKS
        .into_iter()
        .map(|(key, kinds)| (key, kinds.iter().copied().filter(|i| i.applies_to(&meta.kind))))
        .map(|(key, kinds)| (key, kinds.collect()))
        .filter(|(_, kinds): &(_, Vec<_>)| !kinds.is_empty())
        .collect();
    // A few items stand in the menu itself as "New: …"; more, as a package offers, in menus of
    // their own, the diagrams in blocks.
    let flat = |menu: PopupMenu, items: &[NewItem]| {
        items.iter().fold(menu, |menu, &item| {
            let key = item.key();
            let label = format!("{} {}", t!("menu.new_prefix"), t!(key.as_str()));
            menu.menu(label, command(TreeCommandKind::New(item)))
        })
    };
    if elements.len() > MAX_FLAT {
        let submenu = new_items_menu(target, elements);
        menu = menu.submenu(t!("menu.new_element"), window, cx, submenu).separator();
    } else if !elements.is_empty() {
        menu = flat(menu, &elements).separator();
    }
    if blocks.iter().map(|(_, kinds)| kinds.len()).sum::<usize>() > MAX_FLAT {
        menu = menu.label(t!("ribbon.new_diagram"));
        for (key, kinds) in blocks {
            let label = t!(format!("menu.new_{key}"));
            menu = menu.submenu(label, window, cx, new_items_menu(target, kinds));
        }
        menu = menu.separator();
    } else if !blocks.is_empty() {
        let kinds: Vec<NewItem> = blocks.into_iter().flat_map(|(_, kinds)| kinds).collect();
        menu = flat(menu, &kinds).separator();
    }
    if let Some([up, down]) = meta.moves {
        menu = menu
            .menu_with_disabled(t!("menu.move_up"), command(TreeCommandKind::MoveUp), !up)
            .menu_with_disabled(t!("menu.move_down"), command(TreeCommandKind::MoveDown), !down)
            .separator();
    }
    menu = menu.menu(t!("menu.rename"), command(TreeCommandKind::Rename));
    if !meta.is_root {
        menu = menu.menu(t!("menu.delete"), command(TreeCommandKind::Delete));
    }
    menu
}

/// The tree nodes folded and unfolded by hand.
struct TreeFolds<'a> {
    collapsed: &'a HashSet<SharedString>,
    expanded: &'a HashSet<SharedString>,
}

/// The entries of the quick search for `id` and what the model tree shows below it, in the
/// tree's order; `path` names its owners. The project itself is not one.
fn element_entries(model: &Model, id: Id, path: &str, out: &mut Vec<finder::Entry>) {
    let Some(e) = model.get(id) else { return };
    let name = labels::tree_name(model, e);
    let below = if id == model.root() {
        String::new()
    } else {
        let kind = labels::kind_label(e);
        let detail = if path.is_empty() { kind } else { format!("{kind} · {path}") };
        out.push(finder::Entry {
            icon: icons::element_icon(e),
            label: name.clone(),
            detail,
            target: finder::Target::Element(id),
        });
        if path.is_empty() { name } else { format!("{path} › {name}") }
    };
    for child in labels::tree_children(model, e) {
        element_entries(model, child, &below, out);
    }
}

/// The text naming a page of the File page.
fn page_key(page: FilePage) -> &'static str {
    match page {
        FilePage::Info => "file_page.info",
        FilePage::New => "file_page.new",
        FilePage::Open => "file_page.open",
        FilePage::Import => "file_page.import",
        FilePage::Export => "file_page.export",
    }
}

fn tree_item(
    model: &Model,
    id: Id,
    folds: &TreeFolds,
    meta: &mut HashMap<SharedString, TreeMeta>,
) -> TreeItem {
    let e = model.get(id).expect("tree only visits existing elements");
    let key = SharedString::from(id.to_string());
    meta.insert(
        key.clone(),
        TreeMeta {
            id,
            kind: e.kind().clone(),
            icon: icons::element_icon(e),
            is_root: id == model.root(),
            moves: member_moves(model, id),
        },
    );
    let children: Vec<TreeItem> = labels::tree_children(model, e)
        .into_iter()
        .map(|c| tree_item(model, c, folds, meta))
        .collect();
    let expanded = if folds.expanded.contains(&key) {
        true
    } else if folds.collapsed.contains(&key) {
        false
    } else {
        !labels::tree_folded(e)
    };
    TreeItem::new(key.clone(), labels::tree_name(model, e)).expanded(expanded).children(children)
}

/// The widths the model tree and the properties start with.
/// The room for the window's controls and the bar's padding before the logo.
const WINDOW_CONTROLS: Pixels = px(124.0);

/// What the title bar shows beside the logo, Save and the tabs, which are always there. What a
/// narrow window leaves out is on the View tab, on the File page or has a shortcut.
#[derive(Debug, PartialEq, Eq)]
struct TitleBarFit {
    search: bool,
    undo: bool,
    panels: bool,
    /// About and Settings.
    app: bool,
    /// The project's name, which the window has too.
    name: bool,
    /// The search as a field, not only its icon.
    search_field: bool,
}

impl TitleBarFit {
    /// For `room` pixels: an icon takes 32 of them, the name at least 90 and the field 220.
    fn new(room: f32) -> Self {
        Self {
            search: room >= 32.0,
            undo: room >= 96.0,
            panels: room >= 160.0,
            app: room >= 224.0,
            name: room >= 314.0,
            search_field: room >= 502.0,
        }
    }
}

/// The widths of the model tree and the properties, both made smaller by the same share where
/// they would leave the diagram less than the zoom's card takes at the interface's `scale`. A
/// hidden one has no width.
fn panel_widths(tree: Pixels, properties: Pixels, window: Pixels, scale: f32) -> (Pixels, Pixels) {
    let diagram = px(230.0) * scale;
    let both = tree + properties;
    let room = (window - diagram - shell::GAP * 4.0).max(px(0.0));
    if both <= room {
        return (tree, properties);
    }
    let share = room / both;
    (tree * share, properties * share)
}

const TREE_WIDTH: Pixels = px(260.0);
const PROPERTIES_WIDTH: Pixels = px(300.0);
const CHECK_HEIGHT: Pixels = px(180.0);

/// A card's heading: an optional icon, the title and, muted, a detail such as a count.
fn panel_header(
    icon: Option<SharedString>,
    title: impl Into<SharedString>,
    detail: Option<String>,
    cx: &App,
) -> impl IntoElement {
    let muted = cx.theme().muted_foreground;
    h_flex()
        .gap_2()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .when_some(icon, |this, icon| this.child(shell::icon(icon).size_4().text_color(muted)))
        .child(div().text_sm().font_semibold().child(title.into()))
        .child(div().flex_1())
        .when_some(detail, |this, detail| {
            this.child(div().text_xs().text_color(muted).child(detail))
        })
}

/// A readable name for an Astah metaclass, e.g. `UMatrixDiagramImp` → `MatrixDiagram`.
fn astah_class_label(class: &str) -> &str {
    let name = class.strip_suffix("Imp").unwrap_or(class);
    name.strip_prefix('U').filter(|rest| rest.starts_with(char::is_uppercase)).unwrap_or(name)
}

fn menu_item(key: &str, action: impl Action) -> MenuItem {
    MenuItem::action(t!(key).to_string(), action)
}

/// The platform's menu bar (macOS) holds only what the system expects of every app: the app
/// menu and the standard edit commands. Everything else is in the ribbon and on the File page,
/// as on the other systems.
fn menus() -> Vec<Menu> {
    vec![
        // macOS names the first menu after the app, whatever it is called here.
        Menu::new("").items([
            menu_item("menu.about", OpenAbout),
            menu_item("menu.settings", OpenSettings),
            MenuItem::separator(),
            menu_item("menu.quit", Quit),
        ]),
        Menu::new(t!("menu.edit").to_string()).items([
            menu_item("toolbar.undo", Undo),
            menu_item("toolbar.redo", Redo),
            MenuItem::separator(),
            menu_item("menu.cut", Cut),
            menu_item("menu.copy", Copy),
            menu_item("menu.paste", Paste),
            menu_item("menu.select_all", SelectAll),
        ]),
    ]
}

/// Installs [`menus`] again, as after a change of language.
fn install_menus(cx: &mut App) {
    cx.set_menus(menus());
}

/// The dark or light theme `settings` choose, or without a choice the one of the system's
/// appearance, and the interface's size.
fn apply_theme(settings: &Settings, window: &mut Window, cx: &mut App) {
    match settings.dark {
        Some(dark) => {
            Theme::change(if dark { ThemeMode::Dark } else { ThemeMode::Light }, Some(window), cx)
        }
        None => Theme::sync_system_appearance(Some(window), cx),
    }
    // The dark theme draws the frames of inputs, unchecked radio buttons and checkboxes in its
    // border color, neutral-800 on neutral-950, which hardly shows; a lighter grey does.
    if cx.theme().is_dark() {
        Theme::update(cx, |theme| theme.input = hsla(0.0, 0.0, 0.40, 1.0));
    }
    // Last: a theme may bring a font size of its own.
    shell::set_scale(settings.scale(), cx);
}

/// A new project: only the model, no diagram yet.
fn blank_document() -> Document {
    Document::new(Model::new(t!("project.untitled").to_string()))
}

fn with_project_extension(path: PathBuf) -> PathBuf {
    with_extension(path, FILE_EXTENSION)
}

pub(crate) fn with_extension(path: PathBuf, extension: &str) -> PathBuf {
    if path.extension().is_some_and(|e| e.eq_ignore_ascii_case(extension)) {
        return path;
    }
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(format!(".{extension}"));
    path.with_file_name(name)
}

/// The installed Astah used for exporting, looked up once.
fn astah() -> Option<&'static umlcraft_asta_export::Astah> {
    static ASTAH: std::sync::OnceLock<Option<umlcraft_asta_export::Astah>> =
        std::sync::OnceLock::new();
    ASTAH.get_or_init(umlcraft_asta_export::Astah::find).as_ref()
}

pub(crate) fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' })
        .collect();
    let cleaned = cleaned.trim();
    if cleaned.is_empty() { "project".to_owned() } else { cleaned.to_owned() }
}

/// Whether `diagram` is a sequence diagram with lifelines on it.
fn shows_lifelines(model: &umlcraft_model::Model, diagram: Id) -> bool {
    model.diagram_kind(diagram) == Some(DiagramKind::Sequence)
        && model.view(diagram).is_some_and(|v| {
            v.presentations()
                .iter()
                .any(|p| matches!(p.shape, umlcraft_model::Shape::Lifeline { .. }))
        })
}

/// Asks where to write an export with `extension`, suggesting `stem` next to `project`, then
/// writes what `bytes` makes in the background; a failure is reported with the message `failed`.
pub(crate) fn write_export<T: 'static>(
    project: Option<&Path>,
    stem: &str,
    extension: &'static str,
    failed: &'static str,
    bytes: impl FnOnce() -> anyhow::Result<Vec<u8>> + Send + 'static,
    window: &mut Window,
    cx: &mut Context<T>,
) {
    let suggested = format!("{stem}.{extension}");
    let rx = cx.prompt_for_new_path(&start_directory(project), Some(&suggested));
    cx.spawn_in(window, async move |_, cx| {
        let Ok(Ok(Some(path))) = rx.await else { return };
        let path = with_extension(path, extension);
        let written = cx
            .background_executor()
            .spawn(async move {
                umlcraft_mcp::host::write_replacing(&path, &bytes()?).map_err(anyhow::Error::msg)
            })
            .await;
        if let Err(err) = written {
            cx.update(|window, cx| {
                let detail = err.to_string();
                let rx = window.prompt(
                    PromptLevel::Critical,
                    &t!(failed),
                    Some(&detail),
                    &[t!("dialog.ok").as_ref()],
                    cx,
                );
                cx.spawn(async move |_| rx.await.ok()).detach();
            })
            .ok();
        }
    })
    .detach();
}

/// Where file dialogs start: next to the project file, else in the user's documents.
pub(crate) fn start_directory(project: Option<&Path>) -> PathBuf {
    project
        .and_then(Path::parent)
        .map(Path::to_path_buf)
        .or_else(documents_dir)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub(crate) fn documents_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?);
    let documents = home.join("Documents");
    Some(if documents.is_dir() { documents } else { home })
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Actions start at the focused element; with nothing focused (at start, or after a
        // menu or dialog closed) the toolbar and shortcuts would not reach this view. Held by
        // this view while no diagram was shown, the focus goes to a diagram once one shows.
        let view_focus = self.view_focus(cx);
        if window.focused(cx).is_none()
            || (self.focus.is_focused(window) && view_focus != self.focus)
        {
            view_focus.focus(window, cx);
        }
        let backdrop = shell::backdrop(cx);
        // The panels' sizes are kept at an interface scale of 100 %.
        let scale = shell::scale(cx);
        let model_browser =
            (!self.settings.model_tree_hidden).then(|| self.model_browser(cx).into_any_element());
        let diagram_area = self.diagram_area().into_any_element();
        let properties_area =
            (!self.settings.properties_hidden).then(|| self.properties_area(cx).into_any_element());
        let ribbon = self.ribbon(window, cx).map(IntoElement::into_any_element);
        let width_of = |hidden: bool, width: Pixels| if hidden { px(0.0) } else { width * scale };
        let (tree_width, properties_width) = panel_widths(
            width_of(self.settings.model_tree_hidden, self.tree_width),
            width_of(self.settings.properties_hidden, self.properties_width),
            window.viewport_size().width,
            scale,
        );
        // Below the title bar the ribbon, then model tree, diagram and properties side by side,
        // each a panel of its own on the backdrop. The zoom and what is running float over the
        // bottom of the diagram.
        let busy = self.busy_card(cx);
        // The canvas shows its grid and zoom also without a diagram.
        let pill = self.zoom_pill(self.canvas.read(cx).zoom(), cx);
        let bottom = v_flex()
            .absolute()
            .bottom_2()
            .left_0()
            .right_0()
            .items_center()
            .gap_2()
            .children(busy)
            .child(pill);
        let canvas_panel = shell::card(cx)
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(diagram_area)
            .child(bottom);
        // The model check's results, if open, below the canvas.
        let check =
            self.check_area(cx).map(|content| bottom_panel(content, self.check_height * scale, cx));
        let center = v_flex()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .gap(shell::GAP)
            .child(canvas_panel)
            .children(check);
        // The file page covers all of it but the title bar.
        let file_page = self
            .file_page
            .map(|page| div().absolute().inset_0().child(self.file_page_view(page, cx)));
        let body = v_flex()
            .relative()
            .flex_1()
            .min_h_0()
            .children(ribbon)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .gap(shell::GAP)
                    .p(shell::GAP)
                    .children(
                        model_browser
                            .map(|content| side_panel(content, tree_width, PanelResize::Tree, cx)),
                    )
                    .child(center)
                    .children(properties_area.map(|content| {
                        side_panel(content, properties_width, PanelResize::Properties, cx)
                    })),
            )
            .on_drag_move(cx.listener(move |this, e: &DragMoveEvent<PanelResize>, window, cx| {
                let x = e.event.position.x;
                let window_width = window.viewport_size().width;
                match e.drag(cx) {
                    PanelResize::Check => {
                        let y = e.event.position.y;
                        let window_height = window.viewport_size().height;
                        this.check_height = ((window_height - y - shell::GAP * 1.5) / scale)
                            .clamp(px(80.0), px(640.0));
                    }
                    PanelResize::Tree => {
                        this.tree_width =
                            ((x - shell::GAP * 1.5) / scale).clamp(px(160.0), px(520.0));
                    }
                    PanelResize::Properties => {
                        this.properties_width = ((window_width - x - shell::GAP * 1.5) / scale)
                            .clamp(px(180.0), px(560.0));
                    }
                }
                cx.notify();
            }))
            .children(file_page);
        let theme = cx.theme();
        let canvas = self.canvas.clone();
        let (c1, c2, c3, c4) = (canvas.clone(), canvas.clone(), canvas.clone(), canvas.clone());
        // Commands that each call one method of the view with their own argument.
        macro_rules! bind {
            ($element:expr, $($action:ty => $method:ident($arg:expr)),* $(,)?) => {
                $element$(.on_action(cx.listener(|this, _: &$action, _, cx| this.$method($arg, cx))))*
            };
        }
        v_flex()
            .id("main")
            .key_context("UmlCraft")
            .track_focus(&self.focus)
            .size_full()
            .bg(backdrop)
            .text_color(theme.foreground)
            .on_action(cx.listener(Self::new_project))
            .on_action(cx.listener(Self::open_project))
            .on_action(cx.listener(Self::new_structogram))
            .on_action(cx.listener(Self::import_structogram))
            .on_action(cx.listener(|_, _: &ImportSql, window, cx| {
                crate::sql::prompt(cx.entity().downgrade(), window, cx)
            }))
            .on_action(cx.listener(Self::import_astah))
            .on_action(cx.listener(Self::import_star_uml))
            .on_action(cx.listener(Self::import_mermaid))
            .on_action(cx.listener(Self::paste_mermaid))
            .on_action(cx.listener(Self::export_astah))
            .on_action(cx.listener(Self::export_sql))
            .on_action(cx.listener(Self::import_source))
            .on_action(cx.listener(Self::export_svg))
            .on_action(cx.listener(Self::export_lifelines))
            .on_action(cx.listener(Self::export_png))
            .on_action(cx.listener(Self::export_pdf))
            .on_action(cx.listener(Self::export_all_pdf))
            .on_action(cx.listener(Self::quick_open))
            .on_action(cx.listener(Self::check_model))
            .on_action(cx.listener(Self::command_palette))
            .on_action(cx.listener(Self::copy_image))
            .on_action(cx.listener(Self::open_recent))
            .on_action(cx.listener(Self::open_sample))
            .on_action(cx.listener(Self::save_project))
            .on_action(cx.listener(Self::save_project_as))
            .on_action(cx.listener(Self::quit))
            .on_action(cx.listener(Self::tree_command))
            .on_action(cx.listener(Self::delete_from_tree))
            .on_action(cx.listener(|this, _: &MoveMemberUp, window, cx| {
                this.move_member(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MoveMemberDown, window, cx| {
                this.move_member(true, window, cx);
            }))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::paste_as_reference))
            .on_action(cx.listener(Self::set_theme))
            .on_action(cx.listener(Self::choose_interface_scale))
            .on_action(cx.listener(Self::choose_language))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::open_about))
            .on_action(cx.listener(Self::select_tool))
            .on_action(cx.listener(Self::use_hand))
            .on_action(cx.listener(Self::toggle_model_tree))
            .on_action(cx.listener(Self::toggle_properties))
            .on_action(cx.listener(Self::new_diagram))
            .on_action(cx.listener(Self::select_ribbon_tab))
            .on_action(cx.listener(Self::open_file_page))
            // Escape closes the file page before the view shown sees it.
            .when(self.file_page.is_some(), |this| {
                this.capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                    if event.keystroke.key == "escape" {
                        this.close_file_page(cx);
                        cx.stop_propagation();
                    }
                }))
            })
            .on_action(
                cx.listener(|this, action: &ToggleRibbon, _, cx| this.toggle_ribbon(action, cx)),
            )
            .on_action(cx.listener(|this, _: &Undo, _, cx| {
                this.with_workspace(cx, |ws| {
                    ws.doc.undo();
                })
            }))
            .on_action(cx.listener(|this, _: &Redo, _, cx| {
                this.with_workspace(cx, |ws| {
                    ws.doc.redo();
                })
            }))
            .on_action(cx.listener(|this, _: &DeleteSelection, _, cx| {
                this.with_workspace(cx, Workspace::delete_selection)
            }))
            .on_action(cx.listener(|this, _: &RemoveFromDiagram, _, cx| {
                this.with_workspace(cx, Workspace::remove_selection_from_diagram)
            }))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| {
                this.with_workspace(cx, Workspace::select_all)
            }))
            .on_action(cx.listener(|this, _: &WrapInFragment, _, cx| {
                this.with_workspace(cx, Workspace::wrap_selection_in_fragment)
            }))
            .on_action(cx.listener(Self::insert_picture))
            .map(|element| {
                bind!(
                    element,
                    BringToFront => order(ZOrder::Front),
                    BringForward => order(ZOrder::Forward),
                    SendBackward => order(ZOrder::Backward),
                    SendToBack => order(ZOrder::Back),
                    AlignLeft => align(Alignment::Left),
                    AlignCenter => align(Alignment::HorizontalCenter),
                    AlignRight => align(Alignment::Right),
                    AlignTop => align(Alignment::Top),
                    AlignMiddle => align(Alignment::VerticalCenter),
                    AlignBottom => align(Alignment::Bottom),
                )
            })
            // Zoom commands from outside the view (the tree has the focus) go to what is shown.
            .on_action(move |_: &ZoomIn, _, cx| c1.update(cx, |c, cx| c.zoom_by(1.2, cx)))
            .on_action(move |_: &ZoomOut, _, cx| c2.update(cx, |c, cx| c.zoom_by(1.0 / 1.2, cx)))
            .on_action(move |_: &ResetZoom, _, cx| c3.update(cx, |c, cx| c.reset_zoom(cx)))
            .on_action(move |a: &SetLineShape, _, cx| {
                c4.update(cx, |c, cx| c.set_line_shape(a.shape, cx))
            })
            .on_action(cx.listener(|this, a: &Arrange, _, cx| {
                let direction = a.direction;
                this.with_workspace(cx, move |ws| ws.arrange(direction))
            }))
            .on_action(cx.listener(|this, _: &RouteLines, _, cx| {
                this.with_workspace(cx, Workspace::route_lines)
            }))
            .on_action(
                cx.listener(|this, _: &Tidy, _, cx| this.with_workspace(cx, Workspace::tidy)),
            )
            .on_action(cx.listener(|this, _: &ToggleMessageNumbers, _, cx| {
                this.with_workspace(cx, |ws| ws.toggle_numbering(false))
            }))
            .on_action(cx.listener(|this, _: &ToggleFlatNumbers, _, cx| {
                this.with_workspace(cx, |ws| ws.toggle_numbering(true))
            }))
            .on_action(cx.listener(|this, a: &crate::SetErNotation, _, cx| {
                let notation = a.notation;
                this.with_workspace(cx, move |ws| {
                    if let Some(diagram) = ws.active_diagram {
                        ws.set_er_notation(diagram, notation);
                    }
                })
            }))
            .on_action(cx.listener(|this, a: &crate::SetDfdNotation, _, cx| {
                let notation = a.notation;
                this.with_workspace(cx, move |ws| {
                    if let Some(diagram) = ws.active_diagram {
                        ws.set_dfd_notation(diagram, notation);
                    }
                })
            }))
            .on_action(move |_: &ZoomToFit, _, cx| canvas.update(cx, |c, cx| c.zoom_to_fit(cx)))
            .child(self.title_bar(window, cx))
            .children(self.update_question(cx))
            .child(body)
    }
}

/// Shows `note` as a toast at the bottom right. Deferred, so that it also works while the
/// window is being built and from inside observers.
fn toast(note: Notification, window: &mut Window, cx: &mut Context<MainView>) {
    let note = note.placement(Anchor::BottomRight);
    cx.defer_in(window, move |_, window, cx| window.push_notification(note, cx));
}

/// The side panel whose inner edge is being dragged.
#[derive(Clone, Copy)]
enum PanelResize {
    Tree,
    Properties,
    /// The model check's results below the canvas, by their top edge.
    Check,
}

impl Render for PanelResize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// How wide the grip at a side panel's inner edge catches the mouse.
const GRIP: Pixels = px(8.0);

/// A side panel of width `width` with a grip in the gap at its inner edge.
fn side_panel(content: AnyElement, width: Pixels, side: PanelResize, cx: &App) -> impl IntoElement {
    let grip = div()
        .id(match side {
            PanelResize::Tree => "tree-grip",
            PanelResize::Properties | PanelResize::Check => "properties-grip",
        })
        .absolute()
        .top_0()
        .bottom_0()
        .w(GRIP)
        .occlude()
        .cursor_col_resize()
        .on_drag(side, |side, _, _, cx| cx.new(|_| *side));
    // Centered on the gap, wider than it, so that it is easy to catch.
    let outside = -(shell::GAP + GRIP) / 2.0;
    let grip = match side {
        PanelResize::Tree => grip.right(outside),
        PanelResize::Properties | PanelResize::Check => grip.left(outside),
    };
    div()
        .relative()
        .flex_none()
        .w(width)
        .child(shell::panel_card(cx).size_full().overflow_hidden().child(content))
        .child(grip)
}

/// A panel of height `height` below the canvas with a grip in the gap at its top edge.
fn bottom_panel(content: AnyElement, height: Pixels, cx: &App) -> impl IntoElement {
    let grip = div()
        .id("check-grip")
        .absolute()
        .left_0()
        .right_0()
        .h(GRIP)
        .top(-(shell::GAP + GRIP) / 2.0)
        .occlude()
        .cursor_row_resize()
        .on_drag(PanelResize::Check, |side, _, _, cx| cx.new(|_| *side));
    div()
        .relative()
        .flex_none()
        .h(height)
        .child(shell::panel_card(cx).size_full().overflow_hidden().child(content))
        .child(grip)
}

#[cfg(test)]
mod tests {
    // No glob import: gpui_kit's `test` macro would shadow the built-in `#[test]`.
    use std::path::PathBuf;

    use gpui_kit::px;

    use super::{TitleBarFit, panel_widths, sanitize_file_name, with_project_extension};

    #[test]
    fn file_names_get_the_project_extension() {
        assert_eq!(with_project_extension("a/b.ucraft".into()), PathBuf::from("a/b.ucraft"));
        assert_eq!(with_project_extension("a/b".into()), PathBuf::from("a/b.ucraft"));
        assert_eq!(with_project_extension("a/v1.2".into()), PathBuf::from("a/v1.2.ucraft"));
        assert_eq!(sanitize_file_name("Order: System?"), "Order_ System_");
        assert_eq!(sanitize_file_name("  "), "project");
    }

    #[test]
    fn a_narrow_title_bar_drops_what_is_found_elsewhere() {
        let all = TitleBarFit::new(600.0);
        assert!(all.undo && all.panels && all.app && all.name && all.search_field);
        // Each step drops one thing more, undo and redo last.
        let count = |room: f32| {
            let f = TitleBarFit::new(room);
            [f.undo, f.panels, f.app, f.name, f.search_field].iter().filter(|&&b| b).count()
        };
        assert_eq!([90.0, 100.0, 200.0, 300.0, 400.0].map(count), [0, 1, 2, 3, 4]);
        assert!(TitleBarFit::new(100.0).undo);
        assert!(TitleBarFit::new(40.0).search && !TitleBarFit::new(20.0).search);
    }

    #[test]
    fn the_panels_leave_room_for_the_diagram() {
        assert_eq!(panel_widths(px(260.0), px(300.0), px(1280.0), 1.0), (px(260.0), px(300.0)));
        let (tree, properties) = panel_widths(px(520.0), px(600.0), px(800.0), 2.0);
        assert!(tree + properties < px(340.0) && tree < properties);
        // A hidden panel leaves its room to the other one.
        assert_eq!(panel_widths(px(0.0), px(450.0), px(800.0), 1.0), (px(0.0), px(450.0)));
    }
}
