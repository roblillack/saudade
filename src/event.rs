use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::damage::Damage;
use crate::dialogs::{
    self, ChoiceHandle, ConfirmHandle, DialogContent, DialogHandle, ModalHandle, PromptHandle,
};
use crate::geometry::{Point, Rect, Size};
use crate::widget::Widget;
use crate::widgets::{DialogIcon, FileDialog};

/// How a [`Modal`](crate::Modal) was asked to close during an event dispatch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CloseRequest {
    /// Content asked to accept and close ([`EventCtx::request_accept`]).
    Accept,
    /// Content asked to cancel and close ([`EventCtx::request_cancel`]).
    Cancel,
    /// Content asked to close without saying accept or cancel
    /// ([`EventCtx::request_dismiss`]).
    Dismiss,
}

/// How a modal dialog closed, for
/// [`DialogHandle::on_close`](crate::dialogs::DialogHandle::on_close) and
/// [`Modal::on_close`](crate::Modal::on_close).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CloseOutcome {
    /// Accepted by the dialog's content ([`EventCtx::request_accept`]).
    Accepted,
    /// Cancelled by Escape, the close button, Cancel, or
    /// [`EventCtx::request_cancel`].
    Cancelled,
    /// Closed via [`EventCtx::request_dismiss`] or a message box button.
    Dismissed,
}

/// How many document lines one mouse-wheel detent (notch) scrolls. Matches the
/// modern desktop default of three lines per notch. The platform backends
/// multiply a raw wheel step by this when building an [`Event::Scroll`], so the
/// "3 lines per notch" policy lives in one place rather than in every widget.
pub(crate) const WHEEL_LINES_PER_DETENT: f32 = 3.0;

/// Nominal logical-pixel height of one line. The backends divide a continuous
/// (trackpad / high-resolution) pixel scroll delta by this to express it in the
/// same line units a wheel detent uses, so both kinds of scroll feed widgets a
/// single currency.
pub(crate) const SCROLL_PIXELS_PER_LINE: f32 = 16.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

/// Identifies a key press independent of any text it produces. `Char` events
/// carry the *text* the user typed; `KeyDown` / `KeyUp` carry the *key*. Most
/// editing widgets want both — `Char` for insertion, `KeyDown(Named)` for
/// navigation and editing actions like Backspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Named(NamedKey),
    Char(char),
}

impl From<char> for Key {
    fn from(c: char) -> Self {
        Key::Char(c)
    }
}

impl From<NamedKey> for Key {
    fn from(named: NamedKey) -> Self {
        Key::Named(named)
    }
}

/// The keys that produce no text of their own: editing, navigation and the
/// function keys.
///
/// The function keys stop at F24, the last one Windows has a virtual key for;
/// xkb and macOS name a few more, but no keyboard sold produces them. On a
/// laptop the top row often sends media keys unless Fn is held, and the OS or
/// desktop keeps some chords for itself (Alt+F4, Ctrl+Alt+F1 switching virtual
/// terminals on Linux, F11 showing the desktop on macOS), which never reach
/// the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NamedKey {
    Enter,
    Backspace,
    Delete,
    Tab,
    Escape,
    Space,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    F13,
    F14,
    F15,
    F16,
    F17,
    F18,
    F19,
    F20,
    F21,
    F22,
    F23,
    F24,
    /// The Menu (or Application) key PC keyboards carry next to the right
    /// Ctrl, which opens a context menu where the caret or selection is.
    ContextMenu,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Modifiers {
    pub shift: bool,
    pub control: bool,
    /// Any Alt / Option key, either side.
    pub alt: bool,
    /// The right Alt key specifically — `AltGr` on PC keyboards, the right
    /// `Option` on macOS. It is reserved for *composing* characters (umlauts,
    /// currency symbols, …), so it deliberately does not open menu mnemonics
    /// and does not count as a command modifier. Whenever `alt_graph` is set,
    /// `alt` is set too.
    pub alt_graph: bool,
    pub logo: bool,
}

impl Modifiers {
    /// True if a command modifier (Ctrl / left Alt / Logo) is held. Editing
    /// widgets use this to decide whether a `Char` event should be inserted as
    /// text or treated as a hotkey instead.
    ///
    /// `AltGr` (right Alt) is intentionally *not* a command modifier: it
    /// composes characters and must let the resulting text through. Windows
    /// reports `AltGr` as `Ctrl+Alt`, so when it is held we ignore those bits.
    pub fn has_command(&self) -> bool {
        if self.alt_graph {
            return false;
        }
        self.control || self.alt || self.logo
    }

    /// True when a key pressed with these modifiers issues a command instead of
    /// typing: the runtime then sends no [`Event::Char`] for it, and text fields
    /// leave it alone.
    ///
    /// Elsewhere that is [`has_command`](Self::has_command). On macOS the
    /// Option key — left or right — is how a Mac types characters: ⌥L is `@`,
    /// ⌥5 is `[` on a German keyboard, ⌥E starts an accent. So there only
    /// Control and ⌘ make a keystroke a command.
    pub fn suppresses_text(&self) -> bool {
        if cfg!(target_os = "macos") {
            self.control || self.logo
        } else {
            self.has_command()
        }
    }

    /// True when an Alt key that should activate menu mnemonics is held — the
    /// left Alt only. The right Alt (`AltGr`) is reserved for composing
    /// characters such as umlauts and must not steal those keystrokes.
    pub fn mnemonic_alt(&self) -> bool {
        self.alt && !self.alt_graph
    }
}

/// The payload of a drag-and-drop operation — what the user is dragging into
/// the window.
///
/// A drag carries one thing in up to three forms, each in its own field: files
/// by their path, files by their contents, and addresses. An image dragged out
/// of a web browser comes as its contents *and* its address, a link as its
/// address. What each backend can read:
///
/// | Backend               | `paths` | `files` | `urls` |
/// |-----------------------|---------|---------|--------|
/// | Windows, Wayland, X11 | ✓       | ✓       | ✓      |
/// | macOS                 | ✓       | –       | –      |
///
/// On macOS, saudade sees what winit reports, and that is file paths only. So
/// does it on X11 for a drag from a program that doesn't look for saudade's
/// own drop target there: GTK, Qt, Firefox and Chromium all do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DragData {
    /// File-system paths being dragged. Empty when the drag carries no files
    /// the backend could resolve to local paths.
    pub paths: Vec<PathBuf>,
    /// Files the drag carries by their contents, having no path: an image
    /// dragged out of a web browser, an attachment out of a mail program
    /// (Windows' "virtual files"). Read in full when the drop happens, and
    /// only when the drag has no `paths`, which are the same files then. On
    /// Wayland and X11, this is an image the source offers by its type
    /// (`image/png` first) or raw bytes (`application/octet-stream`).
    pub files: Vec<DraggedFile>,
    /// Addresses the drag carries that aren't local files: a link, or an
    /// image, dragged out of a web browser. As the source gave them —
    /// `https:`, `data:` and so on. On Windows, text dragged in counts when it
    /// is nothing but an `http:`, `https:` or `data:` address.
    pub urls: Vec<String>,
}

/// A file a drag carries by its contents: see [`DragData::files`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DraggedFile {
    /// The file's name, as the source suggests it. Without a directory, but
    /// not necessarily safe to use as a path: check it before saving to it.
    /// On Wayland and X11 a source rarely suggests one, and the name is what
    /// the drag's address ends in, else `image` or `file`, with the extension
    /// of the image type the contents were read as: a browser hands an image
    /// over as a PNG whatever it was.
    pub name: String,
    pub contents: Vec<u8>,
}

/// What a drop does with what a drag carries, as the drag's source and the
/// spot under the pointer agree on it while the drag moves: see
/// [`EventCtx::start_drag_offering`] and [`EventCtx::accept_drop_as`]. Only
/// Wayland passes the choice between the two applications, and the
/// compositor's drag cursor shows it there; elsewhere every drop is a copy.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DropAction {
    /// The target copies what the drag carries.
    Copy,
    /// The target moves it: a file manager moves the files themselves.
    Move,
    /// The target asks, or does something of its own — the action for a drop
    /// that is neither a copy nor a move, a link, say.
    Ask,
}

impl DragData {
    /// A payload carrying the given file paths.
    pub fn from_paths(paths: impl IntoIterator<Item = PathBuf>) -> Self {
        Self {
            paths: paths.into_iter().collect(),
            ..Self::default()
        }
    }

    /// A payload carrying the given files by their contents.
    pub fn from_files(files: impl IntoIterator<Item = DraggedFile>) -> Self {
        Self {
            files: files.into_iter().collect(),
            ..Self::default()
        }
    }

    /// A payload carrying the given addresses.
    pub fn from_urls(urls: impl IntoIterator<Item = String>) -> Self {
        Self {
            urls: urls.into_iter().collect(),
            ..Self::default()
        }
    }

    /// `true` when the drag resolved to at least one file path.
    pub fn has_paths(&self) -> bool {
        !self.paths.is_empty()
    }

    /// `true` when the drag carries nothing the backend could read.
    pub fn is_empty(&self) -> bool {
        self.paths.is_empty() && self.files.is_empty() && self.urls.is_empty()
    }
}

/// Note: [`Event`] is `Clone` but **not** `Copy` — the drag variants carry a
/// [`DragData`] (which owns a `Vec`). Dispatch always passes `&Event`, so this
/// costs nothing on the hot path; only a widget that wants to *keep* a dropped
/// payload pays for the clone.
#[derive(Clone, Debug)]
pub enum Event {
    PointerMove {
        pos: Point,
    },
    PointerDown {
        pos: Point,
        button: MouseButton,
        /// Keyboard modifiers held at the moment of the press. Carried so a
        /// widget can distinguish a plain click from Ctrl/Shift+click — e.g. a
        /// multi-selection [`List`](crate::widgets::List) toggles on
        /// Ctrl/Cmd+click and range-selects on Shift+click. Mirrors the
        /// `modifiers` already on [`Event::KeyDown`].
        modifiers: Modifiers,
    },
    PointerUp {
        pos: Point,
        button: MouseButton,
        /// Keyboard modifiers held at the moment of the release. See
        /// [`Event::PointerDown::modifiers`].
        modifiers: Modifiers,
    },
    PointerLeave,
    /// The mouse wheel turned or a trackpad scroll gesture moved. `delta` is
    /// measured in document *lines*, and positive values scroll toward the end
    /// of the content — down for `delta_y`, right for `delta_x` — the same
    /// direction a [`ScrollBar`](crate::widgets::ScrollBar)'s value grows. One
    /// wheel notch is three lines; trackpad pixel deltas are converted to a
    /// fractional line count, which is why the fields are `f32`. `pos` is the
    /// cursor's position when the wheel turned, so a container can route the
    /// gesture to the widget under the pointer.
    Scroll {
        pos: Point,
        delta_x: f32,
        delta_y: f32,
    },
    /// A drag carrying droppable content entered the window over `pos`. A drop
    /// target highlights itself here. The payload itself arrives with
    /// [`Event::Drop`] — not here — because the platforms only let us read it
    /// reliably once the user actually drops (reading mid-hover can block on a
    /// source that withholds the data until then). `pos` is the pointer
    /// location in logical pixels; on Wayland, Windows and X11 it is exact, on
    /// macOS it is best-effort — winit reports no cursor coordinates during a
    /// file drag, so it reflects the last in-window pointer position.
    DragEnter {
        pos: Point,
    },
    /// The drag moved to `pos` while still inside the window. Routed to the
    /// widget under the cursor, so dragging across widgets hands the highlight
    /// from one drop target to the next. The Wayland, Windows and X11 backends
    /// track the pointer during a drag and emit this; on macOS a drag goes
    /// straight from [`Event::DragEnter`] to [`Event::Drop`].
    DragMove {
        pos: Point,
    },
    /// The drag left the window, or was cancelled, without dropping. Like
    /// [`Event::PointerLeave`] it carries no position and is broadcast to every
    /// widget so any drop target can clear its highlight.
    DragLeave,
    /// The content was released over `pos`. This is where the payload (see
    /// [`DragData`]) is consumed — e.g. open the dropped file. Routed to the
    /// widget under the cursor exactly like [`Event::PointerUp`].
    Drop {
        pos: Point,
        data: DragData,
    },
    KeyDown {
        key: Key,
        modifiers: Modifiers,
    },
    KeyUp {
        key: Key,
        modifiers: Modifiers,
    },
    /// A character produced by the user's keyboard. Backspace, arrow keys etc.
    /// arrive as `KeyDown` only; this event is for inserting visible text.
    Char {
        ch: char,
        modifiers: Modifiers,
    },
    /// Text from an input method — a dead-key sequence on macOS, a Chinese,
    /// Japanese or Korean IME, a Wayland input method — on its way into the
    /// focused widget: see [`Ime`]. Routed to the focused widget like
    /// [`Event::Char`], and only ever sent while a widget asks for it with
    /// [`EventCtx::set_ime_area`].
    Ime(Ime),
    /// The app got the keyboard (`focused: true`), or lost it to another app
    /// or window (`false`): sent when none of its windows — the main one, a
    /// menu, a dialog — has had it and now one has, or the other way round,
    /// not when it passes between them. Like [`Event::PointerLeave`] it is
    /// broadcast to every widget. The widget with the keyboard focus keeps it
    /// — it gets the keys again once the app has the keyboard back — but may
    /// stop blinking its caret, say, or commit what is being edited.
    WindowFocus {
        focused: bool,
    },
    /// Periodic animation tick, fired by the runtime at roughly 60 Hz while
    /// any widget in the tree returns `wants_ticks() == true`.
    Tick,
}

/// What an input method (IME) has for the focused widget: see [`Event::Ime`].
///
/// Some text takes more than one keystroke to type. A dead key puts an accent
/// up and waits for the letter to put it on (`´` then `e` for `é`), a Japanese
/// or Chinese input method turns a run of Latin letters into the characters
/// they spell, picked from a list. While that is going on, the text being
/// composed — the *preedit* — is shown at the caret but is not part of the
/// text yet; when the user is done, the input method *commits* the final text.
///
/// A widget that takes text input says so with [`EventCtx::set_ime_area`], and
/// only then does the runtime let the platform's input method at the keyboard.
/// Typing then reaches it two ways, and each character exactly one of them:
///
/// * Keys that type their text straight away — plain letters, digits, Space,
///   Option-typed symbols on a Mac — arrive as [`Event::Char`], as they do
///   without an input method.
/// * Text that was composed arrives as [`Ime::Commit`], with
///   [`Ime::Preedit`] showing it along the way. A dead-key `´` followed by
///   `e` is a `Preedit` of `"´"`, then `Commit("é")` — no `Char` for either key.
///
/// While something is being composed, the keys the input method takes for
/// itself — Backspace and the arrows within a preedit, Enter or Space to pick
/// a candidate — don't reach the widget as [`Event::KeyDown`] either; once
/// nothing is, shortcuts and editing keys arrive as `KeyDown` as always.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ime {
    /// Composition in progress: show `text` at the caret, provisionally
    /// (underlined), replacing any previous preedit — it is not part of the
    /// text yet. Empty text means the composition was cleared or cancelled.
    /// `cursor` is the byte range within `text` the input method wants
    /// highlighted, or its caret where the range is empty; `None` hides the
    /// caret.
    ///
    /// The runtime may send the composition it knows of again, unchanged — an
    /// empty one when nothing is being composed — to ask the focused widget
    /// whether it still takes text after something may have moved the focus
    /// (see [`EventCtx::set_ime_area`]). So handle it idempotently: the same
    /// preedit twice is no change.
    Preedit {
        text: String,
        cursor: Option<(usize, usize)>,
    },
    /// Final text to insert at the caret, replacing the selection, ending the
    /// composition: the preedit is gone. Insert it as if it had been typed.
    Commit(String),
}

impl Event {
    pub fn position(&self) -> Option<Point> {
        match self {
            Event::PointerMove { pos }
            | Event::PointerDown { pos, .. }
            | Event::PointerUp { pos, .. }
            | Event::Scroll { pos, .. }
            | Event::DragEnter { pos, .. }
            | Event::DragMove { pos, .. }
            | Event::Drop { pos, .. } => Some(*pos),
            _ => None,
        }
    }

    /// `true` for the events that go to the widget holding the keyboard focus
    /// rather than the one under the pointer: [`Event::KeyDown`],
    /// [`Event::KeyUp`], [`Event::Char`] and [`Event::Ime`].
    pub fn is_keyboard(&self) -> bool {
        matches!(
            self,
            Event::KeyDown { .. } | Event::KeyUp { .. } | Event::Char { .. } | Event::Ime(_)
        )
    }
}

/// The shape the mouse pointer takes while it rests over a widget.
///
/// A widget asks for one with [`EventCtx::set_cursor`] while handling a pointer
/// event; the runtime maps it onto the platform's cursor — a `wp_cursor_shape`
/// request on Wayland, a `CursorIcon` on the winit backends (X11 / Windows /
/// macOS). The names follow the CSS / freedesktop cursor vocabulary the two
/// platforms share, so every variant has a native equivalent on each. A
/// compositor that supplies no themed cursor for a given shape falls back to
/// its own default; nothing here can fail.
///
/// The default everywhere is [`Cursor::Default`] — the arrow. A widget that
/// never calls [`EventCtx::set_cursor`] keeps it, which is why plain content
/// (labels, panels) needs no cursor code at all.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cursor {
    /// The normal arrow — every widget's pointer unless it asks otherwise.
    #[default]
    Default,
    /// Pointing hand / "finger": the thing under the pointer can be clicked or
    /// activated, like a link (CSS `pointer`). The built-in buttons and
    /// checkboxes keep the arrow, as Windows 3.1's did.
    Hand,
    /// I-beam / vertical text bar: text here can be placed-into, selected, or
    /// edited. [`TextInput`](crate::widgets::TextInput) and
    /// [`TextEditor`](crate::widgets::TextEditor) use it.
    Text,
    /// Sideways I-beam, for text laid out vertically.
    VerticalText,
    /// Precise crosshair, for picking an exact point (drawing, color-picking).
    Crosshair,
    /// Four-way arrow — the element under the pointer can be moved.
    Move,
    /// Open hand: something here can be grabbed and dragged.
    Grab,
    /// Closed hand: a grab / drag is in progress.
    Grabbing,
    /// "No" circle — the attempted action is not allowed here.
    NotAllowed,
    /// Like [`Cursor::NotAllowed`], but specifically "a drop won't land here".
    NoDrop,
    /// A copy will be made — the usual drag-with-modifier feedback.
    Copy,
    /// An alias / shortcut will be created, rather than a copy or a move.
    Alias,
    /// A context menu is available for the element under the pointer.
    ContextMenu,
    /// Help is available — the arrow gains a question mark.
    Help,
    /// The program is busy but still interactive (arrow + spinner).
    Progress,
    /// The program is busy and not accepting input (hourglass / watch).
    Wait,
    /// A table / grid cell can be selected.
    Cell,
    /// Something under the pointer can be zoomed in,
    ZoomIn,
    /// …or zoomed out.
    ZoomOut,
    /// Scroll in any direction — the middle-button autoscroll anchor.
    AllScroll,
    /// Resize a column boundary (a vertical splitter): a left-right bar.
    ColResize,
    /// Resize a row boundary (a horizontal splitter): an up-down bar.
    RowResize,
    /// Bidirectional east-west resize handle.
    EwResize,
    /// Bidirectional north-south resize handle.
    NsResize,
    /// Bidirectional resize along the ↗↙ diagonal.
    NeswResize,
    /// Bidirectional resize along the ↖↘ diagonal.
    NwseResize,
}

/// Capabilities granted to a widget while it handles an event.
///
/// Widgets do not mutate the runtime directly: they set request flags here, and
/// the runtime applies them after dispatch completes.
pub struct EventCtx {
    pub(crate) paint_requested: bool,
    /// The rectangles widgets reported with [`Self::request_paint_rect`].
    /// Moot once `paint_requested` is set, which repaints everything.
    pub(crate) damage: Damage,
    /// Set when a widget ran an app's handler — see [`Self::note_handler_ran`].
    pub(crate) handler_ran: bool,
    /// How many edits of bound controls ended — see [`Self::note_commit`].
    pub(crate) commits: u64,
    /// Set by [`Self::request_layout`].
    pub(crate) layout_requested: bool,
    pub(crate) close_requested: bool,
    pub(crate) focus_requested: bool,
    pub(crate) focus_released: bool,
    /// A widget took the focus in this dispatch, by asking or being handed it
    /// by its container: every container on the way back up makes the branch
    /// it is in its focused one.
    pub(crate) focus_entered: bool,
    /// Set by a widget that has fully handled an event and wants to stop
    /// further routing. Parent containers check it after each dispatch
    /// step (accelerator pass, focused dispatch, …) and bail out so the
    /// event doesn't trigger a second action elsewhere in the tree.
    pub(crate) consumed: bool,
    /// Set by content inside a modal dialog to ask its host to close. The
    /// hosting [`Modal`](crate::widgets::Modal) observes this after forwarding
    /// an event to its content, runs its handlers, and tears the dialog down.
    pub(crate) dismiss_requested: bool,
    pub(crate) close_request: Option<CloseRequest>,
    /// What [`Self::request_accept_with`] accepts the dialog with, for the
    /// [`DialogFrame`](crate::DialogFrame) the event is in to take.
    pub(crate) accept_value: Option<Box<dyn std::any::Any>>,
    /// What [`Self::set_dialog_error`] shows, for the
    /// [`DialogFrame`](crate::DialogFrame) the event is in to take.
    pub(crate) dialog_error: Option<String>,
    /// Set when a widget calls [`Self::request_window_size`] to ask the runtime
    /// to resize the window. Applied after dispatch, alongside the other
    /// requests. The window's size is the app's to choose (unlike the scale
    /// factor, which only the OS sets).
    pub(crate) resize_request: Option<Size>,
    /// Set when a widget calls [`Self::start_drag`] to begin dragging content
    /// out of the window, along with the drop actions the drag offers.
    /// Consumed by the backend after dispatch, which turns it into a real OS
    /// drag. Only the Wayland backend acts on it (see the method docs); the
    /// winit backends drop it.
    pub(crate) drag_request: Option<(DragData, Vec<DropAction>)>,
    /// Set when a widget calls [`Self::accept_drop`] or
    /// [`Self::accept_drop_as`] while handling an incoming
    /// [`Event::DragEnter`] / [`Event::DragMove`] to say it will take a drop at
    /// this position, and what the drop would do. The Wayland backend, and
    /// saudade's own drop targets on Windows and X11, read it after dispatch to
    /// accept or reject the drag, so the source app learns whether this is a
    /// valid drop target.
    pub(crate) accepted_drop: Option<DropAction>,
    /// Whether a drag this window started is still going, filled in by the
    /// runtime — see [`Self::is_dragging_out`].
    pub(crate) dragging_out: bool,
    /// Set by a widget that has fully handled a key press and wants the runtime
    /// to drop the rest of it — see [`Self::swallow_key_until_release`].
    pub(crate) swallow_key: bool,
    /// Set by a widget that wants the runtime to deliver at least one more
    /// [`Event::Tick`] soon — see [`Self::request_tick`].
    pub(crate) tick_requested: bool,
    /// The earliest moment a widget asked for an [`Event::Tick`] at — see
    /// [`Self::request_tick_at`].
    pub(crate) tick_at: Option<Instant>,
    /// Where the main window sits on the desktop, filled in by the runtime —
    /// see [`Self::window_position`].
    pub(crate) window_position: Option<Point>,
    /// Set by a mnemonic-bearing widget (e.g. a [`FocusLabel`](crate::widgets::FocusLabel))
    /// whose accelerator was just matched, asking its parent container to move
    /// keyboard focus to the *next focusable sibling* after it. The container
    /// acts on it right after the accelerator dispatch. See
    /// [`Self::request_focus_next`].
    pub(crate) focus_next_requested: bool,
    /// The pointer shape a widget asked for via [`Self::set_cursor`] while
    /// handling this event, or `None` if none did. After dispatching a pointer
    /// *move*, the runtime applies it to the window — falling back to
    /// [`Cursor::Default`] when it's `None` — so the shape always reflects the
    /// widget the pointer currently rests over.
    pub(crate) cursor_request: Option<Cursor>,
    /// Whether the window was fullscreen when this dispatch began, filled in by
    /// the runtime — see [`Self::is_fullscreen`].
    pub(crate) fullscreen: bool,
    /// Set when a widget calls [`Self::set_fullscreen`] (or
    /// [`Self::toggle_fullscreen`]): the state the window should be in once the
    /// dispatch is over. Applied by the runtime alongside the other requests.
    pub(crate) fullscreen_request: Option<bool>,
    /// The modifier keys held when this dispatch began, filled in by the
    /// runtime — see [`Self::modifiers`].
    pub(crate) modifiers: Modifiers,
    /// Set when a widget calls [`Self::set_window_title`]: the title the main
    /// window should carry once the dispatch is over. Applied by the runtime
    /// alongside the other requests.
    pub(crate) title_request: Option<String>,
    /// Where the caret of a widget that takes text input sits, set when it
    /// calls [`Self::set_ime_area`] — what keeps the input method enabled.
    pub(crate) ime_area: Option<Rect>,
    /// The edit command a menu item asked the focused widget to carry out —
    /// see [`Self::request_edit`].
    pub(crate) edit_request: Option<EditCommand>,
}

impl EventCtx {
    pub(crate) fn new() -> Self {
        Self {
            paint_requested: false,
            damage: Damage::NONE,
            handler_ran: false,
            commits: 0,
            layout_requested: false,
            close_requested: false,
            focus_requested: false,
            focus_released: false,
            focus_entered: false,
            consumed: false,
            dismiss_requested: false,
            close_request: None,
            accept_value: None,
            dialog_error: None,
            resize_request: None,
            drag_request: None,
            accepted_drop: None,
            dragging_out: false,
            swallow_key: false,
            tick_requested: false,
            tick_at: None,
            window_position: None,
            focus_next_requested: false,
            cursor_request: None,
            fullscreen: false,
            fullscreen_request: None,
            modifiers: Modifiers::default(),
            title_request: None,
            ime_area: None,
            edit_request: None,
        }
    }

    /// A context for a dispatch into a window whose fullscreen state is
    /// `fullscreen`.
    pub(crate) fn with_fullscreen(fullscreen: bool) -> Self {
        Self {
            fullscreen,
            ..Self::new()
        }
    }

    /// Have the widget with the keyboard focus carry out `command` — cut what
    /// is selected in the focused field, say — once the handler is done: what
    /// a menu item made by [`MenuItem::edit`](crate::MenuItem::edit) does.
    pub fn request_edit(&mut self, command: EditCommand) {
        self.edit_request = Some(command);
    }

    /// Returns `true` if a widget has called [`Self::consume_event`] during
    /// this dispatch. Used by parent containers to decide whether to keep
    /// routing the event.
    pub fn is_consumed(&self) -> bool {
        self.consumed
    }

    /// Mark the current event as handled. Parent containers stop routing
    /// once they see this flag, so the same keystroke doesn't fire two
    /// actions (e.g., a default button's Enter accelerator stopping the
    /// focused list from also reacting to the keypress).
    pub fn consume_event(&mut self) {
        self.consumed = true;
    }

    /// Ask the runtime to discard the remainder of the current key press: any
    /// text (`Char`) it still produces *and* every later event for the same
    /// key — autorepeats and the release — up to and including that release.
    ///
    /// Unlike [`Self::consume_event`], which only stops routing *this* event,
    /// this reaches across the separate `KeyDown` / `Char` / `KeyUp` events a
    /// single press generates. A menu item fired by its mnemonic uses it: the
    /// keystroke that picked the item must not also land in whatever the item
    /// opens on the spot — e.g. the freshly focused field of a dialog — which
    /// otherwise receives the trailing `Char` and types the letter.
    pub fn swallow_key_until_release(&mut self) {
        self.swallow_key = true;
    }

    /// Mark the window dirty so the runtime repaints on the next idle tick.
    ///
    /// The whole window is repainted. A widget whose change stays inside a
    /// known rectangle can say so with [`Self::request_paint_rect`] instead,
    /// which is much cheaper on a large window.
    pub fn request_paint(&mut self) {
        self.paint_requested = true;
    }

    /// Repaint only `rect`, in the same logical coordinates as the widget's
    /// bounds.
    ///
    /// Use it for a change that shows nowhere else — a caret blinking, a
    /// button pressed in, text typed into a field — and pass a rectangle that
    /// holds everything the change touches, including any frame or focus ring
    /// drawn outside the widget. Anything else on screen keeps the pixels it
    /// had, so a change that also shows elsewhere needs a repaint there, too:
    /// [`Self::request_paint`] for a layout that moves, say. Another widget
    /// that shows the value asks for its own repaint as it is told of it —
    /// the built-in widgets' setters do — through its
    /// [`Redraw`](crate::Redraw) handle.
    ///
    /// The widget tree is painted as usual, clipped to the damage: `paint`
    /// needn't know which part was asked for. Several calls in one event add
    /// up, and a [`Self::request_paint`] anywhere in it repaints everything.
    ///
    /// A widget that hands an event to a child and changes something of its
    /// own on the way — moves its focus, updates a count it shows — must ask
    /// for that repaint itself: the child's damage covers only the child.
    /// `TextInput`, `TextEditor`, `Button`, `List`, `Dropdown`, `Checkbox`
    /// and `ScrollBar` ask for this little for most events.
    /// `SAUDADE_CHECK_DAMAGE=1` reports what a repaint missed, live
    /// and in tests through [`MockBackend`](crate::mock::MockBackend).
    pub fn request_paint_rect(&mut self, rect: Rect) {
        self.damage.add(rect);
    }

    /// Note that the widget has just run a handler of the app's —
    /// `Button::on_click`, `TextInput::on_change` and the like — which may
    /// have changed anything.
    ///
    /// The built-in widgets call this around every handler they run. It
    /// changes nothing unless the app asked for
    /// [`App::with_repaint_after_handlers`](crate::App::with_repaint_after_handlers),
    /// which repaints the whole window after it, as saudade always did before
    /// widgets could ask for less. A widget of your own that runs handlers can
    /// call it too.
    pub fn note_handler_ran(&mut self) {
        self.handler_ran = true;
    }

    /// Lay the window out again after this event, and repaint it: for a
    /// widget whose size changed, or that was shown or hidden, so its
    /// container gives the others the room it takes or leaves.
    pub fn request_layout(&mut self) {
        self.layout_requested = true;
    }

    /// Note that the user finished an edit of a bound control, which an
    /// [`on_commit`](crate::WidgetExt::on_commit) around it hears.
    pub(crate) fn note_commit(&mut self) {
        self.commits += 1;
    }

    /// What this dispatch asked to have repainted: everything after
    /// [`Self::request_paint`], else the rectangles given to
    /// [`Self::request_paint_rect`].
    pub fn damage(&self) -> Damage {
        if self.paint_requested {
            Damage::FULL
        } else {
            self.damage
        }
    }

    /// Ask the runtime to deliver at least one more [`Event::Tick`] soon.
    ///
    /// This is the *push* counterpart to [`Widget::wants_ticks`](crate::Widget::wants_ticks):
    /// where `wants_ticks` is a steady-state flag the runtime *pulls* by walking
    /// the widget tree (so every container in the path must forward it), this
    /// request rides the shared `EventCtx` straight back to the runtime — no
    /// ancestor has to know or forward anything, exactly like
    /// [`Self::request_paint`]. A widget buried under custom wrappers can thus
    /// drive an animation without its parents cooperating.
    ///
    /// It is one-shot: it guarantees the *next* tick, not a stream. A widget
    /// that needs continuous ticks (e.g. a scrollbar auto-repeating while its
    /// arrow button is held) simply calls this again each time it handles a
    /// [`Event::Tick`], for as long as it still needs them; the moment it stops
    /// re-requesting, the ticks wind down on their own.
    pub fn request_tick(&mut self) {
        self.tick_requested = true;
    }

    /// Ask the runtime to deliver an [`Event::Tick`] once `deadline` has
    /// come, even though nothing else happens until then.
    ///
    /// This is a timer: the runtime sleeps until the earliest deadline any
    /// widget asked for and wakes up to dispatch one `Tick` then, so a caret
    /// can blink at its own pace, an autosave can wait out a pause in the
    /// typing, or a clock can step once a second — all without keeping the
    /// ~60 Hz tick stream of [`Widget::wants_ticks`](crate::Widget::wants_ticks)
    /// running, and the process asleep in between. Like any tick it goes to the
    /// whole tree, so a widget keeps its own deadline and checks it when a tick
    /// arrives; a tick can come early, for another widget's deadline, and
    /// asking again for a deadline that is still pending costs nothing.
    ///
    /// It is one-shot: a widget that wants to be woken again asks again, from
    /// that tick. A deadline already past is due right away.
    ///
    /// ```no_run
    /// # use saudade::*;
    /// # use std::time::{Duration, Instant};
    /// # struct Clock { next: Instant }
    /// # impl Clock {
    /// fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
    ///     if let Event::Tick = event
    ///         && Instant::now() >= self.next
    ///     {
    ///         self.next = Instant::now() + Duration::from_secs(1);
    ///         ctx.request_paint();
    ///     }
    ///     ctx.request_tick_at(self.next);
    /// }
    /// # }
    /// ```
    pub fn request_tick_at(&mut self, deadline: Instant) {
        self.tick_at = Some(match self.tick_at {
            Some(earlier) => earlier.min(deadline),
            None => deadline,
        });
    }

    /// [`Self::request_tick_at`] `delay` from now.
    pub fn request_tick_after(&mut self, delay: Duration) {
        self.request_tick_at(Instant::now() + delay);
    }

    /// Where the main window's top-left corner sits on the desktop, in the
    /// platform's own logical coordinates — points on macOS, and pixels at the
    /// window's scale factor elsewhere. That is the unit
    /// [`WindowConfig::with_position`](crate::WindowConfig::with_position) takes, so an
    /// app can remember where its window was and open it there next time.
    ///
    /// `None` on Wayland, where a window never learns where it is, and in
    /// dispatches the runtime makes outside any window (a test's
    /// `MockBackend`).
    pub fn window_position(&self) -> Option<Point> {
        self.window_position
    }

    /// Ask the runtime to close the window after this dispatch completes.
    pub fn close(&mut self) {
        self.close_requested = true;
    }

    /// `true` if a widget called [`Self::request_focus`] during this dispatch.
    /// Custom container widgets (outside saudade) read this after forwarding
    /// an event to a child to learn the child wants focus, then call
    /// [`Self::clear_focus_flags`] and move focus to it — the same protocol the
    /// built-in `Container` / `Column` use internally.
    pub fn is_focus_requested(&self) -> bool {
        self.focus_requested
    }

    /// `true` if a widget called [`Self::release_focus`] during this dispatch.
    pub fn is_focus_released(&self) -> bool {
        self.focus_released
    }

    /// Reset both focus-change flags after a custom container has acted on
    /// them. The containers around it still learn that the focus moved into
    /// it, and route the keyboard its way.
    pub fn clear_focus_flags(&mut self) {
        self.focus_requested = false;
        self.focus_released = false;
    }

    /// The widget asks to become the keyboard-focused widget. Parent
    /// containers observe this flag during pointer dispatch and route
    /// subsequent keyboard events here.
    pub fn request_focus(&mut self) {
        self.focus_requested = true;
        self.focus_released = false;
        self.focus_entered = true;
    }

    /// The widget asks to drop keyboard focus. Useful when an editor wants
    /// the window to stop sending it characters.
    pub fn release_focus(&mut self) {
        self.focus_released = true;
        self.focus_requested = false;
        self.focus_entered = false;
    }

    /// A mnemonic-bearing widget (typically a
    /// [`FocusLabel`](crate::widgets::FocusLabel)) asks its parent container to
    /// move keyboard focus to the *next focusable sibling* after it — the
    /// classic buddy-label behaviour, where `"Last &name:"` hands focus to the
    /// text field that follows it. Call this from the widget's `event` handler
    /// when its accelerator letter is pressed; the container performs the move
    /// once dispatch unwinds. The requesting widget needs no knowledge of its
    /// own position in the tree.
    pub fn request_focus_next(&mut self) {
        self.focus_next_requested = true;
    }

    /// `true` if a widget called [`Self::request_focus_next`] during this
    /// dispatch. Read by container widgets — including custom ones outside
    /// saudade — to learn a buddy label's accelerator was matched, so they can
    /// move focus to the next focusable child after the requester.
    pub fn is_focus_next_requested(&self) -> bool {
        self.focus_next_requested
    }

    /// Content inside a modal dialog calls this to ask the hosting
    /// [`Modal`](crate::widgets::Modal) to close — e.g. from an OK / Close
    /// button's `on_click`. The modal runs its `on_dismiss` handler and
    /// dismisses after the current event finishes dispatching.
    pub fn request_dismiss(&mut self) {
        self.dismiss_requested = true;
        self.close_request = Some(CloseRequest::Dismiss);
    }

    /// Content inside a modal dialog calls this to accept and close — e.g.
    /// from an OK button's `on_click`. Runs `on_accept`, `on_close(Accepted)`,
    /// and `on_dismiss` without running `on_cancel`.
    pub fn request_accept(&mut self) {
        self.dismiss_requested = true;
        self.close_request = Some(CloseRequest::Accept);
    }

    /// Accept and close the dialog the event is in with `value`, which its
    /// [`DialogFrame<T>`](crate::DialogFrame) hands to
    /// [`ModalHandle::on_accept`](crate::ModalHandle::on_accept) — from a
    /// handler of the dialog's content, such as a list's activation:
    ///
    /// ```
    /// # use saudade::*;
    /// let sizes = List::new(Rect::sized(120, 80))
    ///     .with_items(vec!["8".into(), "10".into(), "12".into()])
    ///     .on_activate(|list, cx, row| match list.items()[row].label.parse::<u32>() {
    ///         Ok(size) => cx.request_accept_with(size),
    ///         Err(_) => cx.set_dialog_error("That's no size."),
    ///     });
    /// dialogs::show_dialog("Size", DialogFrame::submit(sizes, |_| Err("Pick a size.".into())))
    ///     .on_accept(|_, size: u32| println!("{size}"));
    /// ```
    ///
    /// `T` has to be the frame's: a value of another type is a mistake, and
    /// leaves the dialog without a result.
    pub fn request_accept_with<T: 'static>(&mut self, value: T) {
        self.accept_value = Some(Box::new(value));
        self.request_accept();
    }

    /// Show `msg` in the error line of the [`DialogFrame`](crate::DialogFrame)
    /// the event is in, keeping the dialog open; an empty one clears it.
    pub fn set_dialog_error(&mut self, msg: impl Into<String>) {
        self.dialog_error = Some(msg.into());
    }

    /// Content inside a modal dialog calls this to cancel and close — e.g.
    /// from a Cancel button's `on_click`. Runs the content's `on_cancel`,
    /// `on_cancel`, `on_close(Cancelled)`, and `on_dismiss`, just like Escape.
    pub fn request_cancel(&mut self) {
        self.dismiss_requested = true;
        self.close_request = Some(CloseRequest::Cancel);
    }

    /// `true` if a widget called [`Self::request_dismiss`],
    /// [`Self::request_accept`], or [`Self::request_cancel`] during this
    /// dispatch. Read by [`Modal`](crate::widgets::Modal) after forwarding an
    /// event to its content.
    pub fn is_dismiss_requested(&self) -> bool {
        self.dismiss_requested
    }

    pub(crate) fn take_close_request(&mut self) -> Option<CloseRequest> {
        self.dismiss_requested = false;
        self.close_request.take()
    }

    /// Show a message box with an info icon, `message` and an OK button,
    /// once the current event is handled — from any handler, with no
    /// [`Dialog`](crate::Dialog) of the app's own:
    ///
    /// ```
    /// # use saudade::*;
    /// let book = Button::fit("Book").on_click(|_, cx| {
    ///     cx.show_info("Flight booked", "You have booked a one-way flight.");
    /// });
    /// ```
    ///
    /// The box is a window of its own, modal to the windows beneath it, which
    /// OK, Enter, Space, Escape and its close button close. It opens over
    /// whatever dialogs are open, but a box asked for while another message
    /// or confirmation box is on top waits its turn — see
    /// [`dialogs`](crate::dialogs), which also opens boxes where there is no
    /// handler. The [`DialogHandle`] it hands back sets what runs when it
    /// closes, and shows a widget under the message with
    /// [`with_details`](DialogHandle::with_details).
    pub fn show_info(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> DialogHandle {
        dialogs::show_info(title, message)
    }

    /// [`Self::show_info`] with a warning icon.
    pub fn show_warning(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> DialogHandle {
        dialogs::show_warning(title, message)
    }

    /// [`Self::show_info`] with an error icon.
    pub fn show_error(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> DialogHandle {
        dialogs::show_error(title, message)
    }

    /// [`Self::show_info`] with the icon `icon` — or none, with
    /// [`DialogIcon::None`].
    pub fn show_message(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        icon: DialogIcon,
    ) -> DialogHandle {
        dialogs::show_message(title, message, icon)
    }

    /// Ask before doing something consequential: a box with `message`, a
    /// warning icon, a button labeled `affirm` that runs `on_confirm`, and
    /// Cancel — the box [`Dialog::show_confirm`](crate::Dialog::show_confirm)
    /// shows, shown as [`Self::show_info`] shows its own.
    ///
    /// ```
    /// # use saudade::*;
    /// let delete = Button::fit("Delete").on_click(|_, cx| {
    ///     cx.show_confirm("Delete", "Delete the selected file?", "Delete", |cx| {
    ///         cx.show_info("Deleted", "The file is gone.");
    ///     });
    /// });
    /// ```
    ///
    /// Cancel, Enter, Escape and the close button close the box without
    /// running `on_confirm`, and run [`ConfirmHandle::on_cancel`] instead.
    /// For more than one action — "Save", "Don't Save", "Cancel" — see
    /// [`show_choice`](Self::show_choice).
    pub fn show_confirm(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        affirm: impl Into<String>,
        on_confirm: impl FnMut(&mut EventCtx) + 'static,
    ) -> ConfirmHandle {
        dialogs::show_confirm(title, message, affirm, on_confirm)
    }

    /// Ask the user to choose: a box with `message`, a warning icon, a button
    /// for each [`with_choice`](ChoiceHandle::with_choice), and Cancel.
    /// [`on_accept`](ChoiceHandle::on_accept) hears which was chosen — one
    /// handler and a `match`, however many choices there are:
    ///
    /// ```
    /// # use saudade::*;
    /// #[derive(Clone, Copy)]
    /// enum Close { Save, Discard }
    ///
    /// let close = Button::fit("&Close").on_click(|_, cx| {
    ///     cx.show_choice("Close", "Save the changes to “Notes”?")
    ///         .with_choice(Close::Save, "&Save")
    ///         .with_choice(Close::Discard, "Do&n't Save")
    ///         .with_default_button(0)
    ///         .on_accept(|cx, choice| {
    ///             match choice {
    ///                 Close::Save => cx.show_info("Saved", "The notes are saved."),
    ///                 Close::Discard => cx.show_info("Discarded", "The changes are gone."),
    ///             };
    ///         })
    ///         .on_cancel(|_| { /* keep editing */ });
    /// });
    /// ```
    ///
    /// Cancel is the default button unless
    /// [`with_default_button`](ChoiceHandle::with_default_button) makes
    /// another one so.
    pub fn show_choice<C: 'static>(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> ChoiceHandle<C> {
        dialogs::show_choice(title, message)
    }

    /// Open a dialog of the app's own: `content` in a window titled `title`,
    /// modal to the windows beneath it, once the current event is handled.
    ///
    /// ```
    /// # use saudade::*;
    /// let diameter = shared(30);
    /// let adjust = Button::fit("Adjust…").on_click(clone!(diameter, move |_, cx| {
    ///     let slider = Slider::fit(4, 160)
    ///         .with_value(diameter.get())
    ///         .on_change(clone!(diameter, move |_, _, d| diameter.set(d)));
    ///     let ok = Button::fit("OK")
    ///         .with_default(true)
    ///         .on_click(|_, cx| cx.request_dismiss());
    ///     let body = Column::new().with_padding(16).with_spacing(12).add(slider).add(ok);
    ///     cx.show_modal("Adjust Diameter", body)
    ///         .on_close(|_, _| { /* the diameter is final: one undo step */ });
    /// }));
    /// ```
    ///
    /// The dialog is as big as `content` — see [`Modal`](crate::Modal) for
    /// what that takes — unless [`DialogHandle::with_size`] says otherwise.
    /// `content` closes it with [`Self::request_dismiss`], from an OK or
    /// Close button; Escape and the window's close button cancel it, after
    /// the content's [`on_cancel`](Widget::on_cancel) has had the chance to
    /// take back what it changed. [`DialogHandle::on_close`] runs however it
    /// closed, [`DialogHandle::on_cancel`] when it was cancelled.
    ///
    /// A dialog opened from a dialog — its content's handler asked for it —
    /// is that dialog's own, as an overlay in its content would be: it opens
    /// over it, centered on it, and is cancelled when it closes, and the one
    /// beneath gets the input back when it closes itself. One the app's root
    /// asks for is the root's. What the content
    /// changes reaches the rest of the app the way any handler's changes do,
    /// through the [`Shared`](crate::Shared) values its handlers captured.
    /// The widget that opened it doesn't see the event that closes it — the
    /// dialog takes it — so a widget showing what the dialog changed learns of
    /// it in [`on_close`](DialogHandle::on_close), or pulls it with
    /// [`update_with`](crate::WidgetExt::update_with), which runs after
    /// whichever event changed it.
    pub fn show_modal(
        &mut self,
        title: impl Into<String>,
        content: impl Widget + 'static,
    ) -> ModalHandle {
        dialogs::show_modal(title, content)
    }

    /// Open a [`DialogFrame`](crate::DialogFrame) in a modal window titled
    /// `title`, delivering the frame's validated result `T` straight to
    /// [`ModalHandle::on_accept`].
    ///
    /// ```
    /// # use saudade::*;
    /// let rename = Button::fit("Rename…").on_click(|_, cx| {
    ///     let name = TextInput::new(Rect::sized(180, 22)).shared();
    ///     let frame = DialogFrame::submit(
    ///         Column::new().with_spacing(6).add(Label::fit("Name:")).add(name.clone()),
    ///         move |_| {
    ///             let s = name.with(TextInput::text).trim().to_string();
    ///             if s.is_empty() { Err("Please enter a name.".into()) } else { Ok(s) }
    ///         },
    ///     );
    ///     cx.show_dialog("Rename", frame).on_accept(|_, new_name| {
    ///         println!("renamed to {new_name}");
    ///     });
    /// });
    /// ```
    pub fn show_dialog<T: 'static>(
        &mut self,
        title: impl Into<String>,
        dialog: impl DialogContent<T>,
    ) -> ModalHandle<T> {
        dialogs::show_dialog(title, dialog)
    }

    /// Open a single-line text prompt titled `title`, with a mnemonic-capable
    /// `label` (e.g. `"&Name:"`) and pre-selected `initial` text:
    /// [`on_accept`](PromptHandle::on_accept) hears the text entered.
    ///
    /// ```
    /// # use saudade::*;
    /// let rename = Button::fit("&Rename…").on_click(|_, cx| {
    ///     cx.show_prompt("Rename Slide", "&Name:", "Untitled")
    ///         .non_empty("The name can't be empty.")
    ///         .with_ok_label("&Rename")
    ///         .on_accept(|_, name| println!("renamed to {name}"));
    /// });
    /// ```
    pub fn show_prompt(
        &mut self,
        title: impl Into<String>,
        label: impl Into<String>,
        initial: impl Into<String>,
    ) -> PromptHandle {
        dialogs::show_prompt(title, label, initial)
    }

    /// Open a single-line text prompt whose `parse` closure validates and
    /// converts the input into `T` in a single pass, delivering `T` to
    /// [`PromptHandle::on_accept`].
    ///
    /// ```
    /// # use saudade::*;
    /// let pick_port = Button::fit("Port…").on_click(|_, cx| {
    ///     cx.show_prompt_parsed("Server Port", "&Port:", "8080", |s| {
    ///         s.trim()
    ///             .parse::<u16>()
    ///             .map_err(|_| "Enter a port between 0 and 65535.".into())
    ///     })
    ///     .with_ok_label("Connect")
    ///     .on_accept(|_, port| {
    ///         println!("connecting to port {port}");
    ///     });
    /// });
    /// ```
    pub fn show_prompt_parsed<T: 'static>(
        &mut self,
        title: impl Into<String>,
        label: impl Into<String>,
        initial: impl Into<String>,
        parse: impl FnMut(&str) -> Result<T, String> + 'static,
    ) -> PromptHandle<T> {
        dialogs::show_prompt_parsed(title, label, initial, parse)
    }

    /// Ask for a color, in the [`ColorDialog`](crate::ColorDialog) — the
    /// basic colors, a sample, and red, green and blue as sliders, numbers
    /// and a hex code — starting out at `initial`:
    /// [`on_accept`](ModalHandle::on_accept) hears the color picked, its
    /// alpha as `initial` had it. For colors of the app's own besides the
    /// basic ones, hand a [`ColorDialog`](crate::ColorDialog) to
    /// [`show_dialog`](Self::show_dialog); for a control that shows a color
    /// and opens the dialog, see [`ColorButton`](crate::ColorButton).
    ///
    /// ```
    /// # use saudade::*;
    /// let fill = shared(Color::WHITE);
    /// let pick = Button::fit("&Fill…").on_click(clone!(fill, move |_, cx| {
    ///     cx.show_color("Fill Color", fill.get())
    ///         .on_accept(clone!(fill, move |_, color| fill.set(color)));
    /// }));
    /// # let _ = pick;
    /// ```
    pub fn show_color(
        &mut self,
        title: impl Into<String>,
        initial: crate::Color,
    ) -> ModalHandle<crate::Color> {
        dialogs::show_color(title, initial)
    }

    /// Ask for a file to open, in a file dialog with `dialog`'s filters and
    /// starting directory: [`on_accept`](ModalHandle::on_accept) hears the
    /// path the user picks. Cancel and Escape close it without.
    ///
    /// ```
    /// # use saudade::*;
    /// let open = Button::fit("&Open…").on_click(|_, cx| {
    ///     let dialog = FileDialog::new().with_filters(vec![
    ///         FileFilter::new("Text Files (*.txt)", ["*.txt"]),
    ///         FileFilter::all_files(),
    ///     ]);
    ///     cx.show_open(dialog).on_accept(|_, path| println!("open {}", path.display()));
    /// });
    /// ```
    pub fn show_open(&mut self, dialog: FileDialog) -> ModalHandle<std::path::PathBuf> {
        dialogs::show_open(dialog)
    }

    /// Ask where to save a file, in a file dialog with `dialog`'s filters and
    /// starting directory and `suggested_name` filled in:
    /// [`on_accept`](ModalHandle::on_accept) hears the path the user
    /// chooses, which need not exist yet.
    pub fn show_save(
        &mut self,
        dialog: FileDialog,
        suggested_name: impl Into<String>,
    ) -> ModalHandle<std::path::PathBuf> {
        dialogs::show_save(dialog, suggested_name)
    }

    /// Whether any dialog is currently open — or queued to open at the end of
    /// this event. See [`dialogs::any_open`].
    pub fn has_dialog(&self) -> bool {
        dialogs::any_open()
    }

    /// Ask the runtime to resize the window to `width × height` *logical*
    /// pixels, applied after the current event finishes dispatching (and
    /// followed by a repaint, so callers needn't also call
    /// [`Self::request_paint`]). Handy for a window that should grow or shrink
    /// to fit a mode the user just toggled. The window's size is the app's to
    /// set — unlike the logical→physical scale factor, which only the OS
    /// controls. While the window is [fullscreen](Self::set_fullscreen) the
    /// display decides its size, so the request is held and applied when the
    /// window leaves fullscreen.
    pub fn request_window_size(&mut self, width: i32, height: i32) {
        self.resize_request = Some(Size::new(width.max(1), height.max(1)));
    }

    /// Ask the runtime to make the main window fill the display it is on
    /// (`true`), or to return it to an ordinary window (`false`). Applied after
    /// the current event finishes dispatching, like
    /// [`Self::request_window_size`].
    ///
    /// Fullscreen is borderless and covers the whole display, title bar and
    /// taskbar / menu bar / panels included. The window gets the display's size
    /// through the usual [`Widget::layout`](crate::Widget::layout) call, so a
    /// [`Column`](crate::widgets::Column) root reflows to fill it and a
    /// fixed-size [`Container`](crate::widgets::Container) root is centered on
    /// the window background, as on any resize. Leaving fullscreen restores
    /// the size and position the window had before.
    ///
    /// How it looks is the platform's call: on macOS the window moves into a
    /// fullscreen space of its own, with the system's animation; elsewhere it
    /// switches in place. The user can usually leave fullscreen without the
    /// app's help, too (macOS's green button, a Wayland compositor's
    /// keybinding), so read the current state from [`Self::is_fullscreen`]
    /// rather than remembering what was last asked for.
    pub fn set_fullscreen(&mut self, fullscreen: bool) {
        self.fullscreen_request = Some(fullscreen);
        self.paint_requested = true;
    }

    /// Switch the main window into fullscreen if it isn't, and out of it if it
    /// is — what a View → Full Screen command does. See
    /// [`Self::set_fullscreen`].
    pub fn toggle_fullscreen(&mut self) {
        let next = !self.is_fullscreen();
        self.set_fullscreen(next);
    }

    /// Whether the main window is fullscreen — as the runtime last saw it when
    /// this dispatch began, or as a widget has since asked it to be with
    /// [`Self::set_fullscreen`]. Switching can take the platform a moment (the
    /// macOS animation, a Wayland compositor's configure round trip), so right
    /// after a change the answer is the state being switched *to*.
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen_request.unwrap_or(self.fullscreen)
    }

    /// The modifier keys held as this event is dispatched, whatever the event.
    /// The key and button events carry their own; this is for the rest — above
    /// all [`Event::PointerMove`], so a drag can show whether a drop would copy
    /// or move. When the modifiers change, the runtime dispatches a
    /// `PointerMove` at the pointer's position again (see
    /// [`Self::set_cursor`]), so such feedback follows them without the mouse
    /// moving.
    pub fn modifiers(&self) -> Modifiers {
        self.modifiers
    }

    /// Ask the runtime to change the main window's title to `title` — the
    /// text in its title bar, task bar entry and window switcher — applied
    /// after the current event finishes dispatching. Handy for a window that
    /// names the document it shows, or marks it as modified:
    ///
    /// ```no_run
    /// # use saudade::*;
    /// # fn f(ctx: &mut EventCtx, name: &str, modified: bool) {
    /// let mark = if modified { "*" } else { "" };
    /// ctx.set_window_title(format!("{mark}{name} - Notepad"));
    /// # }
    /// ```
    ///
    /// It starts out as [`WindowConfig::title`](crate::WindowConfig::title).
    /// Dialog windows keep the title they were opened with. If several widgets
    /// ask during one dispatch, the last one wins.
    pub fn set_window_title(&mut self, title: impl Into<String>) {
        self.title_request = Some(title.into());
    }

    /// Say that this widget takes text input and has the keyboard focus, with
    /// its caret at `caret` — a rectangle in logical window coordinates, the
    /// height of the line it sits on. The runtime then lets the platform's
    /// input method at the keyboard, so dead keys compose and a Chinese,
    /// Japanese or Korean input method works, and it anchors the input
    /// method's candidate window and popups at `caret`. Composed text reaches
    /// the widget as [`Event::Ime`]; see [`Ime`] for how it shares the typing
    /// with [`Event::Char`].
    ///
    /// The input method stays enabled only while the focused widget keeps
    /// saying so. Call this whenever you handle an event while focused —
    /// including [`Event::Tick`] and every [`Event::Ime`] — and after moving
    /// the caret, so the candidate window follows it:
    ///
    /// ```no_run
    /// # use saudade::*;
    /// # struct Field { focused: bool, caret: Rect }
    /// # impl Field {
    /// fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
    ///     // … handle the event, moving `self.caret` …
    ///     if self.focused {
    ///         ctx.set_ime_area(self.caret);
    ///     }
    /// }
    /// # }
    /// ```
    ///
    /// Whenever something may have moved the keyboard focus — a key, a click,
    /// a drop, the window coming to the front — the runtime asks the focused
    /// widget again, by sending it the composition in progress as an
    /// [`Ime::Preedit`] (an empty one when there is none), and turns the input
    /// method off unless it answers with this call. So the input method goes
    /// off by itself once the focus has moved on to a button or a list, and
    /// while an open menu has the keyboard; there is nothing to undo. Other
    /// events — pointer moves, ticks — can only move the area, not turn the
    /// input method off. Without the focus, don't call it.
    ///
    /// The input method serves whichever window has the keyboard — the main
    /// window, or the dialog open over it. On Wayland it needs the
    /// compositor's `text-input-v3` and an input method running.
    pub fn set_ime_area(&mut self, caret: Rect) {
        self.ime_area = Some(caret);
    }

    /// Begin dragging `data` out of this window as an OS drag-and-drop
    /// operation — the mirror of receiving a [`Event::Drop`]. Call this from a
    /// widget's `event` handler once a press-then-move gesture is recognized
    /// (typically on [`Event::PointerMove`] after the pointer has travelled a
    /// few pixels from a [`Event::PointerDown`]), so a plain click still reads
    /// as a click rather than starting a drag.
    ///
    /// **Wayland only.** The winit backends (macOS, Windows, X11) expose no API
    /// to *initiate* a drag, so this is a no-op there; only the Wayland backend
    /// turns it into a real drag whose `text/uri-list` payload other
    /// applications can drop. Receiving drops, by contrast, works on every
    /// backend. The drag copies (never moves) the referenced files; see
    /// [`Self::start_drag_offering`] for a drag that may move them.
    pub fn start_drag(&mut self, data: DragData) {
        self.start_drag_offering(data, &[DropAction::Copy]);
    }

    /// Like [`Self::start_drag`], for a drag whose drop may do any of
    /// `actions`, the spot under the pointer choosing among them. A drag that
    /// offers [`DropAction::Move`] lets another file manager move the files
    /// rather than copy them, as one would for a drag from its own window.
    /// Copy is always offered, `actions` or not.
    ///
    /// The drag carries on over this window as well, as
    /// [`Event::DragEnter`] / [`Event::DragMove`] / [`Event::Drop`]: a widget
    /// starts the drag the moment a press has moved far enough and takes it
    /// back, if it is let go here, the way it would a drag from another
    /// application. [`Self::is_dragging_out`] tells the two apart.
    pub fn start_drag_offering(&mut self, data: DragData, actions: &[DropAction]) {
        let mut offered = vec![DropAction::Copy];
        offered.extend(actions.iter().filter(|a| **a != DropAction::Copy));
        self.drag_request = Some((data, offered));
    }

    /// Whether a drag this window started with [`Self::start_drag`] is still
    /// going. While handling [`Event::DragEnter`] / [`Event::DragMove`], it
    /// tells a drag of the window's own coming back over it from one coming
    /// from another application. Always `false` where drags can't be started.
    pub fn is_dragging_out(&self) -> bool {
        self.dragging_out
    }

    /// Signal, while handling an incoming [`Event::DragEnter`] or
    /// [`Event::DragMove`], that this widget will accept a drop at the current
    /// position. A drop target **must** call this to receive drops: the runtime
    /// treats a widget that doesn't as not interested, so the drag falls through
    /// it. Re-evaluated on every move, so a target can accept only over its hot
    /// region and decline elsewhere in the same window.
    ///
    /// On Wayland and X11 this is what tells the source app the spot is a valid
    /// target (its drag cursor / feedback reflects it) and is the prerequisite
    /// for a later [`Event::Drop`] landing here. On Windows the drag cursor
    /// follows it a move behind, as the OS asks before the widgets can be told,
    /// and a drop where no widget accepted ends the drag with
    /// [`Event::DragLeave`]. On macOS the OS has already committed to offering
    /// the drop, so this is advisory there — [`Event::Drop`] arrives regardless
    /// — but calling it keeps drop targets portable.
    pub fn accept_drop(&mut self) {
        self.accept_drop_as(DropAction::Copy);
    }

    /// Like [`Self::accept_drop`], saying what the drop would do here. On
    /// Wayland the drag's source learns it — the compositor shows it in the
    /// drag's cursor — as long as the drag offers that action (see
    /// [`Self::start_drag_offering`]); a drag that doesn't is copied instead.
    /// Elsewhere this is [`Self::accept_drop`].
    pub fn accept_drop_as(&mut self, action: DropAction) {
        self.accepted_drop = Some(action);
    }

    /// Ask the runtime to show `cursor` as the mouse-pointer shape while it
    /// rests over this widget. Call it while handling a pointer event — almost
    /// always [`Event::PointerMove`].
    ///
    /// The runtime reconciles the pointer shape after every move: whatever a
    /// widget requests during that move's dispatch becomes the cursor, and a
    /// move no widget answers falls back to [`Cursor::Default`] (the arrow). A
    /// widget that wants a non-default cursor therefore simply re-requests it
    /// on each `PointerMove` it receives — the cost is one enum write, and
    /// there's nothing to "unset" on the way out: moving onto another widget,
    /// or off this one, re-runs the reconciliation. Because only moves drive
    /// it, a request made while handling a press, key, or tick is ignored.
    ///
    /// The runtime also dispatches a `PointerMove` at the pointer's last
    /// position, without the mouse moving, when the [modifiers](Self::modifiers)
    /// change and after each key event while a mouse button is held. A shape
    /// that depends on them — the copy cursor of a drag with Ctrl held, or the
    /// arrow again once Escape has called the drag off — so follows them.
    ///
    /// The text fields request [`Cursor::Text`] this way; a widget that never
    /// calls this — a button, say — keeps the normal arrow.
    pub fn set_cursor(&mut self, cursor: Cursor) {
        self.cursor_request = Some(cursor);
    }
}

/// One of the commands of an Edit menu, carried out by the widget with the
/// keyboard focus: see [`Widget::edit`](crate::Widget::edit) and
/// [`MenuItem::edit`](crate::MenuItem::edit).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditCommand {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    SelectAll,
}

impl EditCommand {
    fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// The [`EditCommand`]s a widget can carry out now, and whether it takes
/// text: what [`Widget::edit_commands`](crate::Widget::edit_commands) says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct EditCommands {
    commands: u8,
    text: bool,
}

impl EditCommands {
    /// None, from a widget that takes no text.
    pub const NONE: Self = Self {
        commands: 0,
        text: false,
    };

    /// None yet, from a widget that takes text: a focused field, though
    /// nothing in it can be cut.
    pub const TEXT: Self = Self {
        commands: 0,
        text: true,
    };

    /// These, and `command` too if `can` says so.
    pub fn with(mut self, command: EditCommand, can: bool) -> Self {
        if can {
            self.commands |= command.bit();
        }
        self
    }

    /// Whether `command` can be carried out.
    pub fn contains(self, command: EditCommand) -> bool {
        self.commands & command.bit() != 0
    }

    /// Whether they are a widget's that takes text: one the keys typed go
    /// to, rather than a shortcut.
    pub fn takes_text(self) -> bool {
        self.text
    }
}

thread_local! {
    /// How often Enter was pressed: see [`enters`].
    static ENTERS: crate::shared::Shared<u64> = crate::shared::shared(0);
}

/// How often Enter was pressed, for a one-line field to tell whether it was
/// since the user last typed: that ends the edit, though the field may never
/// see the key, as a default button takes it first. A closure that reads it
/// runs again when Enter is pressed.
pub(crate) fn enters() -> u64 {
    ENTERS.with(crate::shared::Shared::get)
}

/// Count `event` if it is Enter pressed: called by the runtime before the
/// widgets get it.
pub(crate) fn note_enter(event: &Event) {
    if let Event::KeyDown {
        key: Key::Named(NamedKey::Enter),
        ..
    } = event
    {
        ENTERS.with(|enters| enters.update(|n| *n += 1));
    }
}

thread_local! {
    /// What the main window's focused widget could do after the last event:
    /// see [`focused_edits`].
    static FOCUSED_EDITS: crate::shared::Shared<EditCommands> = crate::shared::shared(EditCommands::NONE);
}

/// The [`EditCommand`]s the widget with the keyboard focus in the main
/// window can carry out, as of the last event — and whether it takes text,
/// so that a key the app handles itself can leave typing alone. A menu
/// item made by [`MenuItem::edit`](crate::MenuItem::edit) is enabled from
/// it. A closure that reads it — an
/// [`enabled_when`](crate::WidgetExt::enabled_when) — runs again when it
/// changes.
pub fn focused_edits() -> EditCommands {
    FOCUSED_EDITS.with(crate::shared::Shared::get)
}

/// Note what `root`'s focused widget can do, after an event: see
/// [`focused_edits`]. Says whether that changed, and what reads it is to be
/// brought up to date once more.
pub(crate) fn note_focused_edits(edits: EditCommands) -> bool {
    FOCUSED_EDITS.with(|now| {
        let changed = now.get() != edits;
        if changed {
            now.set(edits);
        }
        changed
    })
}
