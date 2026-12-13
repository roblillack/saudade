use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use crate::accel::ModifierScheme;
use crate::event::{Cursor, Event, EventCtx, Ime, Key, MouseButton, NamedKey};
use crate::font::{FontFamily, FontStyle};
use crate::geometry::{Color, Point, Rect};
use crate::painter::{Merged, Painter};
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::{PopupRequest, Widget};
use crate::widgets::context_menu::ContextMenu;
use crate::widgets::menu::MenuItem;
use crate::widgets::scrollbar::{SCROLLBAR_THICKNESS, ScrollBar};

const PADDING_X: i32 = 4;
const PADDING_Y: i32 = 2;
const LINE_HEIGHT: i32 = 14;
const MULTI_CLICK_MS: u64 = 400;
const MULTI_CLICK_SLOP: i32 = 3;
/// How long each half of the caret blink lasts while the widget is focused.
const BLINK_HALF_MS: u64 = 500;
/// How far a read-only editor's paper goes from the theme's background
/// towards its face: enough to tell the box from an editable one beside it
/// without greying it like a disabled one.
const READ_ONLY_TINT: f32 = 0.2;
/// How many steps back [`TextEditor::undo`] can go. Past this the oldest
/// step is forgotten, so a long session can't grow the history without end.
const UNDO_LIMIT: usize = 1000;

/// A caret position: `(row, column)`, the column counted in characters.
type Pos = (usize, usize);

/// Where the caret and the selection anchor stood at some moment.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Caret {
    cursor: Pos,
    anchor: Option<Pos>,
}

/// What kind of edit a history step came from. Steps of the same kind that
/// follow one another without the caret moving in between grow into a single
/// step, so one undo takes back a run of typing rather than a letter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EditKind {
    /// A typed character.
    Typing,
    /// Backspace over one character.
    Backspace,
    /// Delete of one character.
    Delete,
    /// Anything else — Enter, cut, paste, a replaced selection. Always a
    /// step of its own.
    Other,
}

/// An entry of the editor's right-click menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuCommand {
    Undo,
    Cut,
    Copy,
    Paste,
    Delete,
    SelectAll,
}

/// One step of the undo history: at `at`, `removed` gave way to `inserted`.
#[derive(Debug)]
struct Edit {
    at: Pos,
    removed: String,
    inserted: String,
    before: Caret,
    after: Caret,
    kind: EditKind,
}

/// A minimal multi-line text editor — sunken white field, monospace text,
/// cursor, selection with cut/copy/paste, undo/redo, and a built-in vertical
/// scrollbar.
///
/// A right-click opens the menu a Windows edit control has — Undo, Cut, Copy,
/// Paste, Delete, Select All — unless
/// [`with_context_menu(false)`](Self::with_context_menu) turns it off.
///
/// Lines are never wrapped. One wider than the field is clipped at its edge,
/// and the view scrolls sideways to keep the caret in sight;
/// [`with_horizontal_scrollbar`](Self::with_horizontal_scrollbar) adds a
/// scrollbar along the bottom to do the same by hand.
///
/// Only the visible rows are drawn on each paint, and a line is measured once
/// until it changes — text that's scrolled out of view contributes no work to
/// the render loop. The scrollbars own the canonical scroll position;
/// `TextEditor` reads it via `scrollbar.value()`.
pub struct TextEditor {
    rect: Rect,
    font_size: f32,
    lines: Vec<String>,
    cursor: Pos,
    selection_anchor: Option<Pos>,
    /// The user's edits, oldest first; [`undo`](Self::undo) takes the last.
    undo_stack: Vec<Edit>,
    /// The steps undone since the last edit, for [`redo`](Self::redo).
    redo_stack: Vec<Edit>,
    /// Whether the next edit may grow the last history step instead of adding
    /// one. Cleared by whatever ends a run: moving the caret, undo and redo.
    coalesce: bool,
    focused: bool,
    enabled: bool,
    read_only: bool,
    unfocused_caret: bool,
    unfocused_selection: bool,
    scheme: ModifierScheme,
    /// Per-visible-row cumulative pixel widths, keyed by absolute row index.
    /// `widths[col]` is the x-offset (in logical px) where the caret sits
    /// at character index `col`. Rebuilt every paint; only visible rows are
    /// populated so big files stay cheap.
    cumulative_widths: HashMap<usize, Vec<i32>>,
    drag_active: bool,
    last_click: Option<(Instant, Point)>,
    click_count: u32,
    clipboard: Option<arboard::Clipboard>,
    v_scrollbar: ScrollBar,
    /// How far the text is scrolled sideways, in pixels. Kept by a scrollbar
    /// whether or not one is shown, so both cases share the clamping and the
    /// wheel handling.
    h_scrollbar: ScrollBar,
    show_h_scrollbar: bool,
    /// Pixel width of each line, `None` until measured or once the line has
    /// changed. What the horizontal scroll range is made of.
    line_widths: Vec<Option<i32>>,
    /// The widest of `line_widths`, `None` when any of them changed.
    widest_line: Option<i32>,
    /// The font size `line_widths` were measured at.
    measured_font_size: f32,
    /// Set when the caret may have left the view sideways. Where it stands in
    /// pixels takes the font to know, so the next paint does the scrolling.
    reveal_caret: bool,
    /// The right-click menu, and whether a right-click opens it.
    menu: ContextMenu,
    context_menu: bool,
    /// What was picked from the menu. Its items can only reach shared state,
    /// so they leave the command here and the editor runs it once the menu
    /// has handled the event.
    menu_pick: Rc<Cell<Option<MenuCommand>>>,
    /// When the current half of the blink cycle started. Reset on every
    /// user action so the caret stays visible (and "on") while the user is
    /// actively typing.
    blink_since: Instant,
    /// Cached on/off state of the focused caret. Updated by `Event::Tick`.
    blink_on: bool,
    /// What the input method is composing, shown underlined at the caret but
    /// not part of the text: empty when nothing is. See [`Ime::Preedit`].
    preedit: String,
    /// The byte range of `preedit` the input method has its caret on, or
    /// highlights.
    preedit_cursor: Option<(usize, usize)>,
    /// How wide `preedit` was drawn, in logical pixels, at the last paint:
    /// the input method's area spans it.
    preedit_w: i32,
    redraw: Redraw,
}

/// `bar`, scrolling the text of an editor at `rect`.
fn scrolling(mut bar: ScrollBar, rect: Rect) -> ScrollBar {
    bar.set_content_rect(Some(rect));
    bar
}

impl TextEditor {
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            font_size: 11.0,
            lines: vec![String::new()],
            cursor: (0, 0),
            selection_anchor: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            coalesce: false,
            focused: false,
            enabled: true,
            read_only: false,
            unfocused_caret: true,
            unfocused_selection: true,
            scheme: ModifierScheme::native(),
            cumulative_widths: HashMap::new(),
            drag_active: false,
            last_click: None,
            click_count: 0,
            clipboard: None,
            v_scrollbar: scrolling(ScrollBar::vertical(Rect::new(0, 0, 0, 0)), rect),
            h_scrollbar: scrolling(ScrollBar::horizontal(Rect::new(0, 0, 0, 0)), rect),
            show_h_scrollbar: false,
            line_widths: vec![None],
            widest_line: None,
            measured_font_size: 0.0,
            reveal_caret: false,
            menu: ContextMenu::new(),
            context_menu: true,
            menu_pick: Rc::new(Cell::new(None)),
            blink_since: Instant::now(),
            blink_on: true,
            preedit: String::new(),
            preedit_cursor: None,
            preedit_w: 0,
            redraw: Redraw::new(),
        }
    }

    pub fn with_text(mut self, text: &str) -> Self {
        self.set_text(text);
        self
    }

    pub fn with_font_size(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    pub fn font_size(&self) -> f32 {
        self.font_size
    }

    /// Show the text at `size`, repainting the editor.
    pub fn set_font_size(&mut self, size: f32) {
        if size != self.font_size {
            self.font_size = size;
            self.redraw.request();
        }
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// Pin the [`ModifierScheme`] the editing shortcuts (Copy, Cut, Paste,
    /// Select All, word moves) are matched with, overriding the
    /// [`ModifierScheme::native`] default. Mainly for tests that must behave
    /// identically on every host.
    pub fn with_scheme(mut self, scheme: ModifierScheme) -> Self {
        self.scheme = scheme;
        self
    }

    /// Whether a right-click opens the editing menu. On by default; turn it
    /// off for an editor that brings a context menu of its own.
    pub fn with_context_menu(mut self, enabled: bool) -> Self {
        self.set_context_menu(enabled);
        self
    }

    pub fn set_context_menu(&mut self, enabled: bool) {
        self.redraw.request();
        self.context_menu = enabled;
        if !enabled {
            self.menu.close();
        }
    }

    /// Whether an editor without the focus marks its caret with a small wedge
    /// under the line. On by default; a window with several editors may want
    /// the caret to show in the focused one only, as on Windows.
    pub fn with_unfocused_caret(mut self, shown: bool) -> Self {
        self.unfocused_caret = shown;
        self
    }

    pub fn set_unfocused_caret(&mut self, shown: bool) {
        self.redraw.request();
        self.unfocused_caret = shown;
    }

    /// Whether an editor without the focus still shows its selection, in the
    /// muted inactive colors. On by default; turned off, the selection is
    /// kept but drawn as plain text until the focus comes back, as a Windows
    /// edit control does.
    pub fn with_unfocused_selection(mut self, shown: bool) -> Self {
        self.unfocused_selection = shown;
        self
    }

    pub fn set_unfocused_selection(&mut self, shown: bool) {
        self.redraw.request();
        self.unfocused_selection = shown;
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.set_enabled(enabled);
        self
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enable or disable the editor. A disabled editor paints on the grey
    /// button face with greyed text, hides its caret, can't take focus, and
    /// ignores all input.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.redraw.request();
        self.enabled = enabled;
        if !enabled {
            self.drag_active = false;
            self.last_click = None;
            self.click_count = 0;
        }
    }

    /// Show a horizontal scrollbar along the bottom edge, for text whose lines
    /// may be wider than the field. Off by default: the view then still
    /// follows the caret sideways, with nothing but the caret to move it.
    pub fn with_horizontal_scrollbar(mut self, show: bool) -> Self {
        self.set_horizontal_scrollbar(show);
        self
    }

    pub fn set_horizontal_scrollbar(&mut self, show: bool) {
        self.redraw.request();
        self.show_h_scrollbar = show;
        self.layout(self.rect);
    }

    pub fn with_read_only(mut self, read_only: bool) -> Self {
        self.set_read_only(read_only);
        self
    }

    pub fn is_read_only(&self) -> bool {
        self.read_only
    }

    /// Make the editor read-only, or editable again. A read-only editor shows
    /// text the user may read, select and copy but not change: it still takes
    /// the focus, moves its caret and scrolls, while typing, Enter, Backspace,
    /// Delete, [`cut`](Self::cut), [`paste`](Self::paste), [`undo`](Self::undo)
    /// and [`redo`](Self::redo) do nothing.
    /// [`set_text`](Self::set_text) is the program's own doing and keeps
    /// working. Its paper is a touch towards the theme's `face`, enough to
    /// tell it from an editable box beside it; the text stays as legible as
    /// ever, unlike in a [disabled](Self::set_enabled) editor.
    pub fn set_read_only(&mut self, read_only: bool) {
        self.redraw.request();
        self.read_only = read_only;
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// `true` if there is no text at all. Cheaper than `text().is_empty()`,
    /// which builds the whole string to find out.
    pub fn is_empty(&self) -> bool {
        self.lines.len() <= 1 && self.lines.iter().all(String::is_empty)
    }

    /// Replace the whole text, putting the caret at the start. The undo
    /// history goes with the old text: this is a new document, not an edit.
    pub fn set_text(&mut self, text: &str) {
        self.redraw.request();
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.lines = if text.is_empty() {
            vec![String::new()]
        } else {
            text.split('\n').map(String::from).collect()
        };
        self.line_widths = vec![None; self.lines.len()];
        self.widest_line = None;
        self.cursor = (0, 0);
        self.selection_anchor = None;
        self.v_scrollbar.set_value(0);
        self.h_scrollbar.set_value(0);
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    fn scroll_top(&self) -> usize {
        self.v_scrollbar.value().max(0) as usize
    }

    fn set_scroll_top(&mut self, top: usize) {
        self.v_scrollbar.set_value(top as i32);
    }

    /// The rectangle used to render text — everything except the column the
    /// vertical scrollbar occupies on the right edge and the row the
    /// horizontal one, if shown, occupies at the bottom.
    fn text_area(&self) -> Rect {
        // Where a scrollbar is present the field overlaps it by 1px so the
        // field's border lands on the scrollbar's own border line, collapsing
        // the divider to a single 1px line instead of stacking the two 1px
        // borders into a 2px band. The scrollbars are painted last, on top, so
        // that shared line reads as the scrollbar's edge.
        let across = |bar: i32| if bar > 0 { bar - 1 } else { 0 };
        Rect::new(
            self.rect.x,
            self.rect.y,
            (self.rect.w - across(self.v_scrollbar.rect().w)).max(0),
            (self.rect.h - across(self.h_scrollbar.rect().h)).max(0),
        )
    }

    /// The square in the bottom right corner that neither scrollbar reaches
    /// when both are shown.
    fn corner(&self) -> Option<Rect> {
        let (v, h) = (self.v_scrollbar.rect(), self.h_scrollbar.rect());
        (v.w > 0 && h.h > 0).then(|| Rect::new(v.x, h.y, v.w, h.h))
    }

    /// Which edges of the field lie on a scrollbar's border line.
    fn merged_edges(&self) -> Merged {
        Merged {
            right: self.v_scrollbar.rect().w > 0,
            bottom: self.h_scrollbar.rect().h > 0,
            ..Merged::NONE
        }
    }

    /// Width of the room the text has between the field's paddings.
    fn view_width(&self) -> i32 {
        (self.text_area().w - PADDING_X * 2).max(1)
    }

    /// Measure the lines that changed since the last paint and size the
    /// horizontal scroll range to the widest line of all.
    fn sync_h_scrollbar(&mut self, painter: &Painter) {
        if self.measured_font_size != self.font_size || self.line_widths.len() != self.lines.len() {
            self.line_widths = vec![None; self.lines.len()];
            self.widest_line = None;
            self.measured_font_size = self.font_size;
        }
        let size = self.font_size;
        let line_width = |line: &str| {
            painter
                .cumulative_widths(line, size, FontFamily::Mono, FontStyle::Regular)
                .last()
                .copied()
                .unwrap_or(0)
        };
        let widest = match self.widest_line {
            Some(widest) => widest,
            None => {
                let mut widest = 0;
                for (line, width) in self.lines.iter().zip(&mut self.line_widths) {
                    widest = widest.max(*width.get_or_insert_with(|| line_width(line)));
                }
                self.widest_line = Some(widest);
                widest
            }
        };
        let view = self.view_width();
        // One pixel past the text, for the caret at the end of the widest line.
        self.h_scrollbar.set_range(view, widest + 1 - view);
        // An arrow click or a wheel line moves by a column.
        self.h_scrollbar.set_line_step(line_width("0"));
    }

    /// Scroll sideways just far enough that the caret is inside the view,
    /// given its x-offset from the start of its line.
    fn reveal_caret_x(&mut self, caret: i32) {
        let view = self.view_width();
        let scrolled = self.h_scrollbar.value();
        if caret < scrolled {
            self.h_scrollbar.set_value(caret);
        } else if caret >= scrolled + view {
            self.h_scrollbar.set_value(caret - view + 1);
        }
    }

    // ---------------------------------------------------------------- selection

    pub fn select_all(&mut self) {
        self.redraw.request();
        if self.lines.is_empty() {
            return;
        }
        self.selection_anchor = Some((0, 0));
        let last_row = self.lines.len() - 1;
        let last_col = self.lines[last_row].chars().count();
        self.cursor = (last_row, last_col);
    }

    /// `true` if any text is selected — what an Edit menu greys its Cut, Copy
    /// and Delete items by.
    pub fn has_selection(&self) -> bool {
        self.selection_range().is_some()
    }

    fn selection_range(&self) -> Option<(Pos, Pos)> {
        self.selection_range_of(self.caret())
    }

    /// The text a caret and its anchor select, start first.
    fn selection_range_of(&self, caret: Caret) -> Option<(Pos, Pos)> {
        let anchor = caret.anchor?;
        if anchor == caret.cursor {
            return None;
        }
        Some((anchor.min(caret.cursor), anchor.max(caret.cursor)))
    }

    fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection_range()?;
        Some(self.text_between(start, end))
    }

    fn text_between(&self, start: Pos, end: Pos) -> String {
        let mut out = String::new();
        if start.0 == end.0 {
            let line = &self.lines[start.0];
            out.extend(line.chars().skip(start.1).take(end.1 - start.1));
        } else {
            out.extend(self.lines[start.0].chars().skip(start.1));
            out.push('\n');
            for line in &self.lines[start.0 + 1..end.0] {
                out.push_str(line);
                out.push('\n');
            }
            out.extend(self.lines[end.0].chars().take(end.1));
        }
        out
    }

    /// Delete the selected text, if any, and drop the selection anchor. An
    /// empty selection (anchor on the caret) has nothing to delete, but
    /// leaving its anchor behind would select whatever the edit inserts — or
    /// point at a row that a Backspace joining two lines removed.
    fn delete_selection(&mut self) -> bool {
        let selected = self.selection_range().is_some();
        self.replace_selection("", EditKind::Other);
        selected
    }

    fn before_move(&mut self, extend: bool) {
        // Moving the caret ends a run of typing, even if it comes back.
        self.coalesce = false;
        if extend {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
        } else {
            self.selection_anchor = None;
        }
    }

    // ---------------------------------------------------------------- clipboard

    pub fn copy(&mut self) {
        if let Some(text) = self.selected_text() {
            self.clipboard_set(&text);
        }
    }

    pub fn cut(&mut self) {
        self.redraw.request();
        if self.read_only {
            return;
        }
        if let Some(text) = self.selected_text() {
            self.clipboard_set(&text);
            self.delete_selection();
            self.show_caret();
        }
    }

    /// Delete the selected text without touching the clipboard, as an Edit
    /// menu's Delete item does. With nothing selected nothing happens: unlike
    /// the Delete key, this never takes the character after the caret.
    pub fn delete(&mut self) {
        self.redraw.request();
        if self.read_only {
            return;
        }
        if self.delete_selection() {
            self.show_caret();
        }
    }

    pub fn paste(&mut self) {
        self.redraw.request();
        if self.read_only {
            return;
        }
        let Some(text) = self.clipboard_get() else {
            return;
        };
        self.replace_selection(&text.replace('\r', ""), EditKind::Other);
        self.show_caret();
    }

    fn clipboard(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            self.clipboard = arboard::Clipboard::new().ok();
        }
        self.clipboard.as_mut()
    }

    fn clipboard_set(&mut self, text: &str) {
        if let Some(cb) = self.clipboard() {
            let _ = cb.set_text(text.to_owned());
        }
    }

    fn clipboard_get(&mut self) -> Option<String> {
        self.clipboard().and_then(|cb| cb.get_text().ok())
    }

    // ---------------------------------------------------------------- scrolling

    fn visible_rows(&self) -> i32 {
        ((self.text_area().h - PADDING_Y * 2) / LINE_HEIGHT).max(1)
    }

    fn sync_scrollbar(&mut self) {
        let visible = self.visible_rows();
        let max_scroll = (self.lines.len() as i32 - visible).max(0);
        self.v_scrollbar.set_range(visible, max_scroll);
    }

    fn ensure_cursor_visible(&mut self) {
        self.reveal_caret = true;
        self.sync_scrollbar();
        let visible = self.visible_rows() as usize;
        let mut top = self.scroll_top();
        if self.cursor.0 < top {
            top = self.cursor.0;
        } else if self.cursor.0 >= top + visible {
            top = self.cursor.0 + 1 - visible;
        }
        self.set_scroll_top(top);
    }

    /// Bring the caret into view and restart its blink. An edit asked for
    /// through the API — by a menu item, say — moves the caret as surely as
    /// one typed, and the user has to see where it went.
    fn show_caret(&mut self) {
        self.ensure_cursor_visible();
        self.reset_blink();
    }

    fn clamp_col(&mut self) {
        let line_len = self.lines[self.cursor.0].chars().count();
        if self.cursor.1 > line_len {
            self.cursor.1 = line_len;
        }
    }

    // ---------------------------------------------------------------- menu

    /// Open the right-click menu at `pos`. A click on the selection keeps it,
    /// so it can be cut or copied; a click anywhere else moves the caret
    /// there first, which is where a paste will go.
    fn open_menu(&mut self, pos: Point) {
        let before = self.caret();
        self.place_cursor_at(pos);
        match self.selection_range_of(before) {
            Some((start, end)) if start <= self.cursor && self.cursor <= end => {
                self.set_caret(before);
            }
            _ => {
                self.selection_anchor = None;
                self.coalesce = false;
            }
        }

        let editable = !self.read_only;
        let selected = self.has_selection();
        let item = |label: &str, command: MenuCommand, enabled: bool| {
            let pick = self.menu_pick.clone();
            MenuItem::action(label, move |_| pick.set(Some(command))).with_enabled(move || enabled)
        };
        let items = vec![
            item("&Undo", MenuCommand::Undo, self.can_undo()),
            MenuItem::separator(),
            item("Cu&t", MenuCommand::Cut, editable && selected),
            item("&Copy", MenuCommand::Copy, selected),
            item("&Paste", MenuCommand::Paste, editable),
            item("&Delete", MenuCommand::Delete, editable && selected),
            MenuItem::separator(),
            item("Select &All", MenuCommand::SelectAll, !self.is_empty()),
        ];
        self.menu.set_items(items);
        self.menu.open_at(pos);
    }

    fn run_menu_command(&mut self, command: MenuCommand) {
        match command {
            MenuCommand::Undo => self.undo(),
            MenuCommand::Cut => self.cut(),
            MenuCommand::Copy => self.copy(),
            MenuCommand::Paste => self.paste(),
            MenuCommand::Delete => self.delete(),
            MenuCommand::SelectAll => self.select_all(),
        }
        if command != MenuCommand::SelectAll {
            self.ensure_cursor_visible();
        }
        self.reset_blink();
    }

    // ---------------------------------------------------------------- history

    fn caret(&self) -> Caret {
        Caret {
            cursor: self.cursor,
            anchor: self.selection_anchor,
        }
    }

    fn set_caret(&mut self, caret: Caret) {
        self.cursor = caret.cursor;
        self.selection_anchor = caret.anchor;
    }

    /// Put `text` in place of what lies between `start` and `end`, and return
    /// what was there. Every change to the text after [`set_text`] comes
    /// through here.
    ///
    /// [`set_text`]: Self::set_text
    fn splice(&mut self, start: Pos, end: Pos, text: &str) -> String {
        let removed = self.text_between(start, end);
        let head = char_to_byte(&self.lines[start.0], start.1);
        let tail = char_to_byte(&self.lines[end.0], end.1);
        let mut lines: Vec<String> = text.split('\n').map(String::from).collect();
        lines[0].insert_str(0, &self.lines[start.0][..head]);
        let last = lines.len() - 1;
        lines[last].push_str(&self.lines[end.0][tail..]);
        // The lines put in have yet to be measured. The cache may be behind
        // the text already if nothing was painted since `font_size` changed;
        // the next paint starts over then.
        if self.line_widths.len() == self.lines.len() {
            self.line_widths
                .splice(start.0..=end.0, std::iter::repeat_n(None, lines.len()));
        }
        self.widest_line = None;
        self.lines.splice(start.0..=end.0, lines);
        removed
    }

    /// One edit by the user: replace `start..end` with `text`, leave the caret
    /// behind the new text, and remember the step for [`undo`](Self::undo).
    fn edit(&mut self, start: Pos, end: Pos, text: &str, kind: EditKind) {
        let before = self.caret();
        let removed = self.splice(start, end, text);
        self.cursor = end_of(start, text);
        self.selection_anchor = None;
        if removed.is_empty() && text.is_empty() {
            return;
        }
        self.record(Edit {
            at: start,
            removed,
            inserted: text.to_string(),
            before,
            after: self.caret(),
            kind,
        });
    }

    /// Replace the selection with `text`, or insert it at the caret when
    /// nothing is selected.
    fn replace_selection(&mut self, text: &str, kind: EditKind) {
        let (start, end) = self.selection_range().unwrap_or((self.cursor, self.cursor));
        self.edit(start, end, text, kind);
    }

    fn record(&mut self, edit: Edit) {
        self.redo_stack.clear();
        // A run of typing, of Backspaces or of Deletes is one step — as long as
        // nothing ended it and the caret is still where the last of them left
        // it (`select_all` and friends move it without saying so).
        if self.coalesce
            && let Some(last) = self.undo_stack.last_mut()
            && last.kind == edit.kind
            && last.after == edit.before
        {
            match edit.kind {
                EditKind::Typing if edit.removed.is_empty() => {
                    last.inserted.push_str(&edit.inserted);
                    last.after = edit.after;
                    return;
                }
                EditKind::Backspace => {
                    last.removed.insert_str(0, &edit.removed);
                    last.at = edit.at;
                    last.after = edit.after;
                    return;
                }
                EditKind::Delete => {
                    last.removed.push_str(&edit.removed);
                    return;
                }
                _ => {}
            }
        }
        self.undo_stack.push(edit);
        if self.undo_stack.len() > UNDO_LIMIT {
            self.undo_stack.remove(0);
        }
        self.coalesce = true;
    }

    /// `true` if [`undo`](Self::undo) has an edit to take back — what an Edit
    /// menu greys its Undo item by.
    pub fn can_undo(&self) -> bool {
        !self.read_only && !self.undo_stack.is_empty()
    }

    /// `true` if [`redo`](Self::redo) has an undone edit to restore.
    pub fn can_redo(&self) -> bool {
        !self.read_only && !self.redo_stack.is_empty()
    }

    /// Take back the user's last edit, putting the caret and the selection
    /// back where they were before it. A run of typing counts as one edit, as
    /// does a run of Backspaces or Deletes.
    pub fn undo(&mut self) {
        self.redraw.request();
        if self.read_only {
            return;
        }
        let Some(edit) = self.undo_stack.pop() else {
            return;
        };
        self.splice(edit.at, end_of(edit.at, &edit.inserted), &edit.removed);
        self.set_caret(edit.before);
        self.redo_stack.push(edit);
        self.coalesce = false;
        self.show_caret();
    }

    /// Restore the edit the last [`undo`](Self::undo) took back. Editing the
    /// text after an undo drops what could have been redone.
    pub fn redo(&mut self) {
        self.redraw.request();
        if self.read_only {
            return;
        }
        let Some(edit) = self.redo_stack.pop() else {
            return;
        };
        self.splice(edit.at, end_of(edit.at, &edit.removed), &edit.inserted);
        self.set_caret(edit.after);
        self.undo_stack.push(edit);
        self.coalesce = false;
        self.show_caret();
    }

    // ---------------------------------------------------------------- editing

    fn insert_char(&mut self, ch: char) {
        self.replace_selection(ch.encode_utf8(&mut [0; 4]), EditKind::Typing);
    }

    fn insert_newline(&mut self) {
        self.replace_selection("\n", EditKind::Other);
    }

    fn backspace(&mut self) {
        if self.delete_selection() {
            return;
        }
        let (row, col) = self.cursor;
        let start = if col > 0 {
            (row, col - 1)
        } else if row > 0 {
            (row - 1, self.lines[row - 1].chars().count())
        } else {
            return;
        };
        self.edit(start, (row, col), "", EditKind::Backspace);
    }

    fn delete_forward(&mut self) {
        if self.delete_selection() {
            return;
        }
        let (row, col) = self.cursor;
        let end = if col < self.lines[row].chars().count() {
            (row, col + 1)
        } else if row + 1 < self.lines.len() {
            (row + 1, 0)
        } else {
            return;
        };
        self.edit((row, col), end, "", EditKind::Delete);
    }

    fn move_left(&mut self) {
        if self.cursor.1 > 0 {
            self.cursor.1 -= 1;
        } else if self.cursor.0 > 0 {
            self.cursor.0 -= 1;
            self.cursor.1 = self.lines[self.cursor.0].chars().count();
        }
    }

    fn move_right(&mut self) {
        let line_len = self.lines[self.cursor.0].chars().count();
        if self.cursor.1 < line_len {
            self.cursor.1 += 1;
        } else if self.cursor.0 + 1 < self.lines.len() {
            self.cursor.0 += 1;
            self.cursor.1 = 0;
        }
    }

    fn move_up(&mut self) {
        if self.cursor.0 > 0 {
            self.cursor.0 -= 1;
            self.clamp_col();
        }
    }

    fn move_down(&mut self) {
        if self.cursor.0 + 1 < self.lines.len() {
            self.cursor.0 += 1;
            self.clamp_col();
        }
    }

    fn is_word_char(ch: char) -> bool {
        ch.is_alphanumeric() || ch == '_'
    }

    /// Skip whitespace/punct, then the current word — Ctrl+Left semantics.
    /// At the start of a line this steps to the end of the previous line,
    /// mirroring a plain left-arrow's line wrap.
    fn move_word_left(&mut self) {
        if self.cursor.1 == 0 {
            self.move_left();
            return;
        }
        let chars: Vec<char> = self.lines[self.cursor.0].chars().collect();
        let mut i = self.cursor.1;
        while i > 0 && !Self::is_word_char(chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && Self::is_word_char(chars[i - 1]) {
            i -= 1;
        }
        self.cursor.1 = i;
    }

    fn move_word_right(&mut self) {
        let chars: Vec<char> = self.lines[self.cursor.0].chars().collect();
        let n = chars.len();
        if self.cursor.1 >= n {
            self.move_right();
            return;
        }
        let mut i = self.cursor.1;
        while i < n && Self::is_word_char(chars[i]) {
            i += 1;
        }
        while i < n && !Self::is_word_char(chars[i]) {
            i += 1;
        }
        self.cursor.1 = i;
    }

    /// Word boundaries around a caret column on `row`, matching how a
    /// double-click expands selection — runs of word characters and runs of
    /// non-word characters are each their own "word".
    fn word_bounds_at(&self, row: usize, col: usize) -> (usize, usize) {
        let chars: Vec<char> = self.lines[row].chars().collect();
        if chars.is_empty() {
            return (0, 0);
        }
        // A caret at len has no glyph to its right; look at the one to the left.
        let target = if col >= chars.len() {
            chars.len() - 1
        } else {
            col
        };
        let is_word = Self::is_word_char(chars[target]);
        let mut start = target;
        let mut end = target + 1;
        while start > 0 && Self::is_word_char(chars[start - 1]) == is_word {
            start -= 1;
        }
        while end < chars.len() && Self::is_word_char(chars[end]) == is_word {
            end += 1;
        }
        (start, end)
    }

    /// Bump the multi-click counter on a fresh left-button press. Returns the
    /// run length: 1 for a regular click, 2 for double, 3 for triple. Any
    /// further click resets back to 1.
    fn register_click(&mut self, pos: Point) -> u32 {
        let now = Instant::now();
        let threshold = Duration::from_millis(MULTI_CLICK_MS);
        let continues = self.last_click.is_some_and(|(t, p)| {
            now.duration_since(t) <= threshold
                && (p.x - pos.x).abs() <= MULTI_CLICK_SLOP
                && (p.y - pos.y).abs() <= MULTI_CLICK_SLOP
        });
        self.click_count = if continues {
            (self.click_count + 1).min(3)
        } else {
            1
        };
        self.last_click = Some((now, pos));
        self.click_count
    }

    /// Keep the caret visible while the user is actively interacting — every
    /// edit / movement restarts the blink cycle from its "on" phase.
    fn reset_blink(&mut self) {
        self.blink_since = Instant::now();
        self.blink_on = true;
    }

    fn move_home(&mut self) {
        self.cursor.1 = 0;
    }

    fn move_end(&mut self) {
        self.cursor.1 = self.lines[self.cursor.0].chars().count();
    }

    fn move_text_start(&mut self) {
        self.cursor = (0, 0);
    }

    fn move_text_end(&mut self) {
        self.cursor.0 = self.lines.len().saturating_sub(1);
        self.move_end();
    }

    fn move_page(&mut self, delta_pages: i32) {
        let visible = self.visible_rows() as usize;
        let step = visible.saturating_sub(1).max(1);
        let target = if delta_pages > 0 {
            (self.cursor.0 + step * delta_pages as usize).min(self.lines.len().saturating_sub(1))
        } else {
            self.cursor.0.saturating_sub(step * (-delta_pages) as usize)
        };
        self.cursor.0 = target;
        self.clamp_col();
    }

    fn place_cursor_at(&mut self, pos: Point) {
        if self.lines.is_empty() {
            return;
        }
        let text = self.text_area();
        let local_y = (pos.y - text.y - PADDING_Y).max(0);
        let row_offset = (local_y / LINE_HEIGHT) as usize;
        let row = (self.scroll_top() + row_offset).min(self.lines.len() - 1);
        self.cursor.0 = row;

        let text_x = text.x + PADDING_X - self.h_scrollbar.value();
        let target = (pos.x - text_x).max(0);
        let widths = self
            .cumulative_widths
            .get(&row)
            .cloned()
            .unwrap_or_else(|| vec![0]);
        let mut best_col = 0;
        let mut best_delta = i32::MAX;
        for (col, w) in widths.iter().enumerate() {
            let delta = (*w - target).abs();
            if delta < best_delta {
                best_delta = delta;
                best_col = col;
            }
        }
        self.cursor.1 = best_col;
    }

    // ---------------------------------------------------------------- input method

    /// Whether the editor takes text now: it has the focus, and an edit can
    /// land — not read-only, and no right-click menu in the way.
    fn takes_text(&self) -> bool {
        self.focused && self.enabled && !self.read_only && !self.menu.is_open()
    }

    /// Where the input method's candidate window and popups belong: the
    /// caret, in window coordinates — or, while something is being composed,
    /// the composition, which starts at the caret. As of the last paint,
    /// which measured the visible lines.
    fn ime_area(&self) -> Rect {
        let text = self.text_area();
        let (row, col) = self.cursor;
        let prefix_w = self
            .cumulative_widths
            .get(&row)
            .and_then(|widths| widths.get(col))
            .copied()
            .unwrap_or(0);
        let x = text.x + PADDING_X - self.h_scrollbar.value() + prefix_w;
        let x = x.clamp(text.x, (text.right() - 1).max(text.x));
        let offset = row as i64 - self.scroll_top() as i64;
        let offset = offset.clamp(0, i64::from(self.visible_rows() - 1)) as i32;
        let y = text.y + PADDING_Y + offset * LINE_HEIGHT;
        let w = self.preedit_w.clamp(1, (text.right() - x).max(1));
        Rect::new(x, y, w, LINE_HEIGHT)
    }

    /// Show `text` as the composition in progress. Returns whether that
    /// changed anything.
    fn set_preedit(&mut self, text: &str, cursor: Option<(usize, usize)>) -> bool {
        if self.preedit == text && self.preedit_cursor == cursor {
            return false;
        }
        self.preedit = text.to_string();
        self.preedit_cursor = cursor;
        if text.is_empty() {
            self.preedit_w = 0;
        }
        true
    }

    /// Put text the input method committed in place of the selection, as if
    /// it had been typed — one undo step with the typing around it. Line
    /// breaks and tabs go in; other control characters are left out.
    fn commit_text(&mut self, text: &str) {
        let text: String = text
            .chars()
            .filter(|&c| c == '\n' || c == '\t' || !c.is_control())
            .collect();
        if !text.is_empty() {
            self.replace_selection(&text, EditKind::Typing);
        }
    }

    /// Paint row `row` with the composition in progress at the caret,
    /// underlined — the part the input method highlights, if any, twice as
    /// thick — and the caret where the input method has it, `caret` pixels
    /// into the composition.
    fn paint_composing(
        &self,
        painter: &mut Painter,
        theme: &Theme,
        (row, text_x, y): (usize, i32, i32),
        caret: Option<i32>,
    ) {
        let line = &self.lines[row];
        let (before, after) = line.split_at(char_to_byte(line, self.cursor.1));
        let at = text_x
            + self
                .cumulative_widths
                .get(&row)
                .and_then(|widths| widths.get(self.cursor.1))
                .copied()
                .unwrap_or(0);
        let mono = |painter: &mut Painter, x: i32, text: &str| {
            painter.text_styled(
                x,
                y,
                text,
                self.font_size,
                theme.text,
                FontFamily::Mono,
                FontStyle::Regular,
            );
        };
        mono(painter, text_x, before);
        mono(painter, at, &self.preedit);
        mono(painter, at + self.preedit_w, after);

        let underline_y = y + LINE_HEIGHT - 1;
        painter.h_line(at, underline_y, self.preedit_w, theme.text);
        match (self.preedit_cursor, caret) {
            (Some((start, end)), _) if start < end => {
                let measure = |i| {
                    painter
                        .measure_text_styled(
                            prefix(&self.preedit, i),
                            self.font_size,
                            FontFamily::Mono,
                            FontStyle::Regular,
                        )
                        .w
                };
                let (x0, x1) = (measure(start), measure(end));
                painter.h_line(at + x0, underline_y - 1, x1 - x0, theme.text);
            }
            (_, Some(caret)) if self.blink_on => {
                painter.v_line(at + caret, y, LINE_HEIGHT, theme.text);
            }
            _ => {}
        }
    }
}

impl Widget for TextEditor {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        self.sync_scrollbar();
        let text = self.text_area();

        // Sunken field with 1-px outer border around the whole widget (text
        // area + scrollbar live inside) — the background when live, the face
        // when disabled, and a touch of the face when read-only.
        let field_bg = if !self.enabled {
            theme.face
        } else if self.read_only {
            theme.background.mix(theme.face, READ_ONLY_TINT)
        } else {
            theme.background
        };
        painter.fill_rect(text, field_bg);
        // The bevel + border self-manage the crisp physical-pixel pass at
        // fractional scales; an edge that sits on a scrollbar's own border
        // (see `text_area`) is merged — the field's line lands on the very
        // device pixels the scrollbar's line occupies.
        let merged = self.merged_edges();
        painter.sunken_bevel_merged(text, merged, theme.highlight, theme.shadow);
        painter.stroke_rect_merged(text, merged, theme.border);

        let text_y0 = text.y + PADDING_Y;
        let visible = self.visible_rows() as usize;
        let scroll_top = self.scroll_top();

        // Rebuild cumulative caret offsets only for visible rows. Each row is a
        // single O(n) pass over the font's cached per-glyph advances — not the
        // old O(n²) "remeasure every prefix" loop, which made a 500-column line
        // cost ~125k glyph lookups *per frame* and dominated scroll/resize.
        self.cumulative_widths.clear();
        for row_offset in 0..visible {
            let row = scroll_top + row_offset;
            if row >= self.lines.len() {
                break;
            }
            let widths = painter.cumulative_widths(
                &self.lines[row],
                self.font_size,
                FontFamily::Mono,
                FontStyle::Regular,
            );
            self.cumulative_widths.insert(row, widths);
        }

        // A composition in progress goes in at the caret, pushing the rest of
        // its line along; the view follows the input method's caret in it.
        let composing = self.takes_text() && !self.preedit.is_empty();
        let mut preedit_caret = None;
        self.preedit_w = 0;
        if composing {
            let measure = |text: &str| {
                painter
                    .measure_text_styled(text, self.font_size, FontFamily::Mono, FontStyle::Regular)
                    .w
            };
            self.preedit_w = measure(&self.preedit);
            preedit_caret = self
                .preedit_cursor
                .map(|(_, end)| measure(prefix(&self.preedit, end)));
        }

        // Settle the horizontal scroll before anything is placed by it.
        self.sync_h_scrollbar(painter);
        if std::mem::take(&mut self.reveal_caret)
            && let Some(widths) = self.cumulative_widths.get(&self.cursor.0)
        {
            let caret = widths.get(self.cursor.1).or(widths.last()).copied();
            let in_preedit = preedit_caret.unwrap_or(self.preedit_w);
            self.reveal_caret_x(caret.unwrap_or(0) + in_preedit);
        }
        let text_x = text.x + PADDING_X - self.h_scrollbar.value();
        // Text scrolled sideways stops at the bevel, not at the padding and
        // not, as a long line would otherwise, somewhere past the field.
        let clip = painter.push_clip_frame(text, 2, merged);

        // The composition replaces the selection when it is committed, so the
        // selection isn't drawn in the meantime.
        let selection = if composing {
            None
        } else {
            self.selection_range()
        };
        for row_offset in 0..visible {
            let row = scroll_top + row_offset;
            if row >= self.lines.len() {
                break;
            }
            let y = text_y0 + row_offset as i32 * LINE_HEIGHT;
            if composing && row == self.cursor.0 {
                self.paint_composing(painter, theme, (row, text_x, y), preedit_caret);
            } else if self.enabled {
                self.paint_line(painter, theme, row, text_x, y, selection);
            } else {
                // Disabled: plain greyed text, no selection band.
                painter.text_styled(
                    text_x,
                    y,
                    &self.lines[row],
                    self.font_size,
                    theme.disabled_text,
                    FontFamily::Mono,
                    FontStyle::Regular,
                );
            }
        }

        let (crow, ccol) = self.cursor;
        // A composition draws the caret where the input method has it.
        if self.enabled && !composing && crow >= scroll_top && crow < scroll_top + visible {
            let prefix_w = self
                .cumulative_widths
                .get(&crow)
                .and_then(|widths| widths.get(ccol))
                .copied()
                .unwrap_or(0);
            let cx = text_x + prefix_w;
            let cy = text_y0 + (crow - scroll_top) as i32 * LINE_HEIGHT;
            if self.focused {
                if self.blink_on {
                    painter.v_line(cx, cy, LINE_HEIGHT, theme.text);
                }
            } else if self.unfocused_caret {
                // Unfocused: a small wedge at the bottom of the line marks
                // where the caret would land if the user clicked back in.
                draw_unfocused_caret(painter, cx, cy + LINE_HEIGHT - 2, theme.text);
            }
        }
        painter.restore_clip(clip);

        // The corner the two scrollbars leave open is a blank square in their
        // frame; its top and left lines are the scrollbars' own.
        if let Some(corner) = self.corner() {
            painter.fill_rect(corner, theme.face);
            let merged = Merged {
                left: true,
                top: true,
                ..Merged::NONE
            };
            painter.stroke_rect_merged(corner, merged, theme.border);
        }
        // Scrollbars last so they sit on top of the field's edges.
        self.v_scrollbar.paint(painter, theme);
        if self.show_h_scrollbar {
            self.h_scrollbar.paint(painter, theme);
        }
        // Nothing lands on the field here — this is where an open right-click
        // menu measures itself for the popup window it draws into.
        self.menu.paint(painter, theme);
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.menu.paint_overlay(painter, theme);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if !self.enabled {
            return;
        }
        self.handle(event, ctx);
        // Focused and editable, the editor takes text — through the input
        // method, too — and says so on every event it gets, with where its
        // caret is now. Not while its right-click menu has the keyboard.
        if self.takes_text() {
            ctx.set_ime_area(self.ime_area());
        }
    }

    fn captures_pointer(&self) -> bool {
        // The open menu keeps the pointer too, so it behaves modally.
        self.drag_active
            || self.menu.is_open()
            || self.v_scrollbar.captures_pointer()
            || self.h_scrollbar.captures_pointer()
    }

    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.menu.collect_popups(out);
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.v_scrollbar);
        f(&mut self.h_scrollbar);
        f(&mut self.menu);
    }

    fn focusable(&self) -> bool {
        self.enabled
    }

    fn set_focused(&mut self, focused: bool) {
        let was_focused = self.focused;
        if was_focused != focused {
            self.redraw.request();
        }
        self.focused = focused;
        if focused {
            if !was_focused {
                self.reset_blink();
            }
        } else {
            // Don't carry a stale click history across focus losses — that
            // would let a re-entry click count as a "double" even though the
            // intervening focus change broke the user's gesture.
            self.last_click = None;
            self.click_count = 0;
            self.drag_active = false;
            // A composition doesn't follow the focus out: the runtime turns
            // the input method off, or tells whichever field has the focus now.
            self.set_preedit("", None);
        }
    }

    fn wants_ticks(&self) -> bool {
        // Steady-state ticks for the caret blink. The embedded scrollbar's
        // own auto-repeat doesn't need forwarding here — it pushes a tick
        // request through the `EventCtx` itself (see `EventCtx::request_tick`).
        self.focused && self.enabled
    }

    fn layout(&mut self, bounds: Rect) {
        if self.rect != bounds {
            self.redraw.request_moved();
        }
        self.rect = bounds;
        // Carve the rightmost column for the vertical scrollbar and, if it is
        // shown, the bottom row for the horizontal one; the rest is the text
        // area. Where both are shown each stops a pixel into the corner square
        // between them, so its frame can share their end lines.
        let across = if self.show_h_scrollbar {
            SCROLLBAR_THICKNESS - 1
        } else {
            0
        };
        self.v_scrollbar.set_rect(Rect::new(
            bounds.right() - SCROLLBAR_THICKNESS,
            bounds.y,
            SCROLLBAR_THICKNESS,
            bounds.h - across,
        ));
        self.h_scrollbar.set_rect(if self.show_h_scrollbar {
            Rect::new(
                bounds.x,
                bounds.bottom() - SCROLLBAR_THICKNESS,
                bounds.w - across,
                SCROLLBAR_THICKNESS,
            )
        } else {
            Rect::new(0, 0, 0, 0)
        });
        // Scrolling either way moves only the text: the editor repaints, and
        // nothing else.
        self.v_scrollbar.set_content_rect(Some(bounds));
        self.h_scrollbar.set_content_rect(Some(bounds));
        // Re-sync the scrollbar's range to the new viewport height and clamp the
        // current scroll into it — but DON'T snap the view to the caret. A
        // layout pass fires for reasons unrelated to editing: on Wayland the
        // compositor sends a `configure` (hence a relayout) every time the
        // window's activation state changes, so forcing the cursor into view
        // here would yank a wheel-scrolled view back to the caret (line 0 for a
        // freshly opened file) the moment the window lost or regained focus.
        self.sync_scrollbar();
    }
}

impl TextEditor {
    fn handle(&mut self, event: &Event, ctx: &mut EventCtx) {
        // The open right-click menu owns the pointer and the keyboard.
        if self.menu.is_open() {
            self.menu.event(event, ctx);
            if let Some(command) = self.menu_pick.take() {
                self.run_menu_command(command);
                ctx.request_paint();
            }
            // Only a right-press outside the menu gets past it, and it is
            // meant to: it opens a fresh menu wherever it landed.
            if ctx.is_consumed() || self.menu.is_open() {
                return;
            }
        }
        // Once a scrollbar is dragging it gets every event until release.
        for bar in [&mut self.v_scrollbar, &mut self.h_scrollbar] {
            if bar.captures_pointer() {
                bar.event(event, ctx);
                return;
            }
        }
        // The wheel scrolls the view whenever the pointer is over the editor,
        // leaving the caret and selection where they are. Each bar takes the
        // delta along its own axis.
        if let Event::Scroll { pos, .. } = event {
            if self.rect.contains(*pos) {
                self.v_scrollbar.event(event, ctx);
                self.h_scrollbar.event(event, ctx);
            }
            return;
        }
        // Otherwise route positional events that land in a scrollbar.
        if let Some(pos) = event.position() {
            for bar in [&mut self.v_scrollbar, &mut self.h_scrollbar] {
                if bar.rect().contains(pos) {
                    bar.event(event, ctx);
                    return;
                }
            }
        }

        // Past the scrollbar routing above, a pointer move is over the text
        // area — show the I-beam so the user sees they can place the caret or
        // select. Covers a selection drag too (the scrollbar would have
        // captured first if one were in progress there).
        if matches!(event, Event::PointerMove { .. }) {
            ctx.set_cursor(Cursor::Text);
        }

        // Everything only changes the editor itself — the text, the caret,
        // the selection, the view of it — and repaints just that. Where a
        // click takes the focus, the container repaints whatever had it.
        match event {
            // A press in the corner between the scrollbars is nobody's.
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            } if self.text_area().contains(*pos) => {
                ctx.request_focus();
                self.coalesce = false;
                let clicks = self.register_click(*pos);
                self.place_cursor_at(*pos);
                match clicks {
                    1 => {
                        self.selection_anchor = Some(self.cursor);
                        self.drag_active = true;
                    }
                    2 => {
                        let row = self.cursor.0;
                        let (s, e) = self.word_bounds_at(row, self.cursor.1);
                        self.selection_anchor = Some((row, s));
                        self.cursor = (row, e);
                    }
                    _ => {
                        self.select_all();
                    }
                }
                self.reset_blink();
                ctx.request_paint_rect(self.rect);
            }
            Event::PointerDown {
                pos,
                button: MouseButton::Right,
                ..
            } if self.context_menu && self.text_area().contains(*pos) => {
                ctx.request_focus();
                self.open_menu(*pos);
                self.reset_blink();
                ctx.request_paint();
            }
            Event::PointerMove { pos } if self.drag_active => {
                self.place_cursor_at(*pos);
                // Dragging past the left or right edge pulls the view along.
                self.reveal_caret = true;
                self.reset_blink();
                ctx.request_paint_rect(self.rect);
            }
            Event::PointerUp {
                button: MouseButton::Left,
                ..
            } if self.drag_active => {
                self.drag_active = false;
                if self.selection_anchor == Some(self.cursor) {
                    self.selection_anchor = None;
                }
                ctx.request_paint_rect(self.rect);
            }
            Event::Char { ch, modifiers } if !modifiers.suppresses_text() => {
                if !self.focused || self.read_only {
                    return;
                }
                if *ch == '\t' || *ch >= ' ' {
                    self.insert_char(*ch);
                    self.ensure_cursor_visible();
                    self.reset_blink();
                    ctx.request_paint_rect(self.rect);
                }
            }
            Event::KeyDown { key, modifiers } if self.focused => {
                if self.scheme.primary_held(*modifiers)
                    && let Key::Char(c) = key
                {
                    let consumed = match c.to_ascii_lowercase() {
                        'c' => {
                            self.copy();
                            true
                        }
                        'x' => {
                            self.cut();
                            self.ensure_cursor_visible();
                            true
                        }
                        'v' => {
                            self.paste();
                            self.ensure_cursor_visible();
                            true
                        }
                        'a' => {
                            self.select_all();
                            true
                        }
                        // Shift+Z redoes everywhere; Ctrl+Y is the PC's own
                        // chord for it, and no shortcut at all on a Mac.
                        'z' if modifiers.shift => {
                            self.redo();
                            self.ensure_cursor_visible();
                            true
                        }
                        'z' => {
                            self.undo();
                            self.ensure_cursor_visible();
                            true
                        }
                        'y' if self.scheme == ModifierScheme::Pc => {
                            self.redo();
                            self.ensure_cursor_visible();
                            true
                        }
                        _ => false,
                    };
                    if consumed {
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                        return;
                    }
                }

                match key {
                    Key::Named(NamedKey::Enter | NamedKey::Backspace | NamedKey::Delete)
                        if self.read_only => {}
                    Key::Named(NamedKey::Enter) => {
                        self.insert_newline();
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::Backspace) => {
                        self.backspace();
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::Delete) => {
                        self.delete_forward();
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::Left) => {
                        self.before_move(modifiers.shift);
                        if self.scheme.arrow_jump_held(*modifiers) {
                            self.move_home();
                        } else if self.scheme.word_move_held(*modifiers) {
                            self.move_word_left();
                        } else {
                            self.move_left();
                        }
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::Right) => {
                        self.before_move(modifiers.shift);
                        if self.scheme.arrow_jump_held(*modifiers) {
                            self.move_end();
                        } else if self.scheme.word_move_held(*modifiers) {
                            self.move_word_right();
                        } else {
                            self.move_right();
                        }
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::Up) => {
                        self.before_move(modifiers.shift);
                        if self.scheme.arrow_jump_held(*modifiers) {
                            self.move_text_start();
                        } else {
                            self.move_up();
                        }
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::Down) => {
                        self.before_move(modifiers.shift);
                        if self.scheme.arrow_jump_held(*modifiers) {
                            self.move_text_end();
                        } else {
                            self.move_down();
                        }
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::Home) => {
                        self.before_move(modifiers.shift);
                        if self.scheme.text_end_held(*modifiers) {
                            self.move_text_start();
                        } else {
                            self.move_home();
                        }
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::End) => {
                        self.before_move(modifiers.shift);
                        if self.scheme.text_end_held(*modifiers) {
                            self.move_text_end();
                        } else {
                            self.move_end();
                        }
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::PageUp) => {
                        self.before_move(modifiers.shift);
                        self.move_page(-1);
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::PageDown) => {
                        self.before_move(modifiers.shift);
                        self.move_page(1);
                        self.ensure_cursor_visible();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    _ => {}
                }
            }
            Event::Ime(Ime::Preedit { text, cursor }) if self.takes_text() => {
                if self.set_preedit(text, *cursor) {
                    // The caret goes where the input method has it, in view.
                    self.ensure_cursor_visible();
                    self.reset_blink();
                    ctx.request_paint_rect(self.rect);
                }
            }
            Event::Ime(Ime::Commit(text)) if self.takes_text() => {
                self.set_preedit("", None);
                self.commit_text(text);
                self.ensure_cursor_visible();
                self.reset_blink();
                ctx.request_paint_rect(self.rect);
            }
            Event::Tick => {
                if !self.focused {
                    return;
                }
                let elapsed_ms = self.blink_since.elapsed().as_millis() as u64;
                let on = (elapsed_ms / BLINK_HALF_MS).is_multiple_of(2);
                if on != self.blink_on {
                    self.blink_on = on;
                    // Only the caret's line shows the blink — none, if the
                    // caret is scrolled out of view.
                    if let Some(line) = self.caret_line() {
                        ctx.request_paint_rect(line);
                    }
                }
            }
            _ => {}
        }
    }

    /// The visible line the caret is on, across the text area — what a blink
    /// of the caret, or of a composition's, repaints. `None` while that line
    /// is scrolled out of view.
    fn caret_line(&self) -> Option<Rect> {
        let text = self.text_area();
        let row = self.cursor.0.checked_sub(self.scroll_top())?;
        if row >= self.visible_rows() as usize {
            return None;
        }
        let y = text.y + PADDING_Y + row as i32 * LINE_HEIGHT;
        let bottom = (y + LINE_HEIGHT).min(text.bottom());
        (bottom > y).then(|| Rect::new(text.x, y, text.w, bottom - y))
    }

    fn paint_line(
        &self,
        painter: &mut Painter,
        theme: &Theme,
        row: usize,
        text_x: i32,
        y: i32,
        selection: Option<((usize, usize), (usize, usize))>,
    ) {
        let line = &self.lines[row];
        let widths = self
            .cumulative_widths
            .get(&row)
            .map(|v| v.as_slice())
            .unwrap_or(&[]);
        let total_chars = line.chars().count();

        let row_selection = selection.and_then(|(start, end)| {
            if row < start.0 || row > end.0 {
                return None;
            }
            let s = if row == start.0 { start.1 } else { 0 };
            let e = if row == end.0 { end.1 } else { total_chars };
            if s == e { None } else { Some((s, e)) }
        });
        let row_selection = row_selection.filter(|_| self.focused || self.unfocused_selection);

        // An unfocused field still draws its selection so the user can see
        // what's selected when keyboard focus is elsewhere — but in the muted
        // "inactive" palette (black-on-gray) rather than the active
        // navy-on-white, matching CUA convention. `unfocused_selection`
        // turned off leaves it out, above.
        let (sel_bg, sel_text) = if self.focused {
            (theme.highlight_bg, theme.highlight_text)
        } else {
            (theme.face, theme.text)
        };

        if let Some((s, e)) = row_selection {
            let x0 = widths.get(s).copied().unwrap_or(0);
            let x1 = widths
                .get(e)
                .copied()
                .unwrap_or_else(|| widths.last().copied().unwrap_or(0));
            let extra = if let Some((_start, end)) = selection {
                if row < end.0 { 6 } else { 0 }
            } else {
                0
            };
            painter.fill_rect(
                Rect::new(text_x + x0, y, x1 - x0 + extra, LINE_HEIGHT),
                sel_bg,
            );
        }

        if let Some((s, e)) = row_selection {
            let before: String = line.chars().take(s).collect();
            let middle: String = line.chars().skip(s).take(e - s).collect();
            let after: String = line.chars().skip(e).collect();
            painter.text_styled(
                text_x,
                y,
                &before,
                self.font_size,
                theme.text,
                FontFamily::Mono,
                FontStyle::Regular,
            );
            let middle_x = text_x + widths.get(s).copied().unwrap_or(0);
            painter.text_styled(
                middle_x,
                y,
                &middle,
                self.font_size,
                sel_text,
                FontFamily::Mono,
                FontStyle::Regular,
            );
            let after_x = text_x + widths.get(e).copied().unwrap_or(0);
            painter.text_styled(
                after_x,
                y,
                &after,
                self.font_size,
                theme.text,
                FontFamily::Mono,
                FontStyle::Regular,
            );
        } else {
            painter.text_styled(
                text_x,
                y,
                line,
                self.font_size,
                theme.text,
                FontFamily::Mono,
                FontStyle::Regular,
            );
        }
    }
}

/// Where text inserted at `at` ends: on the same row unless it has line
/// breaks, in which case on the row of its last line.
fn end_of(at: Pos, text: &str) -> Pos {
    match text.rsplit_once('\n') {
        None => (at.0, at.1 + text.chars().count()),
        Some((head, last)) => (at.0 + head.matches('\n').count() + 1, last.chars().count()),
    }
}

/// The start of `text` up to byte `end`, or to the character boundary before
/// it: an input method's cursor is a byte offset into its preedit.
fn prefix(text: &str, end: usize) -> &str {
    let mut end = end.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

fn char_to_byte(line: &str, char_idx: usize) -> usize {
    line.char_indices()
        .nth(char_idx)
        .map(|(b, _)| b)
        .unwrap_or(line.len())
}

/// Small upward wedge: a one-pixel apex with a three-pixel base, with `cx`
/// as the horizontal center and `top_y` the row that holds the apex.
fn draw_unfocused_caret(painter: &mut Painter, cx: i32, top_y: i32, color: Color) {
    painter.pixel(cx, top_y, color);
    painter.pixel(cx - 1, top_y + 1, color);
    painter.pixel(cx, top_y + 1, color);
    painter.pixel(cx + 1, top_y + 1, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Modifiers;

    fn dispatch(editor: &mut TextEditor, event: &Event) {
        let mut ctx = EventCtx::new();
        editor.event(event, &mut ctx);
    }

    /// A wheel-scrolled view must survive a relayout that isn't a resize. On
    /// Wayland the compositor sends a `configure` — and the runtime a relayout —
    /// every time the window's activation state changes, so a `layout()` that
    /// snapped the view to the caret made the notepad example jump back to the
    /// first line the instant the window lost or regained focus.
    #[test]
    fn relayout_preserves_wheel_scroll() {
        let rect = Rect::new(0, 0, 200, 120);
        let text = (0..100)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");

        // A freshly opened document: the caret sits at the top (set_text leaves
        // the cursor on line 0) and the view starts at the top.
        let mut editor = TextEditor::new(rect).with_text(&text);
        editor.layout(rect);
        assert_eq!(editor.cursor, (0, 0));
        assert_eq!(editor.scroll_top(), 0);

        // Wheel down past the first page. The wheel scrolls the view and leaves
        // the caret where it is, so the caret ends up offscreen above the view.
        dispatch(
            &mut editor,
            &Event::Scroll {
                pos: Point::new(100, 60),
                delta_x: 0.0,
                delta_y: 40.0,
            },
        );
        let scrolled = editor.scroll_top();
        assert!(scrolled > 0, "wheel should have moved the view down");
        assert_eq!(editor.cursor, (0, 0), "wheel must not move the caret");

        // The window loses focus: the runtime relayouts at the same size. The
        // view must stay put — not snap back to the caret on line 0.
        editor.layout(rect);
        assert_eq!(
            editor.scroll_top(),
            scrolled,
            "a relayout (e.g. on window focus change) must not jump to the caret"
        );
    }

    fn focused(text: &str) -> TextEditor {
        let mut editor = TextEditor::new(Rect::new(0, 0, 200, 120)).with_text(text);
        editor.set_focused(true);
        editor
    }

    fn type_text(editor: &mut TextEditor, text: &str) {
        for ch in text.chars() {
            dispatch(
                editor,
                &Event::Char {
                    ch,
                    modifiers: Modifiers::default(),
                },
            );
        }
    }

    fn press(editor: &mut TextEditor, key: NamedKey, shift: bool) {
        dispatch(
            editor,
            &Event::KeyDown {
                key: Key::Named(key),
                modifiers: Modifiers {
                    shift,
                    ..Modifiers::default()
                },
            },
        );
    }

    fn chord(editor: &mut TextEditor, key: Key, modifiers: Modifiers) {
        dispatch(editor, &Event::KeyDown { key, modifiers });
    }

    #[test]
    fn mac_shortcuts_take_command_and_option() {
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let cmd = Modifiers {
            logo: true,
            ..Modifiers::default()
        };
        let option = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let mut editor = focused("foo bar").with_scheme(ModifierScheme::Mac);
        press(&mut editor, NamedKey::End, false);
        chord(&mut editor, Key::Named(NamedKey::Left), option);
        type_text(&mut editor, "x");
        assert_eq!(editor.text(), "foo xbar");

        chord(&mut editor, Key::Char('a'), ctrl);
        type_text(&mut editor, "y");
        assert_eq!(editor.text(), "foo xybar");
        chord(&mut editor, Key::Char('a'), cmd);
        type_text(&mut editor, "z");
        assert_eq!(editor.text(), "z");
    }

    #[test]
    fn read_only_paper_is_a_touch_towards_the_face() {
        let theme = Theme::default();
        let tint = theme.background.mix(theme.face, READ_ONLY_TINT);
        assert!(tint != theme.background && tint != theme.face);

        let backend = crate::mock::MockBackend::new(200, 120);
        let shows_tint =
            |editor: &mut TextEditor| backend.render(editor).pixels().contains(&tint.0);
        let new = || TextEditor::new(Rect::new(0, 0, 200, 120));
        assert!(shows_tint(&mut new().with_read_only(true)));
        assert!(!shows_tint(&mut new()));
        assert!(!shows_tint(&mut new().with_enabled(false)));
        assert!(
            !shows_tint(&mut new().with_read_only(true).with_enabled(false)),
            "disabled wins"
        );
    }

    #[test]
    fn read_only_editor_ignores_every_edit() {
        let cmd = Modifiers {
            logo: true,
            ..Modifiers::default()
        };
        let mut editor = focused("ab\ncd")
            .with_scheme(ModifierScheme::Mac)
            .with_read_only(true);
        assert!(
            editor.focusable(),
            "a read-only editor still takes the focus"
        );

        type_text(&mut editor, "x\t");
        press(&mut editor, NamedKey::Enter, false);
        press(&mut editor, NamedKey::Delete, false);
        press(&mut editor, NamedKey::End, false);
        press(&mut editor, NamedKey::Backspace, false);
        chord(&mut editor, Key::Char('a'), cmd);
        chord(&mut editor, Key::Char('x'), cmd);
        chord(&mut editor, Key::Char('v'), cmd);
        press(&mut editor, NamedKey::Delete, false);
        editor.cut();
        editor.paste();
        assert_eq!(editor.text(), "ab\ncd");
        assert_eq!(
            editor.selected_text().as_deref(),
            Some("ab\ncd"),
            "selecting still works"
        );

        // The program itself may still replace the text.
        editor.set_text("ef");
        assert_eq!(editor.text(), "ef");

        editor.set_read_only(false);
        type_text(&mut editor, "x");
        assert_eq!(editor.text(), "xef");
    }

    fn mac(text: &str) -> TextEditor {
        focused(text).with_scheme(ModifierScheme::Mac)
    }

    #[test]
    fn command_and_an_arrow_jump_to_the_ends_on_a_mac() {
        let cmd = Modifiers {
            logo: true,
            ..Modifiers::default()
        };
        let arrow = |editor: &mut TextEditor, key, shift| {
            chord(editor, Key::Named(key), Modifiers { shift, ..cmd });
        };
        let mut editor = mac("ab\ncd\nef");
        arrow(&mut editor, NamedKey::Down, false);
        type_text(&mut editor, "1");
        assert_eq!(editor.text(), "ab\ncd\nef1");
        arrow(&mut editor, NamedKey::Up, false);
        type_text(&mut editor, "2");
        assert_eq!(editor.text(), "2ab\ncd\nef1");
        arrow(&mut editor, NamedKey::Right, false);
        type_text(&mut editor, "3");
        assert_eq!(editor.text(), "2ab3\ncd\nef1");
        arrow(&mut editor, NamedKey::Left, false);
        type_text(&mut editor, "4");
        assert_eq!(editor.text(), "42ab3\ncd\nef1");

        // With Shift the way there is selected.
        arrow(&mut editor, NamedKey::Down, true);
        type_text(&mut editor, "5");
        assert_eq!(editor.text(), "45");

        // Elsewhere Ctrl and an arrow mean something else, or nothing.
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let mut editor = focused("ab\ncd").with_scheme(ModifierScheme::Pc);
        chord(&mut editor, Key::Named(NamedKey::Down), ctrl);
        type_text(&mut editor, "x");
        assert_eq!(editor.text(), "ab\nxcd", "one line down, as without Ctrl");
    }

    #[test]
    fn ctrl_home_and_end_reach_the_ends_of_the_text_on_a_pc() {
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let mut editor = focused("ab\ncd\nef").with_scheme(ModifierScheme::Pc);
        chord(&mut editor, Key::Named(NamedKey::End), ctrl);
        type_text(&mut editor, "1");
        assert_eq!(editor.text(), "ab\ncd\nef1");
        chord(&mut editor, Key::Named(NamedKey::Home), ctrl);
        type_text(&mut editor, "2");
        assert_eq!(editor.text(), "2ab\ncd\nef1");

        let shifted = Modifiers {
            shift: true,
            ..ctrl
        };
        chord(&mut editor, Key::Named(NamedKey::End), shifted);
        type_text(&mut editor, "3");
        assert_eq!(editor.text(), "23");

        // Without Ctrl they stay on the line.
        let mut editor = focused("ab\ncd").with_scheme(ModifierScheme::Pc);
        press(&mut editor, NamedKey::End, false);
        type_text(&mut editor, "x");
        assert_eq!(editor.text(), "abx\ncd");
    }

    /// A 200×120 window to paint an editor in, with the bundled monospace
    /// font — horizontal scrolling is measured in its pixels. The fixtures are
    /// excluded from the published crate, so a test that needs them stands
    /// aside when they are not there rather than failing.
    fn backend() -> Option<crate::mock::MockBackend> {
        let mono = std::fs::read("tests/fonts/DejaVuSansMono.ttf").ok()?;
        let mono = crate::font::Font::from_sans_bytes(mono)?;
        Some(crate::mock::MockBackend::new(200, 120).with_mono_font(mono))
    }

    fn wheel(editor: &mut TextEditor, delta_x: f32) {
        dispatch(
            editor,
            &Event::Scroll {
                pos: Point::new(100, 60),
                delta_x,
                delta_y: 0.0,
            },
        );
    }

    fn click(editor: &mut TextEditor, x: i32, y: i32) {
        let (pos, button) = (Point::new(x, y), MouseButton::Left);
        let modifiers = Modifiers::default();
        dispatch(
            editor,
            &Event::PointerDown {
                pos,
                button,
                modifiers,
            },
        );
        dispatch(
            editor,
            &Event::PointerUp {
                pos,
                button,
                modifiers,
            },
        );
    }

    /// What an Edit menu calls has to scroll to where it left the caret, as the
    /// same edit made from the keyboard does. `cut` and `paste` go the same way
    /// as `delete`, but through the system clipboard, so they stay out of this.
    #[test]
    fn an_edit_through_the_api_brings_the_caret_into_view() {
        let text: Vec<String> = (0..100).map(|n| format!("line {n}")).collect();
        let mut editor = focused(&text.join("\n"));
        editor.layout(Rect::new(0, 0, 200, 120));
        let in_view = |editor: &TextEditor| {
            let (top, rows) = (editor.scroll_top(), editor.visible_rows() as usize);
            (top..top + rows).contains(&editor.cursor.0)
        };
        let away = |editor: &mut TextEditor, top: usize| {
            editor.set_scroll_top(top);
            assert!(!in_view(editor));
        };

        // Type on the last line, look at the top, take the typing back.
        editor.cursor = (99, 0);
        type_text(&mut editor, "x");
        away(&mut editor, 0);
        editor.undo();
        assert!(in_view(&editor), "undo");
        away(&mut editor, 0);
        editor.redo();
        assert!(in_view(&editor), "redo");

        // Select the first lines, look at the bottom, remove them. `cut` ends
        // the same way, but would leave them on the system clipboard.
        editor.selection_anchor = Some((0, 0));
        editor.cursor = (2, 0);
        away(&mut editor, 80);
        editor.delete();
        assert!(in_view(&editor), "delete");
    }

    #[test]
    fn unfocused_caret_can_be_hidden() {
        let backend = crate::mock::MockBackend::new(200, 120);
        let paint = |editor: &mut TextEditor| backend.render(editor).pixels().to_vec();
        let new = || TextEditor::new(Rect::new(0, 0, 200, 120)).with_text("abc");

        // What the field looks like with no caret at all: focused, in the
        // dark half of the blink.
        let mut bare = new();
        bare.set_focused(true);
        bare.blink_on = false;
        let bare = paint(&mut bare);

        assert_ne!(paint(&mut new()), bare, "the wedge marks the caret");
        assert_eq!(paint(&mut new().with_unfocused_caret(false)), bare);
    }

    #[test]
    fn unfocused_selection_can_be_hidden() {
        // The band is as wide as the text, so this takes a font.
        let Some(backend) = backend() else { return };
        let paint = |editor: &mut TextEditor| backend.render(editor).pixels().to_vec();
        // No wedge, so only the selection can tell two paints apart.
        let new = || {
            TextEditor::new(Rect::new(0, 0, 200, 120))
                .with_text("abc")
                .with_unfocused_caret(false)
        };
        let plain = paint(&mut new());

        let mut editor = new();
        editor.select_all();
        assert_ne!(paint(&mut editor), plain, "shown, muted, by default");

        editor.set_unfocused_selection(false);
        assert_eq!(paint(&mut editor), plain);

        // Hidden, not dropped: it is back with the focus.
        editor.set_focused(true);
        editor.blink_on = false;
        assert_ne!(paint(&mut editor), plain);
        assert!(editor.has_selection());
    }

    const LONG: &str = "0123456789012345678901234567890123456789012345678901234567890123456789";

    #[test]
    fn view_follows_the_caret_along_a_long_line() {
        let Some(backend) = backend() else { return };
        let mut editor = focused(&format!("short\n{LONG}"));
        backend.render(&mut editor);
        assert_eq!(editor.h_scrollbar.value(), 0);
        let (view, widest) = (editor.view_width(), editor.widest_line.unwrap());
        assert!(widest > view, "the second line is wider than the field");
        assert_eq!(editor.h_scrollbar.max(), widest + 1 - view);

        // End of the long line: scrolled all the way, caret on the last pixel.
        press(&mut editor, NamedKey::Down, false);
        press(&mut editor, NamedKey::End, false);
        backend.render(&mut editor);
        assert_eq!(editor.h_scrollbar.value(), editor.h_scrollbar.max());

        // A few columns back the caret is still in view: nothing moves.
        for _ in 0..5 {
            press(&mut editor, NamedKey::Left, false);
        }
        backend.render(&mut editor);
        assert_eq!(editor.h_scrollbar.value(), editor.h_scrollbar.max());

        // The short line above ends left of the view, which follows.
        press(&mut editor, NamedKey::Up, false);
        backend.render(&mut editor);
        let caret = editor.cumulative_widths[&0][5];
        assert_eq!(editor.h_scrollbar.value(), caret);

        press(&mut editor, NamedKey::Home, false);
        backend.render(&mut editor);
        assert_eq!(editor.h_scrollbar.value(), 0);
    }

    #[test]
    fn wheel_scrolls_sideways_without_moving_the_caret() {
        let Some(backend) = backend() else { return };
        let mut editor = focused(LONG);
        backend.render(&mut editor);

        wheel(&mut editor, 3.0);
        let column = editor.cumulative_widths[&0][1];
        assert_eq!(editor.h_scrollbar.value(), 3 * column, "a line is a column");
        assert_eq!(editor.cursor, (0, 0));
        // A repaint for any other reason must not snap back to the caret.
        backend.render(&mut editor);
        assert_eq!(editor.h_scrollbar.value(), 3 * column);

        wheel(&mut editor, 1000.0);
        assert_eq!(editor.h_scrollbar.value(), editor.h_scrollbar.max());
        wheel(&mut editor, -1000.0);
        assert_eq!(editor.h_scrollbar.value(), 0);
    }

    #[test]
    fn click_lands_on_the_column_under_it_when_scrolled() {
        let Some(backend) = backend() else { return };
        let mut editor = focused(LONG);
        backend.render(&mut editor);
        wheel(&mut editor, 10.0);
        backend.render(&mut editor);

        // The left end of the text now shows column 10.
        click(&mut editor, PADDING_X, PADDING_Y + 2);
        assert_eq!(editor.cursor, (0, 10));
    }

    #[test]
    fn scroll_range_tracks_the_widest_line_through_edits() {
        let Some(backend) = backend() else { return };
        let mut editor = mac(&format!("{LONG}\n{LONG}{LONG}"));
        backend.render(&mut editor);
        let end = |editor: &TextEditor, row| editor.cumulative_widths[&row].last().copied();
        let (one, two) = (end(&editor, 0), end(&editor, 1));
        assert_eq!(editor.widest_line, two);

        // Typing at the end of the widest line widens the range…
        press(&mut editor, NamedKey::Down, false);
        press(&mut editor, NamedKey::End, false);
        type_text(&mut editor, "xx");
        backend.render(&mut editor);
        let wider = end(&editor, 1);
        assert!(wider > two);
        assert_eq!(editor.widest_line, wider);
        assert_eq!(editor.h_scrollbar.value(), editor.h_scrollbar.max());

        // …and with that line gone the other one sets it, pulling the view
        // back inside.
        press(&mut editor, NamedKey::Home, true);
        press(&mut editor, NamedKey::Backspace, false);
        backend.render(&mut editor);
        assert_eq!(editor.widest_line, one);
        assert!(editor.h_scrollbar.value() <= editor.h_scrollbar.max());

        // Undo puts the line back, and its width with it.
        editor.undo();
        backend.render(&mut editor);
        assert_eq!(editor.widest_line, wider);

        editor.set_text("short");
        backend.render(&mut editor);
        assert_eq!(editor.h_scrollbar.max(), 0);
        assert_eq!(editor.h_scrollbar.value(), 0);
    }

    #[test]
    fn horizontal_scrollbar_takes_the_bottom_row() {
        let rect = Rect::new(0, 0, 200, 120);
        let mut editor = TextEditor::new(rect);
        editor.layout(rect);
        assert_eq!(editor.text_area(), Rect::new(0, 0, 185, 120));
        assert_eq!(editor.corner(), None);
        let rows = editor.visible_rows();

        editor.set_horizontal_scrollbar(true);
        assert_eq!(editor.text_area(), Rect::new(0, 0, 185, 105));
        assert_eq!(editor.v_scrollbar.rect(), Rect::new(184, 0, 16, 105));
        assert_eq!(editor.h_scrollbar.rect(), Rect::new(0, 104, 185, 16));
        assert_eq!(editor.corner(), Some(Rect::new(184, 104, 16, 16)));
        assert_eq!(editor.visible_rows(), rows - 1);

        // A press in the corner neither focuses the editor nor moves the caret.
        let mut editor = editor.with_text("ab\ncd");
        let mut ctx = EventCtx::new();
        editor.event(
            &Event::PointerDown {
                pos: Point::new(190, 110),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
        );
        assert!(!ctx.is_focus_requested());
        assert_eq!(editor.cursor, (0, 0));
    }

    fn cmd(shift: bool) -> Modifiers {
        Modifiers {
            logo: true,
            shift,
            ..Modifiers::default()
        }
    }

    #[test]
    fn undo_takes_back_a_run_of_typing_at_once() {
        let mut editor = mac("");
        assert!(!editor.can_undo());
        type_text(&mut editor, "hello");
        assert!(editor.can_undo() && !editor.can_redo());

        chord(&mut editor, Key::Char('z'), cmd(false));
        assert_eq!(editor.text(), "");
        assert!(!editor.can_undo() && editor.can_redo());

        chord(&mut editor, Key::Char('z'), cmd(true));
        assert_eq!(editor.text(), "hello");
        assert_eq!(editor.cursor, (0, 5));
        assert!(editor.can_undo() && !editor.can_redo());
    }

    #[test]
    fn moving_the_caret_ends_a_run() {
        let mut editor = mac("");
        type_text(&mut editor, "ab");
        press(&mut editor, NamedKey::Left, false);
        press(&mut editor, NamedKey::Right, false);
        type_text(&mut editor, "cd");
        press(&mut editor, NamedKey::Enter, false);
        type_text(&mut editor, "ef");
        assert_eq!(editor.text(), "abcd\nef");

        // "ef", the line break, "cd" and "ab" are four steps.
        for expected in ["abcd\n", "abcd", "ab", ""] {
            editor.undo();
            assert_eq!(editor.text(), expected);
        }
        editor.undo();
        assert_eq!(editor.text(), "", "nothing left to undo");
    }

    #[test]
    fn undo_puts_a_replaced_selection_back_selected() {
        let mut editor = mac("one two");
        press(&mut editor, NamedKey::End, false);
        for _ in 0..3 {
            press(&mut editor, NamedKey::Left, true);
        }
        type_text(&mut editor, "2!");
        assert_eq!(editor.text(), "one 2!");

        editor.undo();
        assert_eq!(editor.text(), "one two");
        assert_eq!(editor.selected_text().as_deref(), Some("two"));

        editor.redo();
        assert_eq!(editor.text(), "one 2!");
        assert_eq!(editor.cursor, (0, 6));
        assert_eq!(editor.selected_text(), None);
    }

    #[test]
    fn runs_of_backspace_and_delete_are_one_step_each() {
        let mut editor = mac("ab\ncd\nef");
        press(&mut editor, NamedKey::Down, false);
        press(&mut editor, NamedKey::End, false);
        // Backspace through "cd" and the line break before it…
        for _ in 0..3 {
            press(&mut editor, NamedKey::Backspace, false);
        }
        assert_eq!(editor.text(), "ab\nef");
        // …then Delete through the line break after it and the "e".
        for _ in 0..2 {
            press(&mut editor, NamedKey::Delete, false);
        }
        assert_eq!(editor.text(), "abf");

        editor.undo();
        assert_eq!(editor.text(), "ab\nef");
        assert_eq!(editor.cursor, (0, 2));
        editor.undo();
        assert_eq!(editor.text(), "ab\ncd\nef");
        assert_eq!(editor.cursor, (1, 2));
        editor.redo();
        editor.redo();
        assert_eq!(editor.text(), "abf");
    }

    #[test]
    fn an_edit_after_undo_drops_the_redo() {
        let mut editor = mac("");
        type_text(&mut editor, "a");
        editor.undo();
        type_text(&mut editor, "b");
        assert!(!editor.can_redo());
        editor.redo();
        assert_eq!(editor.text(), "b");
        // The undone "a" must not have grown into the new step either.
        editor.undo();
        assert_eq!(editor.text(), "");
        assert!(!editor.can_undo());
    }

    #[test]
    fn typing_after_an_undo_is_a_step_of_its_own() {
        let mut editor = mac("");
        type_text(&mut editor, "a");
        press(&mut editor, NamedKey::Enter, false);
        // Back on the first line, right where the "a" step left the caret.
        editor.undo();
        type_text(&mut editor, "b");
        editor.undo();
        assert_eq!(editor.text(), "a");
    }

    #[test]
    fn a_multi_line_replacement_undoes_whole() {
        let mut editor = mac("ab\ncd\nef");
        press(&mut editor, NamedKey::Right, false);
        press(&mut editor, NamedKey::Down, true);
        press(&mut editor, NamedKey::Down, true);
        // What a paste does with the clipboard's text.
        editor.replace_selection("1\n2\n3\n4", EditKind::Other);
        assert_eq!(editor.text(), "a1\n2\n3\n4f");
        assert_eq!(editor.cursor, (3, 1));

        editor.undo();
        assert_eq!(editor.text(), "ab\ncd\nef");
        assert_eq!(editor.selected_text().as_deref(), Some("b\ncd\ne"));
        editor.redo();
        assert_eq!(editor.text(), "a1\n2\n3\n4f");
        assert_eq!(editor.cursor, (3, 1));
    }

    #[test]
    fn edit_menu_can_ask_and_delete() {
        let mut editor = mac("");
        assert!(editor.is_empty() && !editor.has_selection());
        editor.delete();
        assert!(!editor.can_undo(), "deleting nothing is not an edit");

        type_text(&mut editor, "one two");
        assert!(!editor.is_empty() && !editor.has_selection());
        editor.delete();
        assert_eq!(editor.text(), "one two", "no selection, nothing deleted");

        for _ in 0..3 {
            press(&mut editor, NamedKey::Left, true);
        }
        assert!(editor.has_selection());
        editor.delete();
        assert_eq!(editor.text(), "one ");
        assert!(!editor.has_selection());
        editor.undo();
        assert_eq!(editor.text(), "one two");

        editor.set_read_only(true);
        assert!(editor.has_selection());
        editor.delete();
        assert_eq!(editor.text(), "one two");

        editor.set_text("\n");
        assert!(!editor.is_empty(), "a line break is text too");
    }

    fn right_click(editor: &mut TextEditor, x: i32, y: i32) -> EventCtx {
        let mut ctx = EventCtx::new();
        editor.event(
            &Event::PointerDown {
                pos: Point::new(x, y),
                button: MouseButton::Right,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
        );
        ctx
    }

    /// Pick from the open menu by an item's underlined letter.
    fn pick(editor: &mut TextEditor, mnemonic: char) {
        chord(editor, Key::Char(mnemonic), Modifiers::default());
    }

    #[test]
    fn right_click_opens_the_editing_menu() {
        let mut editor = TextEditor::new(Rect::new(0, 0, 200, 120)).with_text("one two");
        editor.layout(Rect::new(0, 0, 200, 120));
        assert!(!editor.captures_pointer());

        let ctx = right_click(&mut editor, 50, 8);
        assert!(ctx.is_focus_requested(), "the click focuses the editor");
        assert!(editor.menu.is_open());
        assert!(editor.captures_pointer(), "the menu keeps the pointer");
        let mut popups = Vec::new();
        editor.collect_popups(&mut popups);
        assert!(popups.is_empty(), "no popup before the menu is measured");

        // While it is up the menu owns the keyboard: nothing is typed.
        type_text(&mut editor, "x");
        assert_eq!(editor.text(), "one two");

        pick(&mut editor, 'a');
        assert!(!editor.menu.is_open());
        assert_eq!(editor.selected_text().as_deref(), Some("one two"));

        right_click(&mut editor, 50, 8);
        press(&mut editor, NamedKey::Escape, false);
        assert!(!editor.menu.is_open() && !editor.captures_pointer());
    }

    #[test]
    fn menu_edits_and_undoes() {
        let mut editor = mac("one two");
        editor.select_all();
        // Nothing was painted, so the click maps to the start of the text —
        // which lies in the selection, and a click on the selection keeps it.
        right_click(&mut editor, 50, 8);
        assert!(editor.has_selection());
        pick(&mut editor, 'd');
        assert_eq!(editor.text(), "");

        right_click(&mut editor, 50, 8);
        pick(&mut editor, 'u');
        assert_eq!(editor.text(), "one two");
    }

    #[test]
    fn right_click_outside_the_selection_moves_the_caret() {
        let Some(backend) = backend() else { return };
        let mut editor = focused("one two\nthree");
        press(&mut editor, NamedKey::Right, true);
        press(&mut editor, NamedKey::Right, true);
        backend.render(&mut editor);
        let column = editor.cumulative_widths[&0][1];

        // On the selected "on": it stays selected.
        right_click(&mut editor, PADDING_X + column, PADDING_Y + 2);
        assert_eq!(editor.selected_text().as_deref(), Some("on"));
        press(&mut editor, NamedKey::Escape, false);

        // On the second line: the selection goes and the caret lands there.
        right_click(
            &mut editor,
            PADDING_X + 3 * column,
            PADDING_Y + LINE_HEIGHT + 2,
        );
        assert!(!editor.has_selection());
        assert_eq!(editor.cursor, (1, 3));

        // Once painted the menu asks for its popup window.
        backend.render(&mut editor);
        let mut popups = Vec::new();
        editor.collect_popups(&mut popups);
        assert_eq!(popups.len(), 1);
    }

    #[test]
    fn menu_of_a_read_only_editor_only_copies_and_selects() {
        let mut editor = mac("one two").with_read_only(true);
        editor.select_all();
        for mnemonic in ['u', 't', 'p', 'd'] {
            right_click(&mut editor, 50, 8);
            pick(&mut editor, mnemonic);
            assert!(editor.menu.is_open(), "a greyed item is not picked");
            press(&mut editor, NamedKey::Escape, false);
        }
        assert_eq!(editor.text(), "one two");
    }

    #[test]
    fn context_menu_can_be_turned_off() {
        let mut editor = mac("one two").with_context_menu(false);
        let ctx = right_click(&mut editor, 50, 8);
        assert!(!editor.menu.is_open() && !ctx.is_focus_requested());
        type_text(&mut editor, "x");
        assert_eq!(editor.text(), "xone two");
    }

    #[test]
    fn set_text_forgets_the_history() {
        let mut editor = mac("");
        type_text(&mut editor, "a");
        editor.undo();
        editor.set_text("new");
        assert!(!editor.can_undo() && !editor.can_redo());
        editor.redo();
        editor.undo();
        assert_eq!(editor.text(), "new");
    }

    #[test]
    fn read_only_editor_keeps_its_history_untouched() {
        let mut editor = mac("");
        type_text(&mut editor, "a");
        editor.set_read_only(true);
        assert!(!editor.can_undo());
        chord(&mut editor, Key::Char('z'), cmd(false));
        assert_eq!(editor.text(), "a");

        editor.set_read_only(false);
        editor.undo();
        assert_eq!(editor.text(), "");
    }

    #[test]
    fn ctrl_y_redoes_on_a_pc_only() {
        let ctrl = Modifiers {
            control: true,
            ..Modifiers::default()
        };
        let mut editor = focused("").with_scheme(ModifierScheme::Pc);
        type_text(&mut editor, "a");
        chord(&mut editor, Key::Char('z'), ctrl);
        assert_eq!(editor.text(), "");
        chord(&mut editor, Key::Char('y'), ctrl);
        assert_eq!(editor.text(), "a");

        let mut editor = mac("");
        type_text(&mut editor, "a");
        editor.undo();
        chord(&mut editor, Key::Char('y'), cmd(false));
        assert_eq!(editor.text(), "", "⌘Y is not a shortcut on a Mac");
    }

    /// Whatever the edits, undoing all of them leads back through every text
    /// the editor showed on the way, and redoing them forward again.
    #[test]
    fn undo_and_redo_retrace_any_edits() {
        // A small deterministic generator — no need for a dependency.
        let mut seed = 0x2545_f491_4f6c_dd1d_u64;
        let mut next = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };

        let mut editor = mac("héllo wörld\n\nsecond line\nthird");
        let mut history = vec![editor.text()];
        for _ in 0..400 {
            for _ in 0..next(4) {
                let key = [
                    NamedKey::Left,
                    NamedKey::Right,
                    NamedKey::Up,
                    NamedKey::Down,
                    NamedKey::Home,
                    NamedKey::End,
                ][next(6) as usize];
                press(&mut editor, key, next(3) == 0);
            }
            let steps = editor.undo_stack.len();
            match next(6) {
                0 => type_text(&mut editor, ["x", "é", "\t"][next(3) as usize]),
                1 => press(&mut editor, NamedKey::Enter, false),
                2 => press(&mut editor, NamedKey::Backspace, false),
                3 => press(&mut editor, NamedKey::Delete, false),
                4 => editor.replace_selection("pasted\ntext\n", EditKind::Other),
                _ => editor.replace_selection("", EditKind::Other),
            }
            // A step that grew the previous one overwrites its text; a new
            // step adds one; an edit that changed nothing does neither.
            if editor.undo_stack.len() > steps {
                history.push(editor.text());
            } else if let Some(last) = history.last_mut() {
                *last = editor.text();
            }
        }
        assert_eq!(history.len(), editor.undo_stack.len() + 1);

        for expected in history.iter().rev().skip(1) {
            editor.undo();
            assert_eq!(&editor.text(), expected);
        }
        assert!(!editor.can_undo());
        for expected in history.iter().skip(1) {
            editor.redo();
            assert_eq!(&editor.text(), expected);
        }
        assert!(!editor.can_redo());
    }

    /// An empty selection — anchor and caret at the same spot — must not
    /// outlive the next edit. Otherwise the caret moves on past the inserted
    /// text, the anchor stays behind, and what was just typed ends up selected
    /// and replaced by the next keystroke.
    #[test]
    fn typing_after_select_all_on_empty_text_keeps_every_character() {
        let mut editor = focused("");
        editor.select_all();
        type_text(&mut editor, "rename");
        assert_eq!(editor.text(), "rename");
    }

    #[test]
    fn enter_after_select_all_on_empty_text_keeps_the_newline() {
        let mut editor = focused("");
        editor.select_all();
        press(&mut editor, NamedKey::Enter, false);
        type_text(&mut editor, "x");
        assert_eq!(editor.text(), "\nx");
    }

    #[test]
    fn backspace_drops_an_empty_selection() {
        let mut editor = focused("ab\ncd");
        press(&mut editor, NamedKey::Down, false);
        press(&mut editor, NamedKey::Left, true);
        press(&mut editor, NamedKey::Right, true);
        // Joins the lines, which would leave the anchor on a row that's gone.
        press(&mut editor, NamedKey::Backspace, false);
        type_text(&mut editor, "x");
        assert_eq!(editor.text(), "abxcd");
    }
}
