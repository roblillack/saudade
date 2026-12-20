use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use saudade::{
    Accel, App, Column, EventCtx, FileDialog, FileFilter, Menu, MenuBar, MenuItem, MenuRole,
    NamedKey, Rect, Shared, SvgImage, TextEditor, Widget, WidgetExt, WindowConfig, clone,
    close_window, dialogs, include_svg, shared, spawn,
};

const WINDOW_W: i32 = 520;
const WINDOW_H: i32 = 340;
const MENU_BAR_H: i32 = 20;

/// The program's icon: the Windows title bar and taskbar, an X11 window
/// manager, a Wayland window switcher, the macOS dock. Vectors, so each of
/// them rasterizes it at the size it actually draws.
const ICON: SvgImage = include_svg!("assets/icons/notepad.svg");

fn main() {
    // First positional argument (if any) is the file we open and save to.
    // Notepad has always had exactly one document — so do we, for now.
    let initial_path: PathBuf = env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("notepad.txt"));

    // The menu bar goes to the `App` rather than into the widget tree: on
    // macOS it becomes the system menu bar at the top of the screen, and
    // everywhere else the runtime puts it in the window, above the editor.
    let (config, menu_bar, root) = window(initial_path);
    App::new(config, root).with_menu_bar(menu_bar).run();
}

/// The window, its menu bar and the widget tree inside it, editing the file at
/// `initial_path`, kept apart from `main` so `examples/screenshots.rs` can
/// render the same window offscreen.
pub fn window(initial_path: PathBuf) -> (WindowConfig, MenuBar, impl Widget) {
    // Initial editor rect doesn't matter: Column::layout will resize it to
    // fill the window the moment the runtime starts.
    let mut editor = TextEditor::new(Rect::new(0, 0, 0, 0)).with_font_size(11.0);
    if let Ok(content) = fs::read_to_string(&initial_path) {
        editor.set_text(&content);
    }
    let doc = Doc {
        saved: shared(editor.revision()),
        editor: shared(editor),
        path: shared(initial_path),
    };
    let editor = doc.editor.clone();

    // New, Open and Exit first ask whether to save the changes, if there are
    // any; Save As asks where to. Each is a task: it awaits each dialog's
    // answer where it needs it, and goes on from there.
    let menu_bar = MenuBar::new(Rect::new(0, 0, WINDOW_W, MENU_BAR_H))
        .add_menu(Menu::new(
            "&File",
            vec![
                MenuItem::action("&New", clone!(doc, move |_| {
                    spawn(clone!(doc, async move {
                        if doc.may_discard().await {
                            doc.editor.update(|e| e.set_text(""));
                            doc.path.set(PathBuf::from("Untitled.txt"));
                            doc.mark_saved();
                        }
                    }));
                }))
                .with_accel(Accel::primary('n')),
                MenuItem::action("&Open...", clone!(doc, move |_| {
                    spawn(clone!(doc, async move {
                        if !doc.may_discard().await {
                            return;
                        }
                        if let Some(path) = dialogs::show_open(doc.file_dialog()).await {
                            match fs::read_to_string(&path) {
                                Ok(text) => {
                                    doc.editor.update(move |e| e.set_text(&text));
                                    doc.path.set(path);
                                    doc.mark_saved();
                                }
                                Err(e) => {
                                    dialogs::show_error("Open", format!("The file couldn't be read: {e}"));
                                }
                            }
                        }
                    }));
                }))
                .with_accel(Accel::primary('o')),
                MenuItem::action("&Save", clone!(doc, move |_| {
                    spawn(clone!(doc, async move {
                        doc.save().await;
                    }));
                }))
                .with_accel(Accel::primary('s')),
                MenuItem::action("Save &As...", clone!(doc, move |_| {
                    spawn(clone!(doc, async move {
                        doc.save_as().await;
                    }));
                }))
                .with_accel(Accel::primary('s').shift()),
                MenuItem::separator(),
                MenuItem::action("Page Set&up...", warn("Page Setup", UNIMPL)),
                MenuItem::action("&Print...", warn("Print", UNIMPL))
                    .with_accel(Accel::primary('p')),
                MenuItem::separator(),
                // On a Mac this is "Quit Notepad" (⌘Q) in the application
                // menu, and the separator above it goes along.
                MenuItem::action("E&xit", clone!(doc, move |_| {
                    spawn(clone!(doc, async move {
                        if doc.may_discard().await {
                            close_window();
                        }
                    }));
                }))
                .with_role(MenuRole::Quit),
            ],
        ))
        .add_menu(Menu::new(
            "&Edit",
            vec![
                MenuItem::action("&Undo", clone!(editor, move |cx| {
                    editor.update(TextEditor::undo);
                    cx.request_paint();
                }))
                .with_accel(Accel::primary('z'))
                .with_enabled(clone!(editor, move || editor.with(TextEditor::can_undo))),
                MenuItem::action("&Redo", clone!(editor, move |cx| {
                    editor.update(TextEditor::redo);
                    cx.request_paint();
                }))
                .with_accel(Accel::primary('z').shift())
                .with_enabled(clone!(editor, move || editor.with(TextEditor::can_redo))),
                MenuItem::separator(),
                MenuItem::action("Cu&t", clone!(editor, move |cx| {
                    editor.update(TextEditor::cut);
                    cx.request_paint();
                }))
                .with_accel(Accel::primary('x'))
                .with_enabled(clone!(editor, move || editor.with(TextEditor::has_selection))),
                MenuItem::action("&Copy", clone!(editor, move |_cx| {
                    editor.update(TextEditor::copy);
                }))
                .with_accel(Accel::primary('c'))
                .with_enabled(clone!(editor, move || editor.with(TextEditor::has_selection))),
                MenuItem::action("&Paste", clone!(editor, move |cx| {
                    editor.update(TextEditor::paste);
                    cx.request_paint();
                }))
                .with_accel(Accel::primary('v')),
                MenuItem::separator(),
                MenuItem::action("&Find...", warn("Find", UNIMPL))
                    .with_accel(Accel::primary('f')),
                MenuItem::action("Find &Next", warn("Find Next", UNIMPL))
                    .with_accel(Accel::new(NamedKey::F3)),
                MenuItem::action("&Replace...", warn("Replace", UNIMPL)),
                MenuItem::action("&Go To...", warn("Go To Line", UNIMPL)),
                MenuItem::separator(),
                MenuItem::action("Select &All", clone!(editor, move |cx| {
                    editor.update(TextEditor::select_all);
                    cx.request_paint();
                }))
                .with_accel(Accel::primary('a')),
            ],
        ))
        .add_menu(Menu::new(
            "F&ormat",
            vec![
                MenuItem::action("&Word Wrap", warn("Word Wrap", UNIMPL)),
                MenuItem::action("&Font...", warn("Font", UNIMPL)),
            ],
        ))
        .add_menu(Menu::new(
            "&Help",
            // On a Mac this is "About Notepad", first in the application
            // menu — which leaves Help empty, so there is no Help menu there.
            vec![
                MenuItem::action("&About Notepad", |cx| {
                    cx.show_info(
                        "About Notepad",
                        "notepad\n\nA saudade demonstration.\n\nBuilt on saudade — a minimal Win 3.1-styled GUI toolkit in Rust.",
                    );
                })
                .with_role(MenuRole::About),
            ],
        ))
        // The application menu's title, and its About / Hide / Quit items.
        // Without it a Mac shows the executable's name, `notepad`.
        .with_app_name("Notepad");

    // The editor fills the window, which is titled after the document. The
    // dialogs need no place in it: the menu items open them in the stack of
    // dialogs the `App` keeps over the window. The menu bar isn't part of it
    // either: `main` hands it to the `App`, which on every platform but macOS
    // puts it across the top of the window, above this. The runtime
    // auto-focuses the editor on startup.
    let root = Column::new()
        .add_fill(editor.clone())
        .update_with(clone!(doc, move |_, cx| {
            cx.set_window_title(title_for(&doc.path.get()));
        }));

    (
        WindowConfig::new("Notepad")
            .with_size(WINDOW_W, WINDOW_H)
            .with_resizable(true)
            .with_icon(ICON),
        menu_bar,
        root,
    )
}

/// The document: the editor holding it, where it is saved, and the editor's
/// revision as it was last saved — what tells whether there are changes.
#[derive(Clone)]
struct Doc {
    editor: Shared<TextEditor>,
    path: Shared<PathBuf>,
    saved: Shared<u64>,
}

/// What to do with the changes, besides keeping on editing.
#[derive(Clone, Copy)]
enum Changes {
    Save,
    Discard,
}

impl Doc {
    fn is_modified(&self) -> bool {
        self.editor.with(TextEditor::revision) != self.saved.get()
    }

    fn mark_saved(&self) {
        self.saved.set(self.editor.with(TextEditor::revision));
    }

    /// Whether the text may go: it has no changes, or the user saved them or
    /// let them go. Cancel, or a save that didn't happen, says no.
    async fn may_discard(&self) -> bool {
        if !self.is_modified() {
            return true;
        }
        let name = self.path.with(|p| file_name(p));
        let choice = dialogs::show_choice("Notepad", format!("Save the changes to {name}?"))
            .with_choice(Changes::Save, "&Save")
            .with_choice(Changes::Discard, "Do&n't Save")
            .with_default_button(0)
            .await;
        match choice {
            Some(Changes::Save) => self.save().await,
            Some(Changes::Discard) => true,
            None => false,
        }
    }

    /// Save the text where it was opened from. Whether it was saved.
    async fn save(&self) -> bool {
        let path = self.path.get();
        self.write(&path).await
    }

    /// Ask where to save the text, and save it there. Whether it was saved.
    async fn save_as(&self) -> bool {
        let name = self.path.with(|p| file_name(p));
        match dialogs::show_save(self.file_dialog(), name).await {
            Some(path) => self.write(&path).await,
            None => false,
        }
    }

    async fn write(&self, path: &Path) -> bool {
        match fs::write(path, self.editor.with(TextEditor::text)) {
            Ok(()) => {
                self.path.set(path.to_path_buf());
                self.mark_saved();
                true
            }
            Err(e) => {
                let message = format!("{} couldn't be saved: {e}", file_name(path));
                dialogs::show_error("Save", message).await;
                false
            }
        }
    }

    /// The Open / Save As file dialog: plain text with a catch-all filter, at
    /// the directory holding the document, so it reopens where the user last
    /// was rather than at the process's working directory.
    fn file_dialog(&self) -> FileDialog {
        let dialog = FileDialog::new()
            .with_filters(vec![
                FileFilter::new("Text Files (*.txt)", ["*.txt"]),
                FileFilter::all_files(),
            ])
            .with_default_extension("txt");
        match self.path.with(|p| p.parent().map(Path::to_path_buf)) {
            // A bare filename has an empty parent: the current directory.
            Some(parent) if !parent.as_os_str().is_empty() => dialog.with_directory(parent),
            _ => dialog,
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// The window title: the file's name, then the program's, as Notepad has it.
fn title_for(path: &Path) -> String {
    format!("{} - Notepad", file_name(path))
}

/// Shorthand: a menu callback that shows a warning with `title` and `body`.
fn warn(title: &'static str, body: &'static str) -> impl FnMut(&mut EventCtx) + 'static {
    move |cx| {
        cx.show_warning(title, body);
    }
}

const UNIMPL: &str =
    "This action is not implemented yet in saudade's notepad demo.\n\nClick OK to dismiss.";

#[cfg(test)]
mod tests {
    use super::*;
    use saudade::mock::MockBackend;
    use saudade::{Event, Modifiers};

    /// A document in a fresh temporary directory, and the window editing it.
    fn notepad(name: &str) -> (PathBuf, Doc, Column) {
        let dir = env::temp_dir().join(format!("saudade-notepad-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("note.txt");
        fs::write(&path, "hello").unwrap();
        let editor = TextEditor::new(Rect::sized(200, 100));
        let doc = Doc {
            saved: shared(0),
            editor: shared(editor),
            path: shared(path.clone()),
        };
        doc.editor.update(|e| e.set_text("hello"));
        doc.mark_saved();
        let root = Column::new().add_fill(doc.editor.clone());
        (path, doc, root)
    }

    fn type_char(backend: &MockBackend, root: &mut Column, ch: char) {
        let modifiers = Modifiers::default();
        backend.dispatch(root, &Event::Char { ch, modifiers });
    }

    #[test]
    fn an_unchanged_document_goes_without_asking() {
        let (_, doc, mut root) = notepad("unchanged");
        let backend = MockBackend::new(300, 200);
        let gone = shared(false);
        spawn(clone!(doc, gone, async move {
            gone.set(doc.may_discard().await)
        }));
        backend.render(&mut root);
        assert!(gone.get());
        assert!(backend.dialogs().is_empty());
    }

    #[test]
    fn changes_are_saved_when_the_user_says_so() {
        let (path, doc, mut root) = notepad("save");
        let backend = MockBackend::new(300, 200);
        backend.render(&mut root);
        root.focus_first();
        type_char(&backend, &mut root, '!');
        assert!(doc.is_modified());

        let gone = shared(None);
        spawn(clone!(doc, gone, async move {
            gone.set(Some(doc.may_discard().await))
        }));
        backend.render(&mut root);
        assert_eq!(
            backend.dialogs()[0].buttons,
            ["&Save", "Do&n't Save", "Cancel"]
        );
        assert!(backend.click_dialog_button(&mut root, "Save"));
        assert_eq!(gone.get(), Some(true));
        assert!(!doc.is_modified());
        assert!(fs::read_to_string(&path).unwrap().contains('!'));
    }

    #[test]
    fn cancel_keeps_the_document() {
        let (_, doc, mut root) = notepad("cancel");
        let backend = MockBackend::new(300, 200);
        backend.render(&mut root);
        root.focus_first();
        type_char(&backend, &mut root, '!');

        let gone = shared(None);
        spawn(clone!(doc, gone, async move {
            gone.set(Some(doc.may_discard().await))
        }));
        backend.render(&mut root);
        backend.cancel_dialog(&mut root);
        assert_eq!(gone.get(), Some(false));
        assert!(doc.is_modified());
    }
}
