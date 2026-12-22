use std::time::{Duration, Instant};

use crate::accel::ModifierScheme;
use crate::event::{Cursor, Event, EventCtx, Ime, Key, MouseButton, NamedKey};
use crate::geometry::{Color, Point, Rect};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::Widget;

const PADDING_X: i32 = 4;
/// Room a [fit](TextInput::fit) field leaves above and below its line of text.
const FIT_PAD_Y: i32 = 5;
const MULTI_CLICK_MS: u64 = 400;
const MULTI_CLICK_SLOP: i32 = 3;
/// How long each half of the caret blink lasts while the widget is focused.
const BLINK_HALF_MS: u64 = 500;

type ChangeHandler = Box<dyn FnMut(&mut TextInput, &mut EventCtx, &str)>;

/// Everything an edit can change about a [`TextInput`]: its text, caret,
/// selection, and how far it is scrolled. A field that only takes some texts —
/// a [`NumberInput`](crate::widgets::NumberInput)'s — takes one of these before
/// handing an edit on, and puts it back if the edit left text it doesn't take.
pub(crate) struct EditState {
    chars: Vec<char>,
    cursor: usize,
    selection_anchor: Option<usize>,
    scroll_x: i32,
}

/// Single-line text input — sunken white field with proportional text, caret,
/// range selection, clipboard, double-click word select / triple-click
/// select-all and horizontal scrolling when the text doesn't fit. Companion
/// to [`TextEditor`](crate::widgets::TextEditor) for the common case where a
/// single line is enough.
pub struct TextInput {
    rect: Rect,
    font_size: Option<f32>,
    chars: Vec<char>,
    cursor: usize,
    selection_anchor: Option<usize>,
    focused: bool,
    enabled: bool,
    scheme: ModifierScheme,
    /// Cumulative pixel widths for the current text: `widths[i]` is the caret
    /// x-offset (in logical px) at character index `i`. Rebuilt every paint
    /// and reused by event handlers to map pointer x ↔ char index.
    cumulative_widths: Vec<i32>,
    scroll_x: i32,
    drag_active: bool,
    last_click: Option<(Instant, Point)>,
    click_count: u32,
    clipboard: Option<arboard::Clipboard>,
    on_change: Option<ChangeHandler>,
    /// How often Enter had been pressed when the user last changed the text,
    /// or the focus came: see [`is_editing`](Self::is_editing).
    edited_at: u64,
    /// When the current half of the blink cycle started. Reset on every
    /// user action so the caret stays visible (and "on") while the user is
    /// actively typing.
    blink_since: Instant,
    /// Cached on/off state of the focused caret. Updated by `Event::Tick`.
    blink_on: bool,
    /// Whether the caret's place and the selection show without the focus:
    /// the wedge under the text, and the selection band in its inactive grey.
    unfocused_marks: bool,
    /// Logical pixels at the right end of the field the text stays out of,
    /// for a host that draws something there — a `NumberInput`'s unit.
    reserved_right: i32,
    /// What the input method is composing, shown underlined at the caret but
    /// not part of the text: empty when nothing is. See [`Ime::Preedit`].
    preedit: String,
    /// The byte range of `preedit` the input method has its caret on, or
    /// highlights.
    preedit_cursor: Option<(usize, usize)>,
    /// How wide `preedit` was drawn, in logical pixels, at the last paint:
    /// the input method's area spans it.
    preedit_w: i32,
    /// The characters wide a [fit](Widget::fit) field is sized to, until it is
    /// first laid out.
    fit_chars: Option<usize>,
    /// Mask displayed characters with bullets and block clipboard Copy/Cut.
    password: bool,
    redraw: Redraw,
    /// The list the arrows move through: see [`TextInput::drives`].
    drives: Option<crate::Shared<crate::widgets::List>>,
}

impl TextInput {
    pub fn new(rect: Rect) -> Self {
        Self {
            rect,
            fit_chars: None,
            password: false,
            font_size: None,
            chars: Vec::new(),
            cursor: 0,
            selection_anchor: None,
            focused: false,
            enabled: true,
            scheme: ModifierScheme::native(),
            cumulative_widths: vec![0],
            scroll_x: 0,
            drag_active: false,
            last_click: None,
            click_count: 0,
            clipboard: None,
            on_change: None,
            edited_at: 0,
            blink_since: Instant::now(),
            blink_on: true,
            unfocused_marks: true,
            reserved_right: 0,
            preedit: String::new(),
            preedit_cursor: None,
            preedit_w: 0,
            redraw: Redraw::new(),
            drives: None,
        }
    }

    /// A field as tall as a line of text needs and wide enough for `chars`
    /// digits, measured with the fonts and the theme it is painted with as the
    /// window opens (see [`Widget::fit`]). A row or column places it; a
    /// column stretches it across, unless aligned otherwise.
    ///
    /// ```
    /// # use saudade::*;
    /// let date = Row::new()
    ///     .with_spacing(4)
    ///     .with_align(Align::Center)
    ///     .add(Label::fit("Date:"))
    ///     .add(TextInput::fit(10).with_text("27.03.2014"));
    /// ```
    pub fn fit(chars: usize) -> Self {
        Self {
            fit_chars: Some(chars),
            ..Self::new(Rect::sized(0, 0))
        }
    }

    /// Show neither the caret's place nor the selection while the field has
    /// no focus — for a field that sets both afresh whenever it takes the
    /// focus, as a `NumberInput` selects its whole number.
    pub(crate) fn without_unfocused_marks(mut self) -> Self {
        self.unfocused_marks = false;
        self
    }

    /// Keep the text out of the last `width` logical pixels of the field.
    pub(crate) fn set_reserved_right(&mut self, width: i32) {
        self.reserved_right = width.max(0);
    }

    /// Abandon a selection drag, so the pointer's moves and release leave the
    /// selection be.
    pub(crate) fn end_drag(&mut self) {
        self.drag_active = false;
    }

    pub fn with_text(mut self, text: impl AsRef<str>) -> Self {
        self.set_text(text.as_ref());
        self
    }

    /// Move through `list` with Up, Down, Page Up and Page Down while the
    /// field has the focus, as a search field does through its matches: the
    /// field keeps the focus and the typing, and the list moves its
    /// selection.
    ///
    /// ```
    /// # use saudade::*;
    /// let matches = List::fit(30, 8).shared();
    /// let search = TextInput::fit(20).drives(&matches);
    /// # let _ = search;
    /// ```
    pub fn drives(mut self, list: &crate::Shared<crate::widgets::List>) -> Self {
        self.drives = Some(list.clone());
        self
    }

    /// Pre-select the current text so the user's first keystroke replaces it
    /// (e.g. in rename or find dialogs). Call after [`with_text`](Self::with_text).
    pub fn with_select_all(mut self, select: bool) -> Self {
        if select {
            self.select_all();
        }
        self
    }

    pub fn with_font_size(mut self, size: f32) -> Self {
        self.font_size = Some(size);
        self
    }

    /// Mask displayed text with bullets (`•`) and prevent copying or cutting
    /// the secret to the clipboard, while [`text`](Self::text) continues to
    /// return the real entered string.
    pub fn with_password(mut self, password: bool) -> Self {
        self.set_password(password);
        self
    }

    /// Toggle password masking at runtime.
    pub fn set_password(&mut self, password: bool) {
        if self.password != password {
            self.password = password;
            self.redraw.request();
        }
    }

    pub fn is_password(&self) -> bool {
        self.password
    }

    fn display_char(&self, ch: char) -> char {
        if self.password { '\u{2022}' } else { ch }
    }

    fn display_slice(&self, range: std::ops::Range<usize>) -> String {
        if self.password {
            "\u{2022}".repeat(range.len())
        } else {
            self.chars[range].iter().collect()
        }
    }

    /// Pin the [`ModifierScheme`] the editing shortcuts (Copy, Cut, Paste,
    /// Select All, word moves) are matched with, overriding the
    /// [`ModifierScheme::native`] default. Mainly for tests that must behave
    /// identically on every host.
    pub fn with_scheme(mut self, scheme: ModifierScheme) -> Self {
        self.scheme = scheme;
        self
    }

    /// Call `handler` with the text whenever the user changes it — typing,
    /// deleting, cutting or pasting. Never for [`set_text`](Self::set_text).
    ///
    /// The handler gets the field itself first, to change it with: a clone of
    /// the `Rc` the tree holds it in can't be borrowed while its own handler
    /// runs.
    pub fn on_change<F>(mut self, handler: F) -> Self
    where
        F: FnMut(&mut TextInput, &mut EventCtx, &str) + 'static,
    {
        self.on_change = Some(Box::new(handler));
        self
    }

    /// Install (or replace) the change handler after construction. `set_text`
    /// never fires the handler, so two fields can update each other without
    /// looping.
    pub fn set_on_change<F>(&mut self, handler: F)
    where
        F: FnMut(&mut TextInput, &mut EventCtx, &str) + 'static,
    {
        self.on_change = Some(Box::new(handler));
    }

    pub(crate) fn take_on_change(&mut self) -> Option<ChangeHandler> {
        self.on_change.take()
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn rect(&self) -> Rect {
        self.rect
    }

    /// Move the field to `rect`, repainting where it was and where it is.
    pub fn set_rect(&mut self, rect: Rect) {
        if rect != self.rect {
            self.rect = rect;
            self.redraw.request_moved();
        }
    }

    /// Show `text` instead, the caret at its end, and repaint the field — if
    /// it differs from what the field shows: the same text leaves the caret
    /// and the selection where they are, so
    /// [`update_with`](crate::WidgetExt::update_with) can set it each time.
    pub fn set_text(&mut self, text: &str) {
        // Strip newlines: this is a single-line widget. Tabs are kept — the
        // proportional font will render them as a wider glyph (or whatever
        // the font defines), and Tab as a focus-cycle key never reaches us.
        let chars: Vec<char> = text.chars().filter(|&c| c != '\n' && c != '\r').collect();
        if chars == self.chars {
            return;
        }
        self.chars = chars;
        self.cursor = self.chars.len();
        self.selection_anchor = None;
        self.scroll_x = 0;
        self.redraw.request();
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    /// Whether the user is in the middle of an edit: from the focus coming to
    /// the field, or the first change after Enter, to Enter or the focus
    /// leaving.
    pub(crate) fn is_editing(&self) -> bool {
        self.focused && (self.edited_at == crate::event::enters() || !self.preedit.is_empty())
    }

    /// The user changed the text, or what it stands for: an edit is going on.
    pub(crate) fn note_edit(&mut self) {
        self.edited_at = crate::event::enters();
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.set_enabled(enabled);
        self
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enable or disable the field. A disabled field paints on the grey button
    /// face with greyed text, hides its caret, can't take focus, and ignores
    /// all input. Used by the 7GUIs flight booker to grey out the return-date
    /// field for one-way flights.
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.redraw.request();
        }
        self.enabled = enabled;
        if !enabled {
            self.drag_active = false;
            self.last_click = None;
            self.click_count = 0;
        }
    }

    pub(crate) fn edit_state(&self) -> EditState {
        EditState {
            chars: self.chars.clone(),
            cursor: self.cursor,
            selection_anchor: self.selection_anchor,
            scroll_x: self.scroll_x,
        }
    }

    /// Undo whatever happened since `state` was taken. Fires no `on_change`.
    pub(crate) fn restore_edit_state(&mut self, state: EditState) {
        self.chars = state.chars;
        self.cursor = state.cursor;
        self.selection_anchor = state.selection_anchor;
        self.scroll_x = state.scroll_x;
        self.redraw.request();
    }

    fn font_size_for(&self, theme: &Theme) -> f32 {
        self.font_size.unwrap_or(theme.font_size)
    }

    // ---------------------------------------------------------------- selection

    pub fn select_all(&mut self) {
        self.selection_anchor = Some(0);
        self.cursor = self.chars.len();
        self.redraw.request();
    }

    fn selection_range(&self) -> Option<(usize, usize)> {
        let a = self.selection_anchor?;
        if a == self.cursor {
            return None;
        }
        Some((a.min(self.cursor), a.max(self.cursor)))
    }

    fn selected_text(&self) -> Option<String> {
        let (s, e) = self.selection_range()?;
        Some(self.chars[s..e].iter().collect())
    }

    /// Delete the selected text, if any, and drop the selection anchor. Every
    /// edit starts here: an empty selection (anchor on the caret) has nothing
    /// to delete, but leaving its anchor behind would select whatever the edit
    /// inserts — or point past the end of the text after a Backspace.
    fn delete_selection(&mut self) -> bool {
        let range = self.selection_range();
        self.selection_anchor = None;
        let Some((s, e)) = range else {
            return false;
        };
        self.chars.drain(s..e);
        self.cursor = s;
        true
    }

    fn before_move(&mut self, extend: bool) {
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
        if self.password {
            return;
        }
        if let Some(text) = self.selected_text() {
            self.clipboard_set(&text);
        }
    }

    pub fn cut(&mut self) -> bool {
        if self.password {
            return false;
        }
        if let Some(text) = self.selected_text() {
            self.clipboard_set(&text);
            self.delete_selection();
            self.redraw.request();
            true
        } else {
            false
        }
    }

    pub fn paste(&mut self) -> bool {
        let Some(text) = self.clipboard_get() else {
            return false;
        };
        self.delete_selection();
        let cleaned: String = text.chars().filter(|&c| c != '\n' && c != '\r').collect();
        if cleaned.is_empty() {
            return false;
        }
        self.insert_text(&cleaned);
        self.redraw.request();
        true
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

    // ---------------------------------------------------------------- editing

    fn insert_char(&mut self, ch: char) {
        self.chars.insert(self.cursor, ch);
        self.cursor += 1;
    }

    fn insert_text(&mut self, text: &str) {
        for ch in text.chars() {
            self.insert_char(ch);
        }
    }

    fn backspace(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        self.chars.remove(self.cursor);
        true
    }

    fn delete_forward(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor >= self.chars.len() {
            return false;
        }
        self.chars.remove(self.cursor);
        true
    }

    // ---------------------------------------------------------------- movement

    fn move_left(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
        }
    }

    fn move_right(&mut self) {
        if self.cursor < self.chars.len() {
            self.cursor += 1;
        }
    }

    fn is_word_char(ch: char) -> bool {
        ch.is_alphanumeric() || ch == '_'
    }

    /// Skip whitespace/punct, then the current word — Ctrl+Left semantics.
    fn move_word_left(&mut self) {
        let mut i = self.cursor;
        while i > 0 && !Self::is_word_char(self.chars[i - 1]) {
            i -= 1;
        }
        while i > 0 && Self::is_word_char(self.chars[i - 1]) {
            i -= 1;
        }
        self.cursor = i;
    }

    fn move_word_right(&mut self) {
        let n = self.chars.len();
        let mut i = self.cursor;
        while i < n && Self::is_word_char(self.chars[i]) {
            i += 1;
        }
        while i < n && !Self::is_word_char(self.chars[i]) {
            i += 1;
        }
        self.cursor = i;
    }

    fn move_home(&mut self) {
        self.cursor = 0;
    }

    fn move_end(&mut self) {
        self.cursor = self.chars.len();
    }

    /// Word boundaries around a caret position, matching how a double-click
    /// expands selection — runs of word characters and runs of non-word
    /// characters are each their own "word".
    fn word_bounds_at(&self, pos: usize) -> (usize, usize) {
        if self.chars.is_empty() {
            return (0, 0);
        }
        // A caret at len has no glyph to its right; look at the one to the left.
        let target = if pos >= self.chars.len() {
            self.chars.len() - 1
        } else {
            pos
        };
        let is_word = Self::is_word_char(self.chars[target]);
        let mut start = target;
        let mut end = target + 1;
        while start > 0 && Self::is_word_char(self.chars[start - 1]) == is_word {
            start -= 1;
        }
        while end < self.chars.len() && Self::is_word_char(self.chars[end]) == is_word {
            end += 1;
        }
        (start, end)
    }

    // ---------------------------------------------------------------- hit test

    /// Map a widget-local x coordinate (in logical px) to the char index
    /// whose caret position is closest.
    fn char_index_at_x(&self, local_x: i32) -> usize {
        let target = (local_x - PADDING_X + self.scroll_x).max(0);
        let widths = &self.cumulative_widths;
        if widths.len() <= 1 {
            return 0;
        }
        let mut best = 0;
        let mut best_delta = i32::MAX;
        for (i, w) in widths.iter().enumerate() {
            let d = (*w - target).abs();
            if d < best_delta {
                best_delta = d;
                best = i;
            }
        }
        best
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

    // ---------------------------------------------------------------- layout

    fn rebuild_widths(&mut self, painter: &Painter, font_size: f32) {
        let n = self.chars.len();
        self.cumulative_widths.clear();
        self.cumulative_widths.reserve(n + 1);
        self.cumulative_widths.push(0);
        let mut prefix = String::new();
        for ch in &self.chars {
            prefix.push(self.display_char(*ch));
            let w = painter.measure_text(&prefix, font_size).w;
            self.cumulative_widths.push(w);
        }
    }

    fn caret_x_offset(&self) -> i32 {
        self.cumulative_widths
            .get(self.cursor)
            .copied()
            .unwrap_or(0)
    }

    /// Scroll so the caret is in view, `extra_w` being drawn at it — the
    /// preedit — with `caret_in_extra` of that before the caret.
    fn adjust_scroll(&mut self, visible_w: i32, extra_w: i32, caret_in_extra: i32) {
        if visible_w <= 0 {
            self.scroll_x = 0;
            return;
        }
        let total_w = self.cumulative_widths.last().copied().unwrap_or(0) + extra_w;
        let caret = self.caret_x_offset() + caret_in_extra;
        if caret < self.scroll_x {
            self.scroll_x = caret;
        }
        if caret > self.scroll_x + visible_w - 1 {
            self.scroll_x = caret - visible_w + 1;
        }
        // Pull back if we have empty room on the right.
        let max_scroll = (total_w - visible_w).max(0);
        if self.scroll_x > max_scroll {
            self.scroll_x = max_scroll;
        }
        if self.scroll_x < 0 {
            self.scroll_x = 0;
        }
    }

    /// Keep the caret visible while the user is actively interacting — every
    /// edit / movement restarts the blink cycle from its "on" phase.
    fn reset_blink(&mut self) {
        self.blink_since = Instant::now();
        self.blink_on = true;
    }

    /// Where the input method's candidate window and popups belong: the
    /// caret, in window coordinates — or, while something is being composed,
    /// the composition, which starts at the caret. As of the last paint,
    /// which measured the text.
    fn ime_area(&self) -> Rect {
        let inner = self.rect.inset(2);
        let right = (inner.right() - self.reserved_right).max(inner.x);
        let x =
            (self.rect.x + PADDING_X - self.scroll_x + self.caret_x_offset()).clamp(inner.x, right);
        let w = self.preedit_w.clamp(1, (right - x).max(1));
        Rect::new(x, inner.y, w, inner.h)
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
    /// it had been typed: what a single-line field can't hold — line breaks
    /// and other control characters — is left out.
    fn commit_text(&mut self, text: &str) -> bool {
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        if text.is_empty() {
            return false;
        }
        self.delete_selection();
        self.insert_text(&text);
        true
    }

    fn fire_change(&mut self, ctx: &mut EventCtx) {
        self.note_edit();
        if self.on_change.is_none() {
            return;
        }
        let text: String = self.chars.iter().collect();
        if let Some(mut handler) = self.on_change.take() {
            handler(self, ctx, &text);
            // A handler that set another one in its place keeps that.
            self.on_change.get_or_insert(handler);
            ctx.note_handler_ran();
        }
        ctx.request_paint_rect(self.rect);
    }
}

impl Widget for TextInput {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    /// Carry out Cut, Copy, Paste and Select All as their shortcuts would,
    /// so the field's handlers hear of a change.
    fn edit(&mut self, command: crate::event::EditCommand, ctx: &mut EventCtx) -> bool {
        use crate::event::EditCommand::*;
        let key = match command {
            Cut => 'x',
            Copy => 'c',
            Paste => 'v',
            SelectAll => 'a',
            Undo | Redo => return false,
        };
        let modifiers = self.scheme.primary_modifiers();
        self.event(
            &Event::KeyDown {
                key: Key::Char(key),
                modifiers,
            },
            ctx,
        );
        true
    }

    fn edit_commands(&self) -> crate::event::EditCommands {
        use crate::event::EditCommand::*;
        let selected = self.selection_range().is_some() && !self.password;
        crate::event::EditCommands::TEXT
            .with(Cut, selected && self.enabled)
            .with(Copy, selected)
            .with(Paste, self.enabled)
            .with(SelectAll, !self.chars.is_empty())
    }

    fn set_enabled(&mut self, enabled: bool) {
        TextInput::set_enabled(self, enabled);
    }

    fn bounds(&self) -> Rect {
        self.rect
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        let font_size = self.font_size_for(theme);

        let field_bg = if self.enabled {
            theme.background
        } else {
            theme.face
        };
        painter.fill_rect(self.rect, field_bg);
        // The bevel + border self-manage the crisp physical-pixel pass at
        // fractional scales, so the field doesn't alias against the selection
        // band or neighbouring widgets at fractional DPI.
        painter.sunken_bevel(self.rect, theme.highlight, theme.shadow);
        painter.stroke_rect(self.rect, theme.border);

        self.rebuild_widths(painter, font_size);
        // A composition in progress goes in at the caret, pushing the text
        // after it along: the view scrolls to keep the input method's caret in
        // it, which may be anywhere in the composition.
        let composing = self.focused && self.enabled && !self.preedit.is_empty();
        let mut preedit_caret = None;
        self.preedit_w = 0;
        if composing {
            self.preedit_w = painter.measure_text(&self.preedit, font_size).w;
            preedit_caret = self.preedit_cursor.map(|(_, end)| {
                painter
                    .measure_text(prefix(&self.preedit, end), font_size)
                    .w
            });
        }
        let visible_w = (self.rect.w - PADDING_X * 2 - self.reserved_right).max(0);
        self.adjust_scroll(
            visible_w,
            self.preedit_w,
            preedit_caret.unwrap_or(self.preedit_w),
        );

        let text_x0 = self.rect.x + PADDING_X - self.scroll_x;
        let text_h = painter.measure_text("Ag", font_size).h;
        let text_y = self.rect.y + ((self.rect.h - text_h) / 2).max(0);

        let mut inner = self.rect.inset(2);
        inner.w = (inner.w - self.reserved_right).max(0);
        let selection = self
            .selection_range()
            .filter(|_| self.focused || self.unfocused_marks);

        // Clip text, selection band, and caret to the inner area so glyphs
        // don't leak past the field's chrome when the content is wider than
        // the field (horizontal scroll) or the caret is right at an edge.
        let saved_clip = painter.push_clip(inner);

        // Disabled: just the plain text in the greyed color — no selection
        // band, no caret. (Returns early so the enabled path below is
        // untouched.)
        if !self.enabled {
            if !self.chars.is_empty() {
                let text = self.display_slice(0..self.chars.len());
                painter.text(text_x0, text_y, &text, font_size, theme.disabled_text);
            }
            painter.restore_clip(saved_clip);
            return;
        }

        if composing {
            let line = TextLine {
                x: text_x0,
                y: text_y,
                h: text_h,
                font_size,
            };
            self.paint_composing(painter, theme, line, inner, preedit_caret);
            painter.restore_clip(saved_clip);
            return;
        }

        // An unfocused field still draws its selection so the user can see
        // what's selected when keyboard focus is elsewhere — but in the
        // muted "inactive" palette (black-on-gray) rather than the active
        // navy-on-white, matching CUA convention. (Unless it was told to show
        // no unfocused marks, in which case `selection` is already `None`.)
        let (sel_bg, sel_text) = if self.focused {
            (theme.highlight_bg, theme.highlight_text)
        } else {
            (theme.face, theme.text)
        };

        if let Some((s, e)) = selection {
            let sx = self.cumulative_widths.get(s).copied().unwrap_or(0);
            let ex = self.cumulative_widths.get(e).copied().unwrap_or(0);
            let x0 = text_x0 + sx;
            let x1 = text_x0 + ex;
            if x1 > x0 {
                painter.fill_rect(Rect::new(x0, inner.y, x1 - x0, inner.h), sel_bg);
            }
        }

        if !self.chars.is_empty() {
            if let Some((s, e)) = selection {
                let before = self.display_slice(0..s);
                let middle = self.display_slice(s..e);
                let after = self.display_slice(e..self.chars.len());
                let middle_x = text_x0 + self.cumulative_widths.get(s).copied().unwrap_or(0);
                let after_x = text_x0 + self.cumulative_widths.get(e).copied().unwrap_or(0);
                painter.text(text_x0, text_y, &before, font_size, theme.text);
                painter.text(middle_x, text_y, &middle, font_size, sel_text);
                painter.text(after_x, text_y, &after, font_size, theme.text);
            } else {
                let text = self.display_slice(0..self.chars.len());
                painter.text(text_x0, text_y, &text, font_size, theme.text);
            }
        }

        let cx = text_x0 + self.caret_x_offset();
        if self.focused {
            if self.blink_on {
                painter.v_line(cx, inner.y, inner.h, theme.text);
            }
        } else if self.unfocused_marks {
            // Unfocused: a small wedge at the bottom of the line marks
            // where the caret would land if the user clicked back in.
            draw_unfocused_caret(painter, cx, inner.bottom() - 2, theme.text);
        }

        painter.restore_clip(saved_clip);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if !self.enabled {
            return;
        }
        if let (Event::KeyDown { key, modifiers }, Some(list), true) =
            (event, &self.drives, self.focused)
            && !modifiers.has_command()
            && matches!(
                key,
                Key::Named(NamedKey::Up | NamedKey::Down | NamedKey::PageUp | NamedKey::PageDown)
            )
            && list.with_mut(true, |list| list.navigate(*key, *modifiers, ctx))
        {
            ctx.consume_event();
            return;
        }
        self.handle(event, ctx);
        // Focused, the field takes text — through the input method, too —
        // and says so on every event it gets, with where its caret is now.
        if self.focused {
            ctx.set_ime_area(self.ime_area());
        }
    }

    fn captures_pointer(&self) -> bool {
        self.drag_active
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
                self.note_edit();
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
        self.focused && self.enabled
    }

    fn fit(&mut self, painter: &Painter, theme: &Theme) {
        let Some(chars) = self.fit_chars else {
            return;
        };
        let size = self.font_size_for(theme);
        let digit = painter.measure_text("0", size).w;
        let line = painter.measure_text("", size).h;
        let w = digit * chars as i32 + 2 * PADDING_X + self.reserved_right;
        self.rect = Rect::new(self.rect.x, self.rect.y, w, line + 2 * FIT_PAD_Y);
    }

    fn layout(&mut self, bounds: Rect) {
        self.fit_chars = None;
        self.set_rect(bounds);
    }
}

/// Where a line of text is drawn in a [`TextInput`], and how big.
#[derive(Clone, Copy)]
struct TextLine {
    x: i32,
    y: i32,
    h: i32,
    font_size: f32,
}

impl TextInput {
    /// Paint the text with the composition in progress at the caret,
    /// underlined — the part the input method highlights, if any, twice as
    /// thick — and the caret where the input method has it. A selection is
    /// what the composition will replace, so it isn't drawn while there is one.
    fn paint_composing(
        &self,
        painter: &mut Painter,
        theme: &Theme,
        line: TextLine,
        inner: Rect,
        caret: Option<i32>,
    ) {
        let before = self.display_slice(0..self.cursor);
        let after = self.display_slice(self.cursor..self.chars.len());
        let at = line.x + self.caret_x_offset();
        painter.text(line.x, line.y, &before, line.font_size, theme.text);
        painter.text(at, line.y, &self.preedit, line.font_size, theme.text);
        let after_x = at + self.preedit_w;
        painter.text(after_x, line.y, &after, line.font_size, theme.text);

        let underline_y = (line.y + line.h).min(inner.bottom() - 1);
        painter.h_line(at, underline_y, self.preedit_w, theme.text);
        match (self.preedit_cursor, caret) {
            (Some((start, end)), _) if start < end => {
                let measure = |i| {
                    painter
                        .measure_text(prefix(&self.preedit, i), line.font_size)
                        .w
                };
                let (x0, x1) = (measure(start), measure(end));
                painter.h_line(at + x0, underline_y - 1, x1 - x0, theme.text);
            }
            (_, Some(caret)) if self.blink_on => {
                painter.v_line(at + caret, inner.y, inner.h, theme.text);
            }
            _ => {}
        }
    }

    fn handle(&mut self, event: &Event, ctx: &mut EventCtx) {
        // Everything only changes the field itself and repaints just that.
        // Where a click takes the focus, the container repaints whatever had
        // it.
        match event {
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                if !self.rect.contains(*pos) {
                    return;
                }
                ctx.request_focus();
                let clicks = self.register_click(*pos);
                let local_x = pos.x - self.rect.x;
                let idx = self.char_index_at_x(local_x);
                match clicks {
                    1 => {
                        self.cursor = idx;
                        self.selection_anchor = Some(idx);
                        self.drag_active = true;
                    }
                    2 => {
                        let (s, e) = self.word_bounds_at(idx);
                        self.selection_anchor = Some(s);
                        self.cursor = e;
                    }
                    _ => {
                        self.select_all();
                    }
                }
                self.reset_blink();
                ctx.request_paint_rect(self.rect);
            }
            Event::PointerMove { pos } => {
                if self.drag_active {
                    let local_x = pos.x - self.rect.x;
                    self.cursor = self.char_index_at_x(local_x);
                    self.reset_blink();
                    ctx.request_paint_rect(self.rect);
                }
                // I-beam over the field (and throughout a selection drag, even
                // if it strays outside) so the field reads as editable text.
                if self.drag_active || self.rect.contains(*pos) {
                    ctx.set_cursor(Cursor::Text);
                }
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
                if !self.focused {
                    return;
                }
                if *ch >= ' ' {
                    self.delete_selection();
                    self.insert_char(*ch);
                    self.fire_change(ctx);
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
                            if self.cut() {
                                self.fire_change(ctx);
                            }
                            true
                        }
                        'v' => {
                            if self.paste() {
                                self.fire_change(ctx);
                            }
                            true
                        }
                        'a' => {
                            self.select_all();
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
                    Key::Named(NamedKey::Backspace) => {
                        if self.backspace() {
                            self.fire_change(ctx);
                        }
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::Delete) => {
                        if self.delete_forward() {
                            self.fire_change(ctx);
                        }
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
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::Home) => {
                        self.before_move(modifiers.shift);
                        self.move_home();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    Key::Named(NamedKey::End) => {
                        self.before_move(modifiers.shift);
                        self.move_end();
                        self.reset_blink();
                        ctx.request_paint_rect(self.rect);
                    }
                    _ => {}
                }
            }
            Event::Ime(Ime::Preedit { text, cursor }) if self.focused => {
                if self.set_preedit(text, *cursor) {
                    self.reset_blink();
                    ctx.request_paint_rect(self.rect);
                }
            }
            Event::Ime(Ime::Commit(text)) if self.focused => {
                self.set_preedit("", None);
                if self.commit_text(text) {
                    self.fire_change(ctx);
                }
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
                    ctx.request_paint_rect(self.rect);
                }
            }
            _ => {}
        }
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
    use crate::event::{Cursor, Modifiers};

    fn move_to(input: &mut TextInput, x: i32, y: i32) -> EventCtx {
        let mut ctx = EventCtx::new();
        input.event(
            &Event::PointerMove {
                pos: Point::new(x, y),
            },
            &mut ctx,
        );
        ctx
    }

    #[test]
    fn hovering_the_field_requests_the_text_cursor() {
        let mut input = TextInput::new(Rect::new(0, 0, 120, 24));
        let ctx = move_to(&mut input, 10, 12);
        assert_eq!(ctx.cursor_request, Some(Cursor::Text));
    }

    #[test]
    fn a_disabled_field_keeps_the_default_cursor() {
        let mut input = TextInput::new(Rect::new(0, 0, 120, 24)).with_enabled(false);
        let ctx = move_to(&mut input, 10, 12);
        assert_eq!(ctx.cursor_request, None);
    }

    fn focused(text: &str) -> TextInput {
        let mut input = TextInput::new(Rect::new(0, 0, 120, 24)).with_text(text);
        input.set_focused(true);
        input
    }

    fn type_text(input: &mut TextInput, text: &str) {
        for ch in text.chars() {
            let mut ctx = EventCtx::new();
            input.event(
                &Event::Char {
                    ch,
                    modifiers: Modifiers::default(),
                },
                &mut ctx,
            );
        }
    }

    fn press(input: &mut TextInput, key: NamedKey, shift: bool) {
        let mut ctx = EventCtx::new();
        input.event(
            &Event::KeyDown {
                key: Key::Named(key),
                modifiers: Modifiers {
                    shift,
                    ..Modifiers::default()
                },
            },
            &mut ctx,
        );
    }

    /// An empty selection — anchor and caret at the same spot — must not
    /// outlive the next edit. Otherwise the caret moves on past the inserted
    /// character, the anchor stays behind, and the character just typed ends
    /// up selected and replaced by the next keystroke.
    #[test]
    fn typing_after_select_all_on_empty_text_keeps_every_character() {
        let mut input = focused("");
        input.select_all();
        type_text(&mut input, "rename");
        assert_eq!(input.text(), "rename");
    }

    #[test]
    fn typing_after_extending_the_selection_out_and_back_keeps_every_character() {
        let mut input = focused("x");
        press(&mut input, NamedKey::Left, true);
        press(&mut input, NamedKey::Right, true);
        type_text(&mut input, "yz");
        assert_eq!(input.text(), "xyz");
    }

    fn chord(input: &mut TextInput, key: Key, modifiers: Modifiers) {
        let mut ctx = EventCtx::new();
        input.event(&Event::KeyDown { key, modifiers }, &mut ctx);
    }

    fn ctrl() -> Modifiers {
        Modifiers {
            control: true,
            ..Modifiers::default()
        }
    }

    #[test]
    fn select_all_takes_the_primary_modifier() {
        let cmd = Modifiers {
            logo: true,
            ..Modifiers::default()
        };
        let mut input = focused("ab").with_scheme(ModifierScheme::Mac);
        chord(&mut input, Key::Char('a'), ctrl());
        type_text(&mut input, "c");
        assert_eq!(input.text(), "abc");
        chord(&mut input, Key::Char('a'), cmd);
        type_text(&mut input, "d");
        assert_eq!(input.text(), "d");

        let mut input = focused("ab").with_scheme(ModifierScheme::Pc);
        chord(&mut input, Key::Char('a'), ctrl());
        type_text(&mut input, "c");
        assert_eq!(input.text(), "c");
    }

    #[test]
    fn command_arrow_jumps_to_the_ends_on_a_mac() {
        let cmd = Modifiers {
            logo: true,
            ..Modifiers::default()
        };
        let mut input = focused("foo bar").with_scheme(ModifierScheme::Mac);
        chord(&mut input, Key::Named(NamedKey::Left), cmd);
        type_text(&mut input, "<");
        chord(&mut input, Key::Named(NamedKey::Right), cmd);
        type_text(&mut input, ">");
        assert_eq!(input.text(), "<foo bar>");

        let shifted = Modifiers { shift: true, ..cmd };
        chord(&mut input, Key::Named(NamedKey::Left), shifted);
        type_text(&mut input, "x");
        assert_eq!(input.text(), "x");
    }

    #[test]
    fn option_arrow_moves_by_word_on_a_mac() {
        let option = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let mut input = focused("foo bar").with_scheme(ModifierScheme::Mac);
        chord(&mut input, Key::Named(NamedKey::Left), option);
        type_text(&mut input, "x");
        assert_eq!(input.text(), "foo xbar");

        let mut input = focused("foo bar").with_scheme(ModifierScheme::Pc);
        chord(&mut input, Key::Named(NamedKey::Left), ctrl());
        type_text(&mut input, "x");
        assert_eq!(input.text(), "foo xbar");
    }

    #[test]
    fn backspace_drops_an_empty_selection() {
        let mut input = focused("ab");
        press(&mut input, NamedKey::Left, true);
        press(&mut input, NamedKey::Right, true);
        press(&mut input, NamedKey::Backspace, false);
        type_text(&mut input, "c");
        assert_eq!(input.text(), "ac");
    }

    #[test]
    fn password_mode_masks_display_and_blocks_cut() {
        let mut input = focused("s3cr3t").with_password(true);
        assert!(input.is_password());
        assert_eq!(input.text(), "s3cr3t");
        assert_eq!(input.display_slice(0..input.chars.len()), "••••••");

        input.select_all();
        assert!(!input.cut(), "cut must be blocked in password mode");
        assert_eq!(input.text(), "s3cr3t", "cut must not erase password text");
    }
}
