//! Saudade — a small, retained-mode, cross-platform GUI toolkit for fast,
//! self-contained native programs styled after Windows 3.1. Runs equally well
//! on Windows, macOS, and UNIX (Wayland and X11).
//!
//! The library stays intentionally small:
//!
//! * the runtime drives winit (smithay-client-toolkit on Wayland) + softbuffer
//! * widgets are ordinary Rust values implementing [`Widget`]
//! * events are typed (no integer message IDs)
//! * widgets request repaint / window close via [`EventCtx`]
//! * the default [`Theme`] paints chrome that matches Windows 3.1 — in light
//!   or dark, as the system's appearance says
//!
//! ## Minimal example
//!
//! ```no_run
//! use saudade::*;
//!
//! let root = Container::new(200, 80)
//!     .add(Label::new(Rect::new(10, 10, 180, 16), "Hello, world!"))
//!     .add(
//!         Button::new(Rect::new(60, 40, 80, 24), "OK")
//!             .with_default(true)
//!             .on_click(|_, cx| cx.close()),
//!     );
//!
//! App::new(WindowConfig::new("Hello"), root).run();
//! ```

// Let the crate refer to itself as `saudade`, so the `include_svg!` macro —
// which expands to absolute `::saudade::…` paths for use by *downstream* crates
// — also works when saudade uses it internally (e.g. the dialog icons).
extern crate self as saudade;

mod accel;
mod app;
mod appearance;
mod background;
mod bindings;
pub mod chrome;
#[cfg(target_os = "macos")]
mod coretext;
mod damage;
pub mod decorator;
pub mod dialogs;
mod event;
mod font;
mod font_scan;
mod geometry;
mod icon;
mod ime;
#[cfg(target_os = "macos")]
mod macos_layer;
#[cfg(target_os = "macos")]
mod macos_menu;
#[cfg(target_os = "macos")]
mod macos_popup;
#[cfg(all(unix, not(target_os = "macos")))]
mod mime_drop;
pub mod mock;
// What the macOS menu bar is made of, worked out without AppKit — and so
// tested on every platform.
#[cfg(any(target_os = "macos", test))]
mod native_menu;
// Only the Wayland and X11 backends have an input region to work out.
#[cfg(all(unix, not(target_os = "macos")))]
mod overlay;
mod painter;
// Only used off macOS, but built on every Unix so its tests run on a Mac too.
#[cfg(unix)]
mod portal;
mod present;
mod redraw;
mod shared;
mod svg;
pub mod tasks;
mod theme;
mod ui_scale;
mod waker;
#[cfg(all(unix, not(target_os = "macos")))]
mod wayland;
mod widget;
mod widget_ext;
mod widgets;
#[cfg(windows)]
mod win32_dpi;
#[cfg(windows)]
mod win32_drop;
#[cfg(windows)]
mod win32_fullscreen;
#[cfg(windows)]
mod win32_layered;
#[cfg(windows)]
mod win32_popup;
mod wrap;
#[cfg(all(unix, not(target_os = "macos")))]
mod x11;
#[cfg(all(unix, not(target_os = "macos")))]
mod x11_drop;

pub use accel::{Accel, AccelMods, ModifierScheme};
pub use app::{App, Stacking, WindowConfig};
pub use background::{BackgroundPattern, PATTERN_COLORS};
pub use chrome::{WindowChrome, WindowFrame};
pub use damage::Damage;
pub use decorator::Decorator;
pub use dialogs::{
    ChoiceHandle, ConfirmHandle, DialogContent, DialogHandle, ModalHandle, PromptHandle,
};
pub use event::{
    CloseOutcome, Cursor, DragData, DraggedFile, DropAction, EditCommand, EditCommands, Event,
    EventCtx, Ime, Key, Modifiers, MouseButton, NamedKey, focused_edits,
};
pub use font::{Font, FontFamily, FontMetrics, FontSet, FontStyle};
pub use geometry::{Color, Point, Rect, Size};
pub use painter::{Frame, Merged, Painter, Ring, RoundedBand, SavedClip};
pub use redraw::Redraw;
pub use shared::{Revision, Shared, Tracked, TrackedMut, shared};
// `include_svg!` reads an SVG at compile time and expands to a const
// `SvgImage`; the runtime side just fills the baked polygons (no SVG parser in
// the binary). The macro emits paths like `::saudade::SvgImage`, so these
// re-exports are also the names its output references.
pub use bindings::{Choice, Handlers, Number, Typed, ValueWidget};
pub use saudade_macros::include_svg;
pub use svg::{FillRule, SvgImage, SvgPolygon};
pub use tasks::{
    Receiver, Sender, Sleep, channel, close_window, next_frame, sleep, spawn, spawn_with, task,
};
pub use theme::Theme;
pub use waker::Waker;
#[doc(hidden)]
pub use widget::DefaultShown;
pub use widget::{Pane, PopupId, PopupKind, PopupRequest, Widget};
pub use widget_ext::{Updating, WidgetExt, hint};
pub use widgets::{
    Align, Bevel, Button, ButtonGroup, Canvas, Checkbox, ColorButton, ColorDialog, ColorSwatches,
    ColorValue, Column, Container, ContextMenu, Dialog, DialogFrame, DialogFrameBuilder,
    DialogIcon, Drawing, Dropdown, FileDialog, FileFilter, FocusLabel, Form, GroupButton, Image,
    Label, List, ListIcon, ListItem, Menu, MenuBar, MenuItem, MenuRole, Modal, NumberFormat,
    NumberInput, Orientation, Part, ProgressBar, Rebuild, Row, SCROLLBAR_THICKNESS, ScrollBar,
    ScrollView, Slider, SpinButton, TextEditor, TextInput, Timer, WithContextMenu,
};
