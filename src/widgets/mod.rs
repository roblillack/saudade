mod bevel;
mod button;
mod button_group;
mod canvas;
mod checkbox;
mod color_dialog;
mod column;
mod container;
mod context_menu;
mod dialog;
mod dialog_frame;
mod dialog_host;
mod dropdown;
mod file_dialog;
mod flex;
pub(crate) mod focus;
mod focus_label;
mod form;
mod image;
mod label;
mod list;
mod menu;
mod menu_host;
mod menu_popup;
pub(crate) mod mnemonic;
mod modal;
mod number_input;
mod progress_bar;
mod rebuild;
mod row;
mod scroll_view;
mod scrollbar;
mod slider;
mod spin_button;
mod text_editor;
mod text_input;
mod timer;

use crate::event::{Event, Key, NamedKey};

/// What focus cycling should do for a Tab-shaped event. Shared by
/// Whether a container offers `event` to its children that aren't focused but
/// take accelerators — mnemonics, a default button's Enter — before the
/// focused one. Never Tab: no accelerator is Tab, and a container in a branch
/// that hasn't the focus would take it for its own and move the focus about
/// inside that branch, focusing a widget there beside the one that has it.
pub(crate) fn offers_accelerators(event: &Event) -> bool {
    tab_action(event).is_none()
}

/// `Container` and `Column`, both of which intercept Tab/Shift+Tab the same
/// way before forwarding events to focused children.
pub(crate) enum TabAction {
    /// `KeyDown(Tab)` — move focus by the given direction (1 = forward,
    /// -1 = backward).
    Cycle(i32),
    /// `Char('\t')` paired with the matching `KeyDown(Tab)` — already
    /// handled, swallow so it doesn't leak into the focused widget.
    Swallow,
}

/// Map an event to the Tab handling it should trigger, or `None` if it's
/// not a tab keystroke at all. We treat the modifier-less `KeyDown(Tab)`
/// as the canonical "move focus" trigger and the trailing `Char('\t')`
/// as a no-op to consume. Modified taps (Ctrl/Alt/Logo+Tab) pass through
/// untouched so the OS / WM can still handle them.
pub(crate) fn tab_action(event: &Event) -> Option<TabAction> {
    match event {
        Event::KeyDown {
            key: Key::Named(NamedKey::Tab),
            modifiers,
        } if !modifiers.control && !modifiers.alt && !modifiers.logo => {
            Some(TabAction::Cycle(if modifiers.shift { -1 } else { 1 }))
        }
        Event::Char {
            ch: '\t',
            modifiers,
        } if !modifiers.control && !modifiers.alt && !modifiers.logo => Some(TabAction::Swallow),
        _ => None,
    }
}

pub use bevel::Bevel;
pub use button::Button;
pub use button_group::{ButtonGroup, GroupButton};
pub use canvas::{Canvas, Drawing};
pub use checkbox::Checkbox;
pub use color_dialog::{ColorButton, ColorDialog, ColorSwatches, ColorValue};
pub use column::Column;
pub use container::Container;
pub use context_menu::{ContextMenu, WithContextMenu};
pub(crate) use dialog::MessageRequest;
pub use dialog::{Dialog, DialogIcon};
pub use dialog_frame::{DialogFrame, DialogFrameBuilder};
pub use dialog_host::ShownDialog;
pub(crate) use dialog_host::{DialogHost, DialogKeyHandler, Dialogs, DialogsHandle};
pub use dropdown::Dropdown;
pub use file_dialog::{FileDialog, FileFilter};
pub use flex::Align;
pub use focus_label::FocusLabel;
pub use form::{Form, Part};
pub use image::Image;
pub use label::Label;
pub use list::{List, ListIcon, ListItem};
pub use menu::{Menu, MenuBar, MenuItem, MenuRole};
pub(crate) use menu_host::MenuBarHost;
pub use modal::Modal;
pub(crate) use modal::ModalRequest;
pub use number_input::{NumberFormat, NumberInput};
pub use progress_bar::ProgressBar;
pub use rebuild::Rebuild;
pub use row::Row;
pub use scroll_view::ScrollView;
pub use scrollbar::{Orientation, SCROLLBAR_THICKNESS, ScrollBar};
pub use slider::Slider;
pub use spin_button::SpinButton;
pub use text_editor::TextEditor;
pub use text_input::TextInput;
pub use timer::Timer;
