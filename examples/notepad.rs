use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use saudade::{
    Accel, App, Column, Dialog, EventCtx, FileDialog, FileFilter, Menu, MenuBar, MenuItem,
    MenuRole, NamedKey, Rect, Shared, SvgImage, TextEditor, Widget, WidgetExt, WindowConfig, clone,
    include_svg, shared,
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
    let editor = shared(editor);
    // Shared because Open / Save As retarget it at runtime.
    let path = shared(initial_path);

    // Shared dialog for "not implemented yet" warnings and the About box.
    // Menu callbacks update it to show; the OK button inside the dialog calls
    // `dismiss` itself.
    let dialog = Dialog::new().shared();

    // The Open / Save As file picker, shared so both menu items drive the same
    // overlay. Notepad edits plain text, so it offers a *.txt filter plus a
    // catch-all.
    let file_dialog = FileDialog::new()
        .with_filters(vec![
            FileFilter::new("Text Files (*.txt)", ["*.txt"]),
            FileFilter::all_files(),
        ])
        .shared();

    let menu_bar = MenuBar::new(Rect::new(0, 0, WINDOW_W, MENU_BAR_H))
        .add_menu(Menu::new(
            "&File",
            vec![
                MenuItem::action("&New", clone!(editor, move |cx| {
                    editor.update(|e| e.set_text(""));
                    cx.request_paint();
                }))
                .with_accel(Accel::primary('n')),
                MenuItem::action("&Open", clone!(file_dialog, editor, path, move |cx| {
                    open_dialog_at(&file_dialog, &path);
                    let editor = editor.clone();
                    let path = path.clone();
                    file_dialog.update(move |d| {
                        d.show_open(move |cx, chosen| {
                            if let Ok(content) = fs::read_to_string(chosen) {
                                editor.update(move |e| e.set_text(&content));
                                path.set(chosen.to_path_buf());
                                cx.set_window_title(title_for(chosen));
                                cx.request_paint();
                            }
                        })
                    });
                    cx.request_paint();
                }))
                .with_accel(Accel::primary('o')),
                MenuItem::action("&Save", clone!(editor, path, move |_cx| {
                    let _ = fs::write(path.get(), editor.with(TextEditor::text));
                }))
                .with_accel(Accel::primary('s')),
                MenuItem::action("Save &As...", clone!(file_dialog, editor, path, move |cx| {
                    open_dialog_at(&file_dialog, &path);
                    let suggested = path
                        .with(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                        .unwrap_or_else(|| "Untitled.txt".to_string());
                    let editor = editor.clone();
                    let path = path.clone();
                    file_dialog.update(move |d| {
                        d.show_save(suggested, move |cx, chosen| {
                            if fs::write(chosen, editor.with(TextEditor::text)).is_ok() {
                                path.set(chosen.to_path_buf());
                                cx.set_window_title(title_for(chosen));
                            }
                            cx.request_paint();
                        })
                    });
                    cx.request_paint();
                }))
                .with_accel(Accel::primary('s').shift()),
                MenuItem::separator(),
                MenuItem::action("Page Set&up...", warn(&dialog, "Page Setup", UNIMPL)),
                MenuItem::action("&Print...", warn(&dialog, "Print", UNIMPL))
                    .with_accel(Accel::primary('p')),
                MenuItem::separator(),
                // On a Mac this is "Quit Notepad" (⌘Q) in the application
                // menu, and the separator above it goes along.
                MenuItem::action("E&xit", |cx| cx.close()).with_role(MenuRole::Quit),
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
                MenuItem::action("&Find...", warn(&dialog, "Find", UNIMPL))
                    .with_accel(Accel::primary('f')),
                MenuItem::action("Find &Next", warn(&dialog, "Find Next", UNIMPL))
                    .with_accel(Accel::new(NamedKey::F3)),
                MenuItem::action("&Replace...", warn(&dialog, "Replace", UNIMPL)),
                MenuItem::action("&Go To...", warn(&dialog, "Go To Line", UNIMPL)),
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
                MenuItem::action("&Word Wrap", warn(&dialog, "Word Wrap", UNIMPL)),
                MenuItem::action("&Font...", warn(&dialog, "Font", UNIMPL)),
            ],
        ))
        .add_menu(Menu::new(
            "&Help",
            // On a Mac this is "About Notepad", first in the application
            // menu — which leaves Help empty, so there is no Help menu there.
            vec![
                MenuItem::action("&About Notepad", clone!(dialog, move |cx| {
                    dialog.update(|d| {
                        d.show_info(
                            "About Notepad",
                            "notepad\n\nA saudade demonstration.\n\nBuilt on saudade — a minimal Win 3.1-styled GUI toolkit in Rust.",
                        )
                    });
                    cx.request_paint();
                }))
                .with_role(MenuRole::About),
            ],
        ))
        // The application menu's title, and its About / Hide / Quit items.
        // Without it a Mac shows the executable's name, `notepad`.
        .with_app_name("Notepad");

    // The editor flexes to fill the window; the dialogs float on top as
    // overlays (no layout slot). The menu bar isn't part of it: `main` hands
    // it to the `App`, which on every platform but macOS puts it across the
    // top of the window, above this. The runtime auto-focuses the editor on
    // startup.
    let root = Column::new()
        .add_fill(editor.clone())
        .add_overlay(dialog.clone())
        .add_overlay(file_dialog.clone());

    (
        WindowConfig::new("Notepad")
            .with_size(WINDOW_W, WINDOW_H)
            .with_resizable(true)
            .with_icon(ICON),
        menu_bar,
        root,
    )
}

/// The window title once a file has been opened or saved under a new name:
/// the file's name, then the program's, as Notepad has it.
fn title_for(path: &Path) -> String {
    let name = path.file_name().unwrap_or(path.as_os_str());
    format!("{} - Notepad", name.to_string_lossy())
}

/// Point the file dialog at the directory holding the current document, so it
/// reopens where the user last was rather than at the process's working
/// directory. A no-op for a bare relative filename with no parent.
fn open_dialog_at(file_dialog: &Shared<FileDialog>, path: &Shared<PathBuf>) {
    if let Some(parent) = path.with(|p| p.parent().map(Path::to_path_buf)) {
        // Treat an empty parent (a bare filename) as "current directory".
        if !parent.as_os_str().is_empty() {
            file_dialog.update(move |d| d.set_directory(parent));
        }
    }
}

/// Shorthand: turn `(dialog, title, body)` into a menu callback that pops
/// the warning dialog with that title and body.
fn warn(
    dialog: &Shared<Dialog>,
    title: &'static str,
    body: &'static str,
) -> impl FnMut(&mut EventCtx) + 'static {
    let dialog = dialog.clone();
    move |cx| {
        dialog.update(move |d| d.show_warning(title, body));
        cx.request_paint();
    }
}

const UNIMPL: &str =
    "This action is not implemented yet in saudade's notepad demo.\n\nClick OK to dismiss.";
