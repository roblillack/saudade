use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

thread_local! {
    /// Last accepted directory per [`FileDialog::with_remembered_directory`] key.
    static LAST_DIRS: RefCell<HashMap<String, PathBuf>> = RefCell::new(HashMap::new());
}

use crate::event::{Event, EventCtx, Key, NamedKey};
use crate::geometry::{Rect, Size};
use crate::include_svg;
use crate::painter::Painter;
use crate::svg::SvgImage;
use crate::theme::Theme;
use crate::widget::{PopupRequest, Widget};
use crate::widgets::list::{List, ListItem};
use crate::widgets::modal::{Modal, ModalRequest};
use crate::widgets::{Button, Container, Dropdown, TextInput};

/// Row icons for the combined folder / file list, baked from SVG at compile
/// time — no SVG parser in the binary, crisp at any DPI. Shared with the
/// `filer` example, which bakes the same asset files.
const FOLDER_ICON: SvgImage = include_svg!("assets/icons/folder.svg");
const FILE_ICON: SvgImage = include_svg!("assets/icons/file.svg");
const UP_ICON: SvgImage = include_svg!("assets/icons/up.svg");

// ----------------------------------------------------------------------------
// Layout constants. The dialog is a fixed-size modal; everything inside is
// positioned relative to the client rect (see [`Geometry`]), so these are the
// only magic numbers.
// ----------------------------------------------------------------------------

/// Default client size of the dialog. Roomy enough for one tall list plus the
/// File name / File types rows and the OK / Cancel buttons beside them.
const DIALOG_W: i32 = 460;
const DIALOG_H: i32 = 300;
/// Outer padding inside the dialog client rect.
const PAD: i32 = 14;
/// Height of a one-line text row (the path along the top).
const LABEL_H: i32 = 16;
/// Height of the File name field and the File types dropdown.
const FIELD_H: i32 = 22;
/// Gap between the path / list and the rows above and below them.
const LIST_GAP: i32 = 6;
/// Push-button geometry for the OK / Cancel pair.
const BTN_W: i32 = 75;
const BTN_H: i32 = 26;
const BTN_GAP: i32 = 8;
/// Gap between the File name / File types fields and the button column.
const COL_GAP: i32 = 14;
/// Width reserved for the inline "File name:" / "File types:" labels.
const LABEL_COL_W: i32 = 78;

// Child indices within the `Container` (its add order below). Used to recognise
// "list focused" for the Enter-descends shortcut and to point the label
// mnemonics (Alt+N / Alt+T / Alt+L) at the right widget.
const IDX_NAME: usize = 0;
const IDX_LIST: usize = 1;
const IDX_TYPE: usize = 2;

// Section labels, with their `&` mnemonic markers. `Location` focuses the list,
// `name` the File name field, `types` the filter dropdown.
const LABEL_LOCATION: &str = "&Location:";
const LABEL_NAME: &str = "File &name:";
const LABEL_TYPES: &str = "File &types:";

/// A file-type choice shown in the dialog's "File types" dropdown.
///
/// A filter pairs a human label with one or more glob patterns (`*` and `?`
/// wildcards, matched case-insensitively). The file list shows only the names
/// matching the *selected* filter; switching the dropdown re-filters in place.
///
/// ```
/// use saudade::FileFilter;
///
/// let text = FileFilter::new("Text Files (*.txt)", ["*.txt"]);
/// let any = FileFilter::all_files(); // "All Files (*.*)", matches everything
/// ```
#[derive(Clone, Debug)]
pub struct FileFilter {
    label: String,
    patterns: Vec<String>,
}

impl FileFilter {
    /// A named filter matching any of `patterns` (glob syntax, case-insensitive).
    pub fn new<I, S>(label: impl Into<String>, patterns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            label: label.into(),
            patterns: patterns.into_iter().map(Into::into).collect(),
        }
    }

    /// The catch-all "All Files (\*.\*)" filter, which matches every name.
    pub fn all_files() -> Self {
        Self::new("All Files (*.*)", ["*"])
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    pub fn patterns(&self) -> &[String] {
        &self.patterns
    }

    /// True if any of this filter's patterns matches `name` (case-insensitively).
    pub fn matches(&self, name: &str) -> bool {
        self.patterns.iter().any(|p| glob_match(p, name))
    }
}

/// A modern, single-pane **Open / Save** file dialog.
///
/// Built on the general-purpose [`Modal`](crate::Modal), `FileDialog` presents
/// a file browser in its own top-level window: the current path along the top,
/// one combined list of folders (shown first) and files below it, a **File
/// name** field and a **File types** filter dropdown along the bottom, and
/// OK / Cancel to their right. That's the arrangement modern KDE / Windows
/// pickers use, rather than the Win 3.1 two-column "Directories" / "Drives"
/// layout — a single flat pane with no separate drive selector.
///
/// Each section label carries a keyboard accelerator that moves focus to its
/// control: **Alt+L** ("Location") to the list, **Alt+N** to the File name
/// field, **Alt+T** to the File types filter.
///
/// Most apps never own one as an overlay: build a `FileDialog` with the filters
/// and starting directory you want (or [`Clone`] a preset so it remembers the
/// last accepted directory across calls) and hand it to
/// [`EventCtx::show_open`](crate::EventCtx::show_open) /
/// [`EventCtx::show_save`](crate::EventCtx::show_save) — or
/// [`dialogs::show_open`](crate::dialogs::show_open) /
/// [`dialogs::show_save`](crate::dialogs::show_save) outside a handler — with a
/// callback that receives the chosen [`Path`] when the user confirms.
/// Cancelling (the Cancel button, Escape, or the window's close button) closes
/// the dialog without calling back.
///
/// ```no_run
/// use saudade::{Button, FileDialog, FileFilter};
///
/// let files = FileDialog::new().with_filters(vec![
///     FileFilter::new("Text Files (*.txt)", ["*.txt"]),
///     FileFilter::all_files(),
/// ]);
///
/// let open = Button::fit("Open…").on_click(move |_, cx| {
///     cx.show_open(files.clone(), |cx, path| {
///         // load `path` …
///         cx.request_paint();
///     });
/// });
/// ```
///
/// An app can still own one as an overlay (`Shared<FileDialog>` added with
/// [`Column::add_overlay`](crate::Column::add_overlay)) and open it directly
/// with [`show_open`](Self::show_open) or [`show_save`](Self::show_save).
///
/// Interaction:
///
/// * single-click a file to put its name in the **File name** field;
/// * double-click a file (or select it and press Enter / OK) to open it;
/// * double-click a folder — or `..` — to descend / ascend (with a folder
///   selected in the list, Enter navigates into it too);
/// * type a name and press Enter / OK to accept it; type a wildcard pattern
///   (e.g. `*.rs`) to re-filter the list; type a directory name to descend.
pub struct FileDialog {
    modal: Modal,
    /// Directory the next `show_*` opens at. Defaults to the process's current
    /// working directory; updated when a file is accepted so a reused dialog
    /// reopens where the user last accepted a file.
    directory: Rc<RefCell<PathBuf>>,
    /// One-shot explicit directory set via [`with_directory`](Self::with_directory)
    /// / [`set_directory`](Self::set_directory) *after*
    /// [`with_remembered_directory`](Self::with_remembered_directory), taking
    /// precedence over the remembered directory for this open/save call.
    directory_override: Option<PathBuf>,
    /// File-type filters for the dropdown. Defaults to a lone "All Files".
    filters: Vec<FileFilter>,
    /// Optional custom window title (defaults to `"Open"` / `"Save As"`).
    title: Option<String>,
    /// Optional key for persisting the last accepted directory across fresh
    /// `FileDialog` instances passed to `show_open` / `show_save`.
    remember_key: Option<String>,
    /// Optional extension appended automatically on Save when the chosen path
    /// has none (without a leading dot, e.g. `"deck"`).
    default_extension: Option<String>,
}

/// A cheaply cloneable preset for [`FileDialog`] — shares its filters, title,
/// and last accepted directory across calls to
/// [`EventCtx::show_open`](crate::EventCtx::show_open) and
/// [`EventCtx::show_save`](crate::EventCtx::show_save).
///
/// ```no_run
/// use saudade::{FileDialog, FileFilter};
///
/// let deck_files = FileDialog::new().with_filters(vec![
///     FileFilter::new("Text Files (*.txt)", ["*.txt"]),
///     FileFilter::all_files(),
/// ]);
/// let open_copy = deck_files.clone();
/// ```
impl Clone for FileDialog {
    fn clone(&self) -> Self {
        Self {
            modal: Modal::new(),
            directory: self.directory.clone(),
            directory_override: self.directory_override.clone(),
            filters: self.filters.clone(),
            title: self.title.clone(),
            remember_key: self.remember_key.clone(),
            default_extension: self.default_extension.clone(),
        }
    }
}

impl FileDialog {
    pub fn new() -> Self {
        Self {
            modal: Modal::new(),
            directory: Rc::new(RefCell::new(
                std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")),
            )),
            directory_override: None,
            filters: vec![FileFilter::all_files()],
            title: None,
            remember_key: None,
            default_extension: None,
        }
    }

    /// Automatically append `ext` (with or without a leading `.`) on Save when
    /// the user enters a filename without an extension. Ignored on Open.
    pub fn with_default_extension(mut self, ext: impl Into<String>) -> Self {
        let ext = ext.into();
        let trimmed = ext.trim_start_matches('.').to_string();
        self.default_extension = (!trimmed.is_empty()).then_some(trimmed);
        self
    }

    /// Set a custom title for the file dialog window, replacing the default
    /// `"Open"` or `"Save As"`.
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set (or replace) the window title after construction.
    pub fn set_title(&mut self, title: impl Into<String>) {
        self.title = Some(title.into());
    }

    /// Remember the directory of the last accepted file under `key`, so fresh
    /// `FileDialog` values created for [`EventCtx::show_open`](crate::EventCtx::show_open)
    /// / [`EventCtx::show_save`](crate::EventCtx::show_save) reopen where the
    /// user last was. A [`with_directory`](Self::with_directory) call *before*
    /// this acts as the fallback until a file has been accepted under `key`;
    /// calling [`with_directory`](Self::with_directory) or
    /// [`set_directory`](Self::set_directory) *after* this overrides the
    /// starting directory for that invocation while still updating `key` on
    /// accept.
    pub fn with_remembered_directory(mut self, key: impl Into<String>) -> Self {
        self.remember_key = Some(key.into());
        self.directory_override = None;
        self
    }

    /// Set the directory the dialog opens at.
    ///
    /// When called *before* [`with_remembered_directory`](Self::with_remembered_directory),
    /// acts as the fallback until a file has been accepted under that key;
    /// when called *after*, overrides the starting directory for this dialog
    /// without mutating a cloned preset's remembered directory on cancel.
    pub fn with_directory(mut self, dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        if self.remember_key.is_some() {
            self.directory_override = Some(dir);
        } else {
            *self.directory.borrow_mut() = dir;
        }
        self
    }

    /// Set the directory the next `show_*` opens at, after construction —
    /// handy for a shared dialog that should reopen near the current document.
    pub fn set_directory(&mut self, dir: impl Into<PathBuf>) {
        let dir = dir.into();
        if self.remember_key.is_some() {
            self.directory_override = Some(dir);
        } else {
            *self.directory.borrow_mut() = dir;
        }
    }

    fn start_directory(&self) -> PathBuf {
        if let Some(dir) = &self.directory_override {
            return dir.clone();
        }
        if let Some(key) = self.remember_key.as_deref()
            && let Some(saved) = LAST_DIRS.with_borrow(|m| m.get(key).cloned())
            && saved.is_dir()
        {
            return saved;
        }
        self.directory.borrow().clone()
    }

    /// Replace the file-type filters. The first becomes the initial selection;
    /// an empty list falls back to "All Files".
    pub fn with_filters(mut self, filters: Vec<FileFilter>) -> Self {
        self.filters = if filters.is_empty() {
            vec![FileFilter::all_files()]
        } else {
            filters
        };
        self
    }

    /// Open the dialog to pick a file. `on_open` runs with the chosen path when
    /// the user confirms (Open / double-click / Enter); Cancel or Escape close
    /// it without calling back. The focused **File name** field starts empty —
    /// the user picks a file from the list or types a name.
    pub fn show_open<F>(&mut self, on_open: F)
    where
        F: FnMut(&mut EventCtx, &Path) + 'static,
    {
        // No suggested name → the field opens empty and focused.
        let title = self.title.clone();
        self.show(title.as_deref().unwrap_or("Open"), None, Box::new(on_open));
    }

    /// Open the dialog to choose a save destination. `suggested_name` pre-fills
    /// the focused **File name** field (e.g. the current document's name), fully
    /// selected with the cursor at the end so it's ready to keep, edit, or
    /// replace by typing; `on_save` runs with the chosen path on confirm. The
    /// path need not exist yet.
    pub fn show_save<F>(&mut self, suggested_name: impl Into<String>, on_save: F)
    where
        F: FnMut(&mut EventCtx, &Path) + 'static,
    {
        let title = self.title.clone();
        self.show(
            title.as_deref().unwrap_or("Save As"),
            Some(suggested_name.into()),
            Box::new(on_save),
        );
    }

    fn show(&mut self, title: &str, suggested_name: Option<String>, on_accept: AcceptHandler) {
        let request = self.request(title, suggested_name, on_accept);
        self.directory_override = None;
        self.modal.open_request(request);
    }

    /// The dialog [`show_open`](Self::show_open) would open, for the stack of
    /// dialogs an app keeps — see [`show_open`](crate::dialogs::show_open).
    pub(crate) fn open_request(&self, on_open: AcceptHandler) -> ModalRequest {
        self.request(self.title.as_deref().unwrap_or("Open"), None, on_open)
    }

    /// The dialog [`show_save`](Self::show_save) would open, for the stack of
    /// dialogs an app keeps — see [`show_save`](crate::dialogs::show_save).
    pub(crate) fn save_request(
        &self,
        suggested_name: String,
        on_save: AcceptHandler,
    ) -> ModalRequest {
        self.request(
            self.title.as_deref().unwrap_or("Save As"),
            Some(suggested_name),
            on_save,
        )
    }

    fn request(
        &self,
        title: &str,
        suggested_name: Option<String>,
        on_accept: AcceptHandler,
    ) -> ModalRequest {
        let default_extension = suggested_name
            .as_ref()
            .and_then(|_| self.default_extension.clone());
        let body = FileDialogBody::new(
            self.start_directory(),
            self.directory.clone(),
            self.remember_key.clone(),
            default_extension,
            self.filters.clone(),
            suggested_name,
            on_accept,
        );
        ModalRequest {
            size: Some(Size::new(DIALOG_W, DIALOG_H)),
            ..ModalRequest::new(title.to_string(), Box::new(body))
        }
    }

    /// Close the dialog programmatically (no callback runs).
    pub fn dismiss(&mut self) {
        self.modal.dismiss();
    }

    pub fn is_open(&self) -> bool {
        self.modal.is_open()
    }
}

impl Default for FileDialog {
    fn default() -> Self {
        Self::new()
    }
}

// `FileDialog` is a `Modal` with a fixed body, so the `Widget` surface just
// delegates through — the same shape as `Dialog`.
impl Widget for FileDialog {
    fn bounds(&self) -> Rect {
        self.modal.bounds()
    }
    fn layout(&mut self, bounds: Rect) {
        self.modal.layout(bounds);
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        self.modal.paint(painter, theme);
    }
    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.modal.paint_overlay(painter, theme);
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.modal.event(event, ctx);
    }
    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.modal);
    }
    fn captures_pointer(&self) -> bool {
        self.modal.captures_pointer()
    }
    fn accepts_accelerators(&self) -> bool {
        self.modal.accepts_accelerators()
    }
    fn popup_request(&self) -> Option<PopupRequest> {
        self.modal.popup_request()
    }
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.modal.collect_popups(out);
    }
    fn wants_ticks(&self) -> bool {
        self.modal.wants_ticks()
    }
}

// ----------------------------------------------------------------------------
// FileDialogBody — the modal content. Hosts the interactive widgets in a
// `Container` (which gives us focus cycling, Tab, pointer capture, and the
// default-button Enter accelerator for free) and owns the navigation state.
//
// The widgets the body needs to read or mutate after dispatch — the list, the
// name field, the filter dropdown — are held behind `Rc<RefCell<…>>`, with a
// `Shared` clone living in the `Container`. Buttons and dropdown changes report
// back through the small `Signals` cells; the body drains them once `Container`
// dispatch returns, where it can borrow everything without contention.
// ----------------------------------------------------------------------------

type AcceptHandler = Box<dyn FnMut(&mut EventCtx, &Path)>;

/// One-shot flags set by callbacks during `Container` dispatch and drained by
/// the body afterwards. Keeping the work out of the callbacks avoids
/// re-borrowing a widget that's mid-`event`.
#[derive(Default)]
struct Signals {
    /// OK pressed (button click, or Enter via the default-button accelerator).
    accept: Cell<bool>,
    /// "File types" filter changed to this index.
    filter: Cell<Option<usize>>,
}

/// One row in the combined list: its display name and whether it is a directory
/// (true for real subdirectories and the `..` parent entry).
struct Entry {
    name: String,
    is_dir: bool,
}

struct FileDialogBody {
    rect: Rect,
    container: Container,
    name: Rc<RefCell<TextInput>>,
    list: Rc<RefCell<List>>,
    signals: Rc<Signals>,
    on_accept: AcceptHandler,

    // Navigation state.
    dir: PathBuf,
    saved_directory: Rc<RefCell<PathBuf>>,
    remember_key: Option<String>,
    default_extension: Option<String>,
    filters: Vec<FileFilter>,
    /// Patterns the file list is currently filtered by — the selected filter's,
    /// or a one-off wildcard the user typed into the File name field.
    active_patterns: Vec<String>,
    /// True for `show_save` (a suggested name was supplied). In Save mode the
    /// typed filename is carried across folder navigation; in Open mode the
    /// field follows the current folder's selection and clears as you move.
    save_mode: bool,
    /// Entries parallel to the list rows, so an activation or selection change
    /// can tell a folder from a file.
    entries: Vec<Entry>,
    /// List selection at the previous dispatch, so a genuine change can be
    /// reflected into the File name field without clobbering typed text.
    last_sel: Option<usize>,
}

impl FileDialogBody {
    fn new(
        dir: PathBuf,
        saved_directory: Rc<RefCell<PathBuf>>,
        remember_key: Option<String>,
        default_extension: Option<String>,
        filters: Vec<FileFilter>,
        suggested_name: Option<String>,
        on_accept: AcceptHandler,
    ) -> Self {
        let geo = Geometry::compute(Rect::new(0, 0, DIALOG_W, DIALOG_H));
        let signals = Rc::new(Signals::default());

        // The interactive widgets, authored at (0,0)-relative positions; the
        // hosting `Container` shifts them to the dialog's centered origin on
        // layout (the same trick `ConfirmBody` uses).
        let name = Rc::new(RefCell::new(
            TextInput::new(geo.name_field).with_font_size(13.0),
        ));
        let list = Rc::new(RefCell::new(List::new(geo.list)));

        let type_dd = Rc::new(RefCell::new(
            Dropdown::new(geo.type_dd).with_items(filters.iter().map(FileFilter::label)),
        ));
        type_dd.borrow_mut().set_on_change({
            let signals = signals.clone();
            move |_, _cx, idx| signals.filter.set(Some(idx))
        });

        // OK is the default action, so Enter from any field accepts. Cancel
        // just asks the modal to close.
        let ok = Button::new(geo.ok, "OK").with_default(true).on_click({
            let signals = signals.clone();
            move |_, _cx| signals.accept.set(true)
        });
        let cancel = Button::new(geo.cancel, "Cancel").on_click(|_, cx| cx.request_dismiss());

        // Add order == Tab order: name field, list, filter, OK, Cancel. Must
        // match the IDX_LIST constant above.
        let container = Container::new(DIALOG_W, DIALOG_H)
            .add(name.clone())
            .add(list.clone())
            .add(type_dd.clone())
            .add(ok)
            .add(cancel);

        let active_patterns = filters[0].patterns().to_vec();
        let mut body = Self {
            rect: Rect::new(0, 0, 0, 0),
            container,
            name,
            list,
            signals,
            on_accept,
            dir,
            saved_directory,
            remember_key,
            default_extension,
            filters,
            active_patterns,
            save_mode: suggested_name.is_some(),
            entries: Vec::new(),
            last_sel: None,
        };

        // Seed the list, then the File name field. Open starts empty (the user
        // picks or types a name); Save starts on the suggested name, fully
        // selected with the cursor at the end so typing replaces it or the end
        // can be edited straight away.
        body.reload_list();
        if let Some(suggested) = suggested_name {
            let mut name = body.name.borrow_mut();
            name.set_text(&suggested);
            name.select_all();
        }
        body
    }

    /// Re-read the current directory and repopulate the combined list: `..`
    /// (when there's a parent), then the subfolders, then the files matching
    /// the active filter.
    fn reload_list(&mut self) {
        let mut items = Vec::new();
        let mut entries = Vec::new();
        if self.dir.parent().is_some() {
            items.push(ListItem::new("..").with_svg_glyph(UP_ICON));
            entries.push(Entry {
                name: "..".to_string(),
                is_dir: true,
            });
        }
        for name in read_dir_names(&self.dir, true) {
            items.push(ListItem::new(name.clone()).with_svg_icon(FOLDER_ICON));
            entries.push(Entry { name, is_dir: true });
        }
        for name in read_dir_names(&self.dir, false) {
            if self.matches_active(&name) {
                items.push(ListItem::new(name.clone()).with_svg_icon(FILE_ICON));
                entries.push(Entry {
                    name,
                    is_dir: false,
                });
            }
        }
        self.entries = entries;
        let mut list = self.list.borrow_mut();
        list.set_items(items);
        // Leave the list unselected; the File name field is only filled once the
        // user actually picks (or types) something.
        list.set_selected(None);
        self.last_sel = None;
    }

    fn matches_active(&self, name: &str) -> bool {
        self.active_patterns.iter().any(|p| glob_match(p, name))
    }

    /// Switch to a new directory and refresh everything that depends on it.
    fn set_dir(&mut self, dir: PathBuf) {
        self.dir = dir;
        self.reload_list();
        // In Open mode the field tracks the current folder's selection, so a
        // stale name carried over from the previous folder is cleared. In Save
        // mode the chosen filename rides along as the user navigates to the
        // target folder.
        if !self.save_mode {
            self.name.borrow_mut().set_text("");
        }
    }

    /// Act on list row `idx`: ascend via `..`, descend into a folder, or open a
    /// file. The single place a double-click / Enter on a row funnels through.
    fn navigate_entry(&mut self, idx: usize, ctx: &mut EventCtx) {
        let Some(entry) = self.entries.get(idx) else {
            return;
        };
        let name = entry.name.clone();
        let is_dir = entry.is_dir;

        if name == ".." {
            if let Some(parent) = self.dir.parent().map(Path::to_path_buf) {
                self.set_dir(parent);
                ctx.request_paint();
            }
            return;
        }

        let target = self.dir.join(&name);
        if is_dir && target.is_dir() {
            self.set_dir(target);
            ctx.request_paint();
        } else {
            // A file row → put its name in the field and accept it.
            self.name.borrow_mut().set_text(&name);
            self.accept(ctx);
        }
    }

    /// Act on the File name field: descend into a directory, re-filter on a
    /// wildcard, or accept a concrete path. The single place OK / Enter /
    /// double-click all funnel through.
    fn accept(&mut self, ctx: &mut EventCtx) {
        let raw = self.name.borrow().text().trim().to_string();
        if raw.is_empty() {
            return;
        }

        // A wildcard pattern re-filters the list rather than opening anything.
        if is_pattern(&raw) {
            self.active_patterns = vec![raw];
            self.reload_list();
            ctx.request_paint();
            return;
        }

        let mut candidate = {
            let p = Path::new(&raw);
            if p.is_absolute() {
                p.to_path_buf()
            } else {
                self.dir.join(p)
            }
        };

        // A directory name descends into it instead of being "opened".
        if candidate.is_dir() {
            self.set_dir(candidate);
            ctx.request_paint();
            return;
        }

        if let Some(ext) = self.default_extension.as_deref()
            && candidate.extension().is_none()
        {
            candidate.set_extension(ext);
        }

        let accepted_dir = candidate
            .parent()
            .filter(|p| p.is_dir())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| self.dir.clone());
        *self.saved_directory.borrow_mut() = accepted_dir.clone();
        if let Some(key) = self.remember_key.as_deref() {
            LAST_DIRS.with_borrow_mut(|m| {
                m.insert(key.to_string(), accepted_dir);
            });
        }
        (self.on_accept)(ctx, &candidate);
        ctx.request_dismiss();
    }

    /// Drain the post-dispatch signals and list activations. Returns once any
    /// of them closes the dialog so we don't keep acting on a torn-down body.
    fn process(&mut self, ctx: &mut EventCtx) {
        if let Some(idx) = self.signals.filter.take()
            && let Some(filter) = self.filters.get(idx)
        {
            // Switching the File types filter only re-filters the list; the
            // File name field is left as the user left it.
            self.active_patterns = filter.patterns().to_vec();
            self.reload_list();
            ctx.request_paint();
        }

        // Bind the activation to a local first so the `RefMut` is dropped before
        // the `&mut self` navigation call borrows the body.
        let activated = self.list.borrow_mut().take_activated();
        if let Some(idx) = activated {
            self.navigate_entry(idx, ctx);
            if ctx.is_dismiss_requested() {
                return;
            }
        }

        // Reflect a fresh single-click *file* selection into the name field;
        // folder selections leave the typed name alone.
        let sel = self.list.borrow().selected_index();
        if sel != self.last_sel {
            self.last_sel = sel;
            let label = sel.and_then(|idx| {
                self.entries
                    .get(idx)
                    .filter(|e| !e.is_dir)
                    .map(|e| e.name.clone())
            });
            if let Some(label) = label {
                self.name.borrow_mut().set_text(&label);
                ctx.request_paint();
            }
        }

        if self.signals.accept.take() {
            self.accept(ctx);
        }
    }
}

impl Widget for FileDialogBody {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn layout(&mut self, bounds: Rect) {
        self.rect = bounds;
        self.container.layout(bounds);
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        let geo = Geometry::compute(self.rect);
        // No interior fill — the dialog rides on the modal's plain background,
        // the way modern (KDE / Windows) pickers present a flat pane. The
        // sunken white fields read against it on their own.

        let th = painter.measure_text("Ag", theme.font_size).h;

        // "Location:" label, then the current directory beside it (indented to
        // line up with the File name / File types fields below), clipped to its
        // column.
        let loc_y = geo.path_text.y + (geo.path_text.h - th) / 2;
        draw_label(painter, geo.label_x, loc_y, LABEL_LOCATION, theme);
        let saved = painter.push_clip(geo.path_text);
        painter.text(
            geo.path_text.x,
            loc_y,
            &self.dir.display().to_string(),
            theme.font_size,
            theme.text,
        );
        painter.restore_clip(saved);

        // Inline field labels, vertically centered against their fields.
        let name_ly = geo.name_field.y + (geo.name_field.h - th) / 2;
        let type_ly = geo.type_dd.y + (geo.type_dd.h - th) / 2;
        draw_label(painter, geo.label_x, name_ly, LABEL_NAME, theme);
        draw_label(painter, geo.label_x, type_ly, LABEL_TYPES, theme);

        self.container.paint(painter, theme);
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.container.paint_overlay(painter, theme);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        // Label mnemonics: Alt+L focuses the list, Alt+N the File name field,
        // Alt+T the File types filter. Like the menu bar, they just move
        // focus — the CUA way of reaching a labelled control from the keyboard.
        if let Some(ch) = mnemonic_key(event) {
            let target = match ch {
                'l' => Some(IDX_LIST),
                'n' => Some(IDX_NAME),
                't' => Some(IDX_TYPE),
                _ => None,
            };
            if let Some(idx) = target {
                self.container.focus_child(idx);
                ctx.request_paint();
                return;
            }
        }

        // With the list focused and a folder selected, Enter descends into it.
        // The default OK button would otherwise swallow Enter via the
        // accelerator pass, so intercept it first. A selected file falls
        // through to OK, which accepts the name now sitting in the field.
        if let Event::KeyDown {
            key: Key::Named(NamedKey::Enter),
            ..
        } = event
            && self.container.focused_index() == Some(IDX_LIST)
        {
            let folder = self
                .list
                .borrow()
                .selected_index()
                .filter(|&i| self.entries.get(i).is_some_and(|e| e.is_dir));
            if let Some(idx) = folder {
                self.navigate_entry(idx, ctx);
                return;
            }
        }

        self.container.event(event, ctx);
        if ctx.is_dismiss_requested() {
            return;
        }
        self.process(ctx);
    }

    fn on_cancel(&mut self, _ctx: &mut EventCtx) {
        // Nothing to revert — cancelling just closes the dialog.
    }

    /// The directory shown above the list changes only in the body's own
    /// events, which repaint it.
    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.container);
    }

    fn focusable(&self) -> bool {
        self.container.focusable()
    }

    fn focus_first(&mut self) -> bool {
        self.container.focus_first()
    }

    fn focus_last(&mut self) -> bool {
        self.container.focus_last()
    }

    fn focus_next(&mut self, dir: i32, ctx: &mut EventCtx) -> bool {
        self.container.focus_next(dir, ctx)
    }

    fn focus_count(&self) -> usize {
        self.container.focus_count()
    }

    fn captures_pointer(&self) -> bool {
        self.container.captures_pointer()
    }

    fn popup_request(&self) -> Option<PopupRequest> {
        self.container.popup_request()
    }

    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.container.collect_popups(out);
    }

    fn wants_ticks(&self) -> bool {
        self.container.wants_ticks()
    }
}

// ----------------------------------------------------------------------------
// Geometry — every rect inside the dialog, derived from the client rect so the
// modal's centered origin (and any future resize) just works. Child widgets are
// built against `Rect::new(0, 0, W, H)`; the path and labels are painted against
// `self.rect`. The container shifts the children to match.
// ----------------------------------------------------------------------------

struct Geometry {
    path_text: Rect,
    list: Rect,
    /// Left edge for both inline labels ("File name:" / "Filter:").
    label_x: i32,
    name_field: Rect,
    type_dd: Rect,
    ok: Rect,
    cancel: Rect,
}

impl Geometry {
    fn compute(base: Rect) -> Self {
        let left = base.x + PAD;
        let right = base.right() - PAD;
        let top = base.y + PAD;
        let bottom = base.bottom() - PAD;
        let content_w = (right - left).max(0);

        // Two buttons on the right, aligned with the two bottom field rows.
        let btn_x = right - BTN_W;
        let filter_row = bottom - BTN_H;
        let name_row = filter_row - BTN_GAP - BTN_H;
        let ok = Rect::new(btn_x, name_row, BTN_W, BTN_H);
        let cancel = Rect::new(btn_x, filter_row, BTN_W, BTN_H);

        // Fields fill the space between the inline label gutter and the button
        // column, vertically centered in their (taller) button-height rows.
        let fields_right = btn_x - COL_GAP;
        let field_x = left + LABEL_COL_W;
        let field_w = (fields_right - field_x).max(0);
        let field_dy = (BTN_H - FIELD_H) / 2;
        let name_field = Rect::new(field_x, name_row + field_dy, field_w, FIELD_H);
        let type_dd = Rect::new(field_x, filter_row + field_dy, field_w, FIELD_H);

        // Path along the top — indented past the "Location:" label so it lines
        // up with the fields below — then the (full-width) list filling
        // everything between it and the bottom field rows.
        let path_text = Rect::new(field_x, top, (right - field_x).max(0), LABEL_H);
        let list_top = top + LABEL_H + LIST_GAP;
        let list_h = (name_row - LIST_GAP - list_top).max(0);
        let list = Rect::new(left, list_top, content_w, list_h);

        Self {
            path_text,
            list,
            label_x: left,
            name_field,
            type_dd,
            ok,
            cancel,
        }
    }
}

// ----------------------------------------------------------------------------
// Label mnemonics. The dialog's section labels carry a Win 3.1 `&X` mnemonic
// marker; we draw the marked glyph underlined and match Alt+X back to the
// labelled control. (The menu bar has its own copy of this for its own labels.)
// ----------------------------------------------------------------------------

/// If `event` is an Alt+letter mnemonic keystroke, the lowercase letter. Some
/// platforms route it as `KeyDown(Char)`, others as a bare `Char`; accept both,
/// and exclude AltGr so composed characters still reach the text fields.
fn mnemonic_key(event: &Event) -> Option<char> {
    match event {
        Event::KeyDown {
            key: Key::Char(ch),
            modifiers,
        }
        | Event::Char { ch, modifiers }
            if modifiers.mnemonic_alt() =>
        {
            Some(ch.to_ascii_lowercase())
        }
        _ => None,
    }
}

/// Draw a `&X`-marked label at `(x, y)` with the `&` stripped and the marked
/// glyph underlined, so the dialog's accelerators are discoverable.
fn draw_label(painter: &mut Painter, x: i32, y: i32, raw: &str, theme: &Theme) {
    let mut display = String::with_capacity(raw.len());
    let mut mnemonic_index = None;
    let mut chars = raw.chars().peekable();
    let mut idx = 0;
    while let Some(c) = chars.next() {
        if c == '&' {
            if chars.peek() == Some(&'&') {
                chars.next();
                display.push('&');
                idx += 1;
            } else if chars.peek().is_some() {
                mnemonic_index = Some(idx);
            }
        } else {
            display.push(c);
            idx += 1;
        }
    }

    painter.text(x, y, &display, theme.font_size, theme.text);
    if let Some(i) = mnemonic_index {
        let prefix: String = display.chars().take(i).collect();
        let glyph: String = display.chars().skip(i).take(1).collect();
        if glyph.is_empty() {
            return;
        }
        let prefix_w = painter.measure_text(&prefix, theme.font_size).w;
        let glyph_w = painter.measure_text(&glyph, theme.font_size).w;
        // One logical pixel below the baseline so it clears the glyph.
        let underline_y = y + theme.font_size as i32 + 1;
        painter.fill_rect(Rect::new(x + prefix_w, underline_y, glyph_w, 1), theme.text);
    }
}

// ----------------------------------------------------------------------------
// Filesystem helpers.
// ----------------------------------------------------------------------------

/// Sorted (case-insensitive) names of either the subdirectories (`dirs == true`)
/// or the regular files (`dirs == false`) directly inside `path`. Symlinks are
/// resolved so a link to a directory is listed as one.
fn read_dir_names(path: &Path, dirs: bool) -> Vec<String> {
    let Ok(read) = std::fs::read_dir(path) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .flatten()
        .filter(|e| e.path().is_dir() == dirs)
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// Whether `name` reads as a wildcard pattern rather than a literal name.
fn is_pattern(name: &str) -> bool {
    name.contains('*') || name.contains('?')
}

/// Case-insensitive glob match supporting `*` (any run) and `?` (one char).
/// `*` and `*.*` both behave as match-all for the common "all files" case.
fn glob_match(pattern: &str, name: &str) -> bool {
    if pattern == "*" || pattern == "*.*" {
        return true;
    }
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    let s: Vec<char> = name.to_lowercase().chars().collect();

    let (mut pi, mut si) = (0usize, 0usize);
    // Position to backtrack to on a `*` mismatch, and how far the star has
    // consumed so far.
    let mut star: Option<usize> = None;
    let mut star_si = 0usize;

    while si < s.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == s[si]) {
            pi += 1;
            si += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            star_si = si;
            pi += 1;
        } else if let Some(sp) = star {
            // Let the last `*` swallow one more character and retry.
            pi = sp + 1;
            star_si += 1;
            si = star_si;
        } else {
            return false;
        }
    }
    // Trailing `*`s match the empty remainder.
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Event, Key, Modifiers, MouseButton, NamedKey};
    use crate::geometry::Point;
    use crate::mock::MockBackend;
    use std::sync::atomic::{AtomicU32, Ordering};

    // -------------------------------------------------------------- glob / filter

    #[test]
    fn glob_matches_simple_extension() {
        assert!(glob_match("*.txt", "notes.txt"));
        assert!(glob_match("*.txt", "NOTES.TXT")); // case-insensitive
        assert!(!glob_match("*.txt", "image.png"));
    }

    #[test]
    fn glob_star_and_question() {
        assert!(glob_match("*", "anything"));
        assert!(glob_match("*.*", "x")); // all-files alias matches dotless names
        assert!(glob_match("a?c", "abc"));
        assert!(!glob_match("a?c", "ac"));
        assert!(glob_match("read*e", "readme"));
        assert!(glob_match("*.rs", "lib.rs"));
        assert!(!glob_match("*.rs", "lib.rs.bak"));
    }

    #[test]
    fn filter_matches_any_pattern() {
        let f = FileFilter::new("Images", ["*.png", "*.jpg"]);
        assert!(f.matches("photo.jpg"));
        assert!(f.matches("photo.PNG"));
        assert!(!f.matches("photo.gif"));
    }

    #[test]
    fn all_files_filter_matches_everything() {
        let f = FileFilter::all_files();
        assert!(f.matches("README"));
        assert!(f.matches("a.tar.gz"));
    }

    #[test]
    fn is_pattern_detects_wildcards() {
        assert!(is_pattern("*.txt"));
        assert!(is_pattern("file?.dat"));
        assert!(!is_pattern("notes.txt"));
    }

    // -------------------------------------------------------------- behaviour

    /// A throwaway directory under the system temp dir, unique per test.
    fn unique_temp() -> PathBuf {
        static N: AtomicU32 = AtomicU32::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("saudade_fd_{}_{}", std::process::id(), n));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    fn key(named: NamedKey, down: bool) -> Event {
        let key = Key::Named(named);
        let modifiers = Default::default();
        if down {
            Event::KeyDown { key, modifiers }
        } else {
            Event::KeyUp { key, modifiers }
        }
    }

    /// An Alt+`letter` mnemonic keystroke.
    fn alt(letter: char) -> Event {
        Event::KeyDown {
            key: Key::Char(letter),
            modifiers: Modifiers {
                alt: true,
                ..Default::default()
            },
        }
    }

    /// Type `s` into the focused widget, one `Char` event per character.
    fn type_text(backend: &MockBackend, dlg: &mut dyn Widget, s: &str) {
        for ch in s.chars() {
            backend.dispatch(
                dlg,
                &Event::Char {
                    ch,
                    modifiers: Default::default(),
                },
            );
        }
    }

    fn click(backend: &MockBackend, dlg: &mut FileDialog, x: i32, y: i32) {
        let pos = Point::new(x, y);
        backend.dispatch(
            dlg,
            &Event::PointerDown {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        );
        backend.dispatch(
            dlg,
            &Event::PointerUp {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        );
    }

    /// The centered dialog fills the whole backend, so its geometry is computed
    /// against the origin — these are the logical coordinates events use.
    fn geo() -> Geometry {
        Geometry::compute(Rect::new(0, 0, DIALOG_W, DIALOG_H))
    }

    /// Center y of list row `row` for a list at `list_rect`.
    fn row_y(list_rect: Rect, row: i32) -> i32 {
        // Mirrors `List`: rows start at rect.y + TEXT_PAD_Y (2), each 18 tall.
        list_rect.y + 2 + row * 18 + 9
    }

    #[test]
    fn open_then_dismiss_toggles_state() {
        let dir = unique_temp();
        let mut dlg = FileDialog::new().with_directory(&dir);
        assert!(!dlg.is_open());
        dlg.show_open(|_, _| {});
        assert!(dlg.is_open());
        dlg.dismiss();
        assert!(!dlg.is_open());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_populated_dialog_without_panicking() {
        let dir = unique_temp();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();
        let mut dlg = FileDialog::new().with_directory(&dir);
        dlg.show_save("draft.txt", |_, _| {});

        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        let snap = backend.render(&mut dlg);
        assert_eq!(snap.width(), DIALOG_W);
        assert_eq!(snap.height(), DIALOG_H);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn selecting_a_file_and_pressing_enter_accepts_its_path() {
        let dir = unique_temp();
        std::fs::write(dir.join("hello.txt"), b"hi").unwrap();
        std::fs::write(dir.join("image.png"), b"nope").unwrap();
        std::fs::create_dir(dir.join("sub")).unwrap();

        let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let mut dlg = FileDialog::new().with_directory(&dir).with_filters(vec![
            FileFilter::new("Text Files (*.txt)", ["*.txt"]),
            FileFilter::all_files(),
        ]);
        {
            let chosen = chosen.clone();
            dlg.show_open(move |_cx, path| *chosen.borrow_mut() = Some(path.to_path_buf()));
        }

        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        backend.render(&mut dlg); // lays the dialog out, centered at the origin

        // The *.txt filter leaves the combined list as `..`, the `sub` folder,
        // then `hello.txt` (image.png is filtered out). Click the file to load
        // the name field, then Enter fires the default OK button.
        let g = geo();
        click(&backend, &mut dlg, g.list.x + 24, row_y(g.list, 2));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, false));

        assert_eq!(
            chosen.borrow().as_deref(),
            Some(dir.join("hello.txt").as_path()),
            "accepting yields the selected file's full path"
        );
        assert!(!dlg.is_open(), "accepting closes the dialog");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn double_clicking_a_directory_descends_into_it() {
        let dir = unique_temp();
        let sub = dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("deep.txt"), b"deep").unwrap();

        let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let mut dlg = FileDialog::new()
            .with_directory(&dir)
            .with_filters(vec![FileFilter::new("Text Files (*.txt)", ["*.txt"])]);
        {
            let chosen = chosen.clone();
            dlg.show_open(move |_cx, path| *chosen.borrow_mut() = Some(path.to_path_buf()));
        }

        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        backend.render(&mut dlg);

        // Combined list: row 0 is "..", row 1 is the "sub" folder (no *.txt
        // files sit in `dir`). Two quick presses on "sub" register as a
        // double-click and descend into it.
        let g = geo();
        let (dx, dy) = (g.list.x + 24, row_y(g.list, 1));
        let down = Event::PointerDown {
            pos: Point::new(dx, dy),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
        };
        backend.dispatch(&mut dlg, &down);
        backend.dispatch(&mut dlg, &down);

        // Now inside `sub`: row 0 is "..", row 1 is deep.txt — select it and
        // accept.
        let g = geo();
        click(&backend, &mut dlg, g.list.x + 24, row_y(g.list, 1));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, false));

        assert_eq!(
            chosen.borrow().as_deref(),
            Some(sub.join("deep.txt").as_path()),
            "navigation followed by accept yields a path inside the subdirectory"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn alt_l_focuses_the_list_so_enter_descends() {
        let dir = unique_temp();
        let sub = dir.join("sub");
        std::fs::create_dir(&sub).unwrap();
        std::fs::write(sub.join("deep.txt"), b"deep").unwrap();

        let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let mut dlg = FileDialog::new()
            .with_directory(&dir)
            .with_filters(vec![FileFilter::new("Text Files (*.txt)", ["*.txt"])]);
        {
            let chosen = chosen.clone();
            dlg.show_open(move |_cx, path| *chosen.borrow_mut() = Some(path.to_path_buf()));
        }
        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        backend.render(&mut dlg);

        // The dialog opens with the File name field focused. Alt+L moves focus
        // to the list; only then does Enter-on-a-folder descend (it's the
        // "list focused" shortcut) rather than firing OK. Select the "sub"
        // folder (the first Down moves off the empty selection onto row 1) and
        // descend with Enter.
        backend.dispatch(&mut dlg, &alt('l'));
        backend.dispatch(&mut dlg, &key(NamedKey::Down, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, false));

        // Inside `sub`: select deep.txt (row 1) and accept it.
        backend.dispatch(&mut dlg, &key(NamedKey::Down, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, false));

        assert_eq!(
            chosen.borrow().as_deref(),
            Some(sub.join("deep.txt").as_path()),
            "Alt+L focused the list, so keyboard navigation descended and accepted"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_wheel_scrolls_the_file_list() {
        let dir = unique_temp();
        for i in 0..40 {
            std::fs::write(dir.join(format!("f{i:02}.txt")), b"x").unwrap();
        }

        let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let mut dlg = FileDialog::new().with_directory(&dir);
        {
            let chosen = chosen.clone();
            dlg.show_open(move |_cx, path| *chosen.borrow_mut() = Some(path.to_path_buf()));
        }
        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        backend.render(&mut dlg);

        // Combined list: "..", then f00.txt … f39.txt — far more than fit. One
        // detent down over the list scrolls it three rows, so the top visible
        // row is now f02.txt; clicking it and accepting proves the view moved.
        let g = geo();
        backend.dispatch(
            &mut dlg,
            &Event::Scroll {
                pos: Point::new(g.list.x + 24, row_y(g.list, 1)),
                delta_x: 0.0,
                delta_y: crate::event::WHEEL_LINES_PER_DETENT,
            },
        );
        click(&backend, &mut dlg, g.list.x + 24, row_y(g.list, 0));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, false));

        assert_eq!(
            chosen.borrow().as_deref(),
            Some(dir.join("f02.txt").as_path()),
            "the wheel scrolled the list three rows down"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn typing_a_wildcard_refilters_without_accepting() {
        let dir = unique_temp();
        std::fs::write(dir.join("hello.txt"), b"hi").unwrap();
        std::fs::write(dir.join("lib.rs"), b"//").unwrap();

        let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let mut dlg = FileDialog::new().with_directory(&dir);
        {
            let chosen = chosen.clone();
            dlg.show_open(move |_cx, path| *chosen.borrow_mut() = Some(path.to_path_buf()));
        }
        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        backend.render(&mut dlg);

        // The File name field opens empty and focused. Type a wildcard, then
        // Enter re-filters the list rather than accepting, so the dialog stays
        // open and nothing is chosen.
        type_text(&backend, &mut dlg, "*.rs");
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, false));

        assert!(
            chosen.borrow().is_none(),
            "a wildcard pattern is not accepted"
        );
        assert!(dlg.is_open(), "the dialog stays open after re-filtering");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn open_starts_empty_and_save_starts_selected() {
        let dir = unique_temp();
        std::fs::write(dir.join("hello.txt"), b"hi").unwrap();

        // Open: the File name field is empty, so OK / Enter with nothing picked
        // does nothing — the dialog stays open and no path is chosen.
        let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let mut dlg = FileDialog::new().with_directory(&dir);
        {
            let chosen = chosen.clone();
            dlg.show_open(move |_cx, path| *chosen.borrow_mut() = Some(path.to_path_buf()));
        }
        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        backend.render(&mut dlg);
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, false));
        assert!(
            chosen.borrow().is_none(),
            "an empty Open field accepts nothing"
        );
        assert!(dlg.is_open(), "Open stays open with an empty field");

        // Save: the field is pre-filled and fully selected, so typing replaces
        // the whole suggested name in one go (proving the selection covered it).
        let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let mut dlg = FileDialog::new().with_directory(&dir);
        {
            let chosen = chosen.clone();
            dlg.show_save("draft.txt", move |_cx, path| {
                *chosen.borrow_mut() = Some(path.to_path_buf())
            });
        }
        backend.render(&mut dlg);
        type_text(&backend, &mut dlg, "final.txt");
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, false));
        assert_eq!(
            chosen.borrow().as_deref(),
            Some(dir.join("final.txt").as_path()),
            "typing over the fully-selected suggested name replaces it entirely"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn custom_title_overrides_default_open_and_save_titles() {
        let dir = unique_temp();
        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        let mut root = Container::new(DIALOG_W, DIALOG_H);

        let open_dlg = FileDialog::new()
            .with_directory(&dir)
            .with_title("Insert Image");
        crate::dialogs::show_open(open_dlg, |_, _| {});
        backend.render(&mut root);
        assert_eq!(backend.dialogs()[0].title, "Insert Image");
        backend.dispatch(&mut root, &key(NamedKey::Escape, true));

        let save_dlg = FileDialog::new()
            .with_directory(&dir)
            .with_title("Export PowerPoint");
        crate::dialogs::show_save(save_dlg, "deck.pptx", |_, _| {});
        backend.render(&mut root);
        assert_eq!(backend.dialogs()[0].title, "Export PowerPoint");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn remembered_directory_persists_across_fresh_file_dialogs() {
        let base = unique_temp();
        let sub = base.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let target = sub.join("note.txt");
        std::fs::write(&target, b"hello").unwrap();

        let remember_key = format!(
            "test-remember-{}",
            base.file_name().unwrap().to_string_lossy()
        );
        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        let mut root = Container::new(DIALOG_W, DIALOG_H);

        let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let dlg = FileDialog::new()
            .with_directory(&base)
            .with_remembered_directory(&remember_key);
        let slot = chosen.clone();
        crate::dialogs::show_open(dlg, move |_, p| *slot.borrow_mut() = Some(p.to_path_buf()));
        backend.render(&mut root);

        // Accepting an absolute path inside `sub` records `sub` under `remember_key`.
        type_text(&backend, &mut root, &target.to_string_lossy());
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));
        assert_eq!(chosen.borrow().as_deref(), Some(target.as_path()));

        // A fresh dialog with the same key and fallback `base` opens directly in `sub`.
        let chosen2: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let dlg2 = FileDialog::new()
            .with_directory(&base)
            .with_remembered_directory(&remember_key);
        let slot2 = chosen2.clone();
        crate::dialogs::show_open(dlg2, move |_, p| {
            *slot2.borrow_mut() = Some(p.to_path_buf())
        });
        backend.render(&mut root);
        type_text(&backend, &mut root, "note.txt");
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));
        assert_eq!(
            chosen2.borrow().as_deref(),
            Some(target.as_path()),
            "second dialog resolved relative name inside the remembered directory"
        );

        // Calling `with_directory` *after* `with_remembered_directory` overrides
        // the starting directory for that invocation without losing the key.
        let other = base.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let other_file = other.join("override.txt");
        std::fs::write(&other_file, b"override").unwrap();

        let chosen3: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let preset = FileDialog::new()
            .with_directory(&base)
            .with_remembered_directory(&remember_key);
        let dlg3 = preset.clone().with_directory(&other);
        assert_eq!(
            preset.start_directory(),
            sub,
            "preset stays at remembered dir"
        );
        assert_eq!(dlg3.start_directory(), other, "override wins for this call");
        let slot3 = chosen3.clone();
        crate::dialogs::show_open(dlg3, move |_, p| {
            *slot3.borrow_mut() = Some(p.to_path_buf())
        });
        backend.render(&mut root);
        type_text(&backend, &mut root, "override.txt");
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));
        assert_eq!(chosen3.borrow().as_deref(), Some(other_file.as_path()));
        assert_eq!(
            preset.start_directory(),
            other,
            "accepting in the overridden dir updates the remembered key"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cloned_file_dialog_preset_shares_last_accepted_directory() {
        let base = unique_temp();
        let sub = base.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let target = sub.join("note.txt");
        std::fs::write(&target, b"hello").unwrap();

        let preset = FileDialog::new().with_directory(&base);
        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        let mut root = Container::new(DIALOG_W, DIALOG_H);

        let chosen1: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let slot1 = chosen1.clone();
        crate::dialogs::show_open(preset.clone(), move |_, p| {
            *slot1.borrow_mut() = Some(p.to_path_buf())
        });
        backend.render(&mut root);
        type_text(&backend, &mut root, &target.to_string_lossy());
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));
        assert_eq!(chosen1.borrow().as_deref(), Some(target.as_path()));
        assert_eq!(preset.start_directory(), sub);

        let chosen2: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let slot2 = chosen2.clone();
        crate::dialogs::show_open(preset.clone(), move |_, p| {
            *slot2.borrow_mut() = Some(p.to_path_buf())
        });
        backend.render(&mut root);
        type_text(&backend, &mut root, "note.txt");
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));
        assert_eq!(chosen2.borrow().as_deref(), Some(target.as_path()));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn owned_file_dialog_remembers_last_accepted_directory() {
        let base = unique_temp();
        let sub = base.join("sub");
        std::fs::create_dir_all(&sub).unwrap();
        let target = sub.join("note.txt");
        std::fs::write(&target, b"hello").unwrap();

        let backend = MockBackend::new(DIALOG_W, DIALOG_H);
        let mut dlg = FileDialog::new().with_directory(&base);
        let chosen: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        {
            let chosen = chosen.clone();
            dlg.show_open(move |_, p| *chosen.borrow_mut() = Some(p.to_path_buf()));
        }
        backend.render(&mut dlg);
        type_text(&backend, &mut dlg, &target.to_string_lossy());
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, true));
        backend.dispatch(&mut dlg, &key(NamedKey::Enter, false));
        assert_eq!(chosen.borrow().as_deref(), Some(target.as_path()));
        assert_eq!(dlg.start_directory(), sub);

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn default_extension_appends_on_save_only_when_missing() {
        let base = unique_temp();
        let backend = MockBackend::new(DIALOG_W + 40, DIALOG_H + 40);
        let mut root = Container::new(DIALOG_W + 40, DIALOG_H + 40);
        let preset = FileDialog::new()
            .with_directory(&base)
            .with_default_extension(".deck");

        // Save without extension → gets ".deck".
        let saved1: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let slot1 = saved1.clone();
        crate::dialogs::show_save(preset.clone(), "slides", move |_, p| {
            *slot1.borrow_mut() = Some(p.to_path_buf())
        });
        backend.render(&mut root);
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));
        assert_eq!(
            saved1.borrow().as_deref(),
            Some(base.join("slides.deck").as_path())
        );

        // Save with explicit extension → preserved.
        let saved2: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let slot2 = saved2.clone();
        crate::dialogs::show_save(preset.clone(), "export.pptx", move |_, p| {
            *slot2.borrow_mut() = Some(p.to_path_buf())
        });
        backend.render(&mut root);
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));
        assert_eq!(
            saved2.borrow().as_deref(),
            Some(base.join("export.pptx").as_path())
        );

        // Open ignores default_extension.
        let bare = base.join("README");
        std::fs::write(&bare, b"hi").unwrap();
        let opened: Rc<RefCell<Option<PathBuf>>> = Rc::new(RefCell::new(None));
        let slot3 = opened.clone();
        crate::dialogs::show_open(preset, move |_, p| {
            *slot3.borrow_mut() = Some(p.to_path_buf())
        });
        backend.render(&mut root);
        type_text(&backend, &mut root, "README");
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));
        assert_eq!(opened.borrow().as_deref(), Some(bare.as_path()));

        let _ = std::fs::remove_dir_all(&base);
    }
}
