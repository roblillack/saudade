use crate::event::{Event, EventCtx, Key, Modifiers, MouseButton, NamedKey};
use crate::font::FontFamily;
use crate::geometry::{Color, Rect};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::shared::{Reads, track};
use crate::svg::SvgImage;
use crate::theme::Theme;
use crate::widget::{DefaultShown, Widget};
use crate::widgets::mnemonic::{ParsedLabel, parse_label};

type ClickHandler = Box<dyn FnMut(&mut Button, &mut EventCtx)>;
type LabelSource = Box<dyn FnMut() -> String>;

/// Edge of the square box a button's [icon](Button::with_icon) is fit into.
const ICON_SIZE: i32 = 12;
/// Horizontal gap between the icon and the label text.
const ICON_GAP: i32 = 4;
/// Room a [fit](Button::fit) button leaves either side of its face.
const FIT_PAD_X: i32 = 12;
/// Room a fit button leaves above and below its label's line.
const FIT_PAD_Y: i32 = 6;
/// Narrowest a fit button gets, so a row of short labels — OK, Cancel, Help —
/// comes out as a row of buttons the same width.
const FIT_MIN_W: i32 = 72;

/// Source of an in-progress press. We track it explicitly so a pointer press
/// and a keyboard press don't accidentally fire each other's release.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Press {
    None,
    Mouse,
    Keyboard,
}

/// Classic Win 3.1 push button: raised face by default, sunken while pressed,
/// optional 1px outer black border for the dialog's default action.
///
/// Pointer and keyboard activation both follow the same press-then-release
/// model: a primary mouse press (or Enter/Space while focused) sinks the
/// button, the release fires the action — and only if the cursor is still
/// over the button (mouse) or the user hasn't backed out with Escape
/// (keyboard). This mirrors how Windows / Win 3.1 buttons work, lets the
/// pressed-state hint reach the screen before the action runs, and crucially
/// makes keyboard autorepeat a no-op: holding Enter only repeats KeyDown, so
/// the button stays armed but never fires until the user actually lifts the
/// key.
///
/// A button can lead its label with an [icon](Self::with_icon) — or show just
/// the icon, with an empty label.
///
/// Its setters repaint it, from wherever they are called — another widget's
/// handler, say.
pub struct Button {
    rect: Rect,
    label: String,
    /// Optional glyph drawn left of the label, in the label's color.
    icon: Option<SvgImage>,
    default: bool,
    /// Which button of the window or dialog shows as its default, as the
    /// runtime last told: see [`Widget::show_default`].
    default_shown: DefaultShown,
    press: Press,
    armed: bool,
    focused: bool,
    enabled: bool,
    on_click: Option<ClickHandler>,
    /// Where the label comes from for a button made via [`Button::from`], plus
    /// the [`Shared`](crate::Shared) values it read last time.
    source: Option<(LabelSource, Option<Reads>)>,
    /// Sized to its face when [fit](Widget::fit), until it is first laid out.
    fit: bool,
    /// Other labels the button will show, which a fitted button leaves room
    /// for: see [`with_room_for`](Button::with_room_for).
    room_for: Vec<String>,
    /// The `&`-marked letter of the label, lowercased: Alt with it presses
    /// the button.
    mnemonic: Option<char>,
    redraw: Redraw,
}

impl Button {
    /// A button at `rect` showing `label`. An `&` in the label marks the
    /// letter that, with Alt, presses the button, shown underlined: `"&Save"`.
    /// `&&` is a literal ampersand.
    pub fn new(rect: Rect, label: impl Into<String>) -> Self {
        let label = label.into();
        Self {
            rect,
            mnemonic: parse_label(&label).mnemonic_char,
            label,
            icon: None,
            default: false,
            default_shown: DefaultShown::Default,
            press: Press::None,
            armed: false,
            focused: false,
            enabled: true,
            on_click: None,
            source: None,
            fit: false,
            room_for: Vec::new(),
            redraw: Redraw::new(),
        }
    }

    /// A button as big as its label — and its [icon](Self::with_icon) —
    /// needs, measured with the fonts and the theme it is painted with as the
    /// window opens (see [`Widget::fit`]), and no narrower than a standard
    /// button. A row or column places it; put in a
    /// [`Container`](crate::Container) it sits at the top left.
    ///
    /// ```
    /// # use saudade::*;
    /// let buttons = Row::new()
    ///     .with_spacing(8)
    ///     .add(Button::fit("OK").with_default(true))
    ///     .add(Button::fit("Cancel"));
    /// ```
    pub fn fit(label: impl Into<String>) -> Self {
        Self {
            fit: true,
            ..Self::new(Rect::sized(0, 0), label)
        }
    }

    /// Leave room for `label` too when the button is [fit](Self::fit): for a
    /// button whose label changes — `"Attach…"` that becomes `"Attached: 3…"`
    /// — so the longer one isn't cut off. Call it once for each label it may
    /// show.
    ///
    /// ```
    /// # use saudade::*;
    /// let count = shared(0_usize);
    /// let attach = Button::from(clone!(count, move || match count.get() {
    ///     0 => "Attach…".into(),
    ///     n => format!("Attached: {n}…"),
    /// }))
    /// .with_room_for("Attached: 99…");
    /// # let _ = attach;
    /// ```
    pub fn with_room_for(mut self, label: impl Into<String>) -> Self {
        self.room_for.push(label.into());
        self
    }

    /// Make this the window's — or the dialog's — default button: the one
    /// Enter presses wherever the focus is, drawn with a heavier border. The
    /// focus on another button takes that over: Enter presses the focused
    /// button, which shows as the default until the focus leaves it.
    pub fn with_default(mut self, default: bool) -> Self {
        self.default = default;
        self
    }

    /// Lead the label with `icon`. The icon is drawn *tinted* in the label's
    /// color — so it engraves (greys out) along with the label when the button
    /// is disabled — which makes it meant for single-color glyphs whose baked
    /// color is just a placeholder. With an empty label the icon is centered
    /// on its own.
    pub fn with_icon(mut self, icon: SvgImage) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.set_enabled(enabled);
        self
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Whether the button holds the keyboard focus.
    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn label(&self) -> &str {
        &self.label
    }

    /// Show `label` instead, repainting the button if it differs.
    pub fn set_label(&mut self, label: impl Into<String>) {
        let label = label.into();
        if label != self.label {
            self.mnemonic = parse_label(&label).mnemonic_char;
            self.label = label;
            self.redraw.request();
        }
    }

    /// Lead the label with `icon`, or with nothing — see
    /// [`with_icon`](Self::with_icon).
    pub fn set_icon(&mut self, icon: Option<SvgImage>) {
        self.icon = icon;
        self.redraw.request();
    }

    /// Whether this is the window's default button, which Enter presses
    /// wherever the focus is — but on another button, which Enter presses
    /// instead, and which shows as the default while it has the focus. See
    /// [`with_default`](Self::with_default).
    pub fn is_default(&self) -> bool {
        self.default
    }

    pub fn set_default(&mut self, default: bool) {
        if default != self.default {
            self.default = default;
            self.redraw.request();
        }
    }

    /// Whether the button shows as the default: it is the default button and
    /// Enter presses it, or the focus is on it, which takes Enter from the
    /// default button. A button can show as the default only where there is a
    /// default button.
    pub(crate) fn shows_default(&self) -> bool {
        match self.default_shown {
            DefaultShown::None => false,
            DefaultShown::Default => self.default,
            DefaultShown::Focused => self.focused,
        }
    }

    /// Move the button to `rect`, repainting where it was and where it is.
    pub fn set_rect(&mut self, rect: Rect) {
        if rect != self.rect {
            self.rect = rect;
            self.redraw.request_moved();
        }
    }

    /// Enable or disable the button. A disabled button paints its label
    /// engraved (greyed), can't take focus, and ignores clicks and Enter / Space
    /// — including the default-button accelerator.
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.redraw.request();
        }
        self.enabled = enabled;
        if !enabled {
            self.press = Press::None;
            self.armed = false;
        }
    }

    /// Call `handler` when the button is clicked, or pressed with Enter or
    /// Space.
    ///
    /// The handler gets the button itself first, to change it with: a clone of
    /// the `Rc` the tree holds it in can't be borrowed while its own handler
    /// runs.
    ///
    /// What the handler returns is dropped, so one that only shows a dialog
    /// can be that expression:
    ///
    /// ```
    /// # use saudade::*;
    /// let about = Button::fit("&About").on_click(|_, cx| cx.show_info("About", "Version 1.0"));
    /// # let _ = about;
    /// ```
    ///
    /// That goes for a `Result` too: handle the error in the handler.
    pub fn on_click<F, R>(mut self, mut handler: F) -> Self
    where
        F: FnMut(&mut Button, &mut EventCtx) -> R + 'static,
    {
        self.on_click = Some(Box::new(move |button, cx| {
            handler(button, cx);
        }));
        self
    }

    fn fire(&mut self, ctx: &mut EventCtx) {
        if let Some(mut handler) = self.on_click.take() {
            handler(self, ctx);
            // A handler that set another one in its place keeps that.
            self.on_click.get_or_insert(handler);
            ctx.note_handler_ran();
        }
    }

    /// Which keys arm the button on KeyDown. Enter / Space when focused;
    /// Enter alone when we're a non-focused default button (the dialog
    /// accelerator).
    fn keyboard_arms(&self, key: &Key) -> bool {
        if self.focused {
            matches!(
                key,
                Key::Named(NamedKey::Enter) | Key::Named(NamedKey::Space)
            )
        } else {
            self.default && matches!(key, Key::Named(NamedKey::Enter))
        }
    }
}

/// Paint a push button's face — its `icon` and `label`, centered on `rect` as
/// one group — the way a [`Button`] does, and a
/// [`ButtonGroup`](crate::widgets::ButtonGroup)'s buttons with it. Disabled,
/// it comes out engraved: a white copy nudged down-right, with the grey one
/// laid over it — the classic Win 3.1 greyed look.
pub(crate) fn paint_face(
    painter: &mut Painter,
    rect: Rect,
    label: &str,
    icon: Option<&SvgImage>,
    enabled: bool,
    theme: &Theme,
) {
    let label = parse_label(label);
    if enabled {
        paint_face_in(painter, rect, &label, icon, theme.text, theme);
    } else {
        let emboss = Rect::new(rect.x + 1, rect.y + 1, rect.w, rect.h);
        paint_face_in(painter, emboss, &label, icon, theme.highlight, theme);
        paint_face_in(painter, rect, &label, icon, theme.disabled_text, theme);
    }
}

/// [`paint_face`] in one `color`. The label is set in the theme's button face
/// — bold by default, and measured in it, so a wider face still centers on the
/// button — its mnemonic letter underlined. The icon is tinted the label's
/// color.
fn paint_face_in(
    painter: &mut Painter,
    rect: Rect,
    label: &ParsedLabel,
    icon: Option<&SvgImage>,
    color: Color,
    theme: &Theme,
) {
    let style = theme.button_style;
    let size = theme.font_size;
    let text = label.display.as_str();
    let measured = painter.measure_text_styled(text, size, FontFamily::Sans, style);
    let text_rect = match icon {
        None => rect,
        Some(icon) => {
            let text_w = if text.is_empty() { 0 } else { measured.w };
            let gap = if text_w > 0 { ICON_GAP } else { 0 };
            let x = rect.x + (rect.w - (ICON_SIZE + gap + text_w)) / 2;
            let icon_y = rect.y + (rect.h - ICON_SIZE) / 2;
            icon.draw_tinted(painter, Rect::new(x, icon_y, ICON_SIZE, ICON_SIZE), color);
            if text_w == 0 {
                return;
            }
            Rect::new(x + ICON_SIZE + gap, rect.y, text_w, rect.h)
        }
    };
    painter.text_centered_styled(text_rect, text, size, color, FontFamily::Sans, style);
    if let Some(idx) = label.mnemonic_index {
        // Where `text_centered_styled` put the text, to underline the letter.
        let x = text_rect.x + ((text_rect.w - measured.w) as f32 / 2.0).round() as i32;
        let y = text_rect.y + ((text_rect.h - measured.h) as f32 / 2.0).round() as i32;
        let prefix: String = text.chars().take(idx).collect();
        let letter: String = text.chars().skip(idx).take(1).collect();
        let measure = |s: &str| {
            painter
                .measure_text_styled(s, size, FontFamily::Sans, style)
                .w
        };
        let (prefix_w, letter_w) = (measure(&prefix), measure(&letter));
        painter.fill_rect(
            Rect::new(x + prefix_w, y + size as i32 + 1, letter_w, 1),
            color,
        );
    }
}

/// A button whose label comes from a closure, sized to its initial text (see
/// [`Button::fit`]) and updated automatically whenever a [`Shared`](crate::Shared)
/// value read by `label` changes — matching [`Label::from`](crate::Label::from).
///
/// ```
/// # use saudade::*;
/// let count = shared(0_usize);
/// let attach = Button::from(clone!(count, move || match count.get() {
///     0 => "Attach…".into(),
///     n => format!("Attached: {n}…"),
/// }));
/// # let _ = attach;
/// ```
impl<F, S> From<F> for Button
where
    F: FnMut() -> S + 'static,
    S: Into<String>,
{
    fn from(mut label: F) -> Self {
        let first = label().into();
        Self {
            source: Some((Box::new(move || label().into()), None)),
            redraw: Redraw::polling(),
            ..Self::fit(first)
        }
    }
}

impl Widget for Button {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn stretches(&self) -> bool {
        false
    }

    fn set_enabled(&mut self, enabled: bool) {
        Button::set_enabled(self, enabled);
    }

    fn bounds(&self) -> Rect {
        self.rect
    }

    fn on_update(&mut self, _ctx: &mut EventCtx) {
        let Some((source, reads)) = self.source.as_mut() else {
            return;
        };
        if reads.as_ref().is_some_and(|r| !r.changed()) {
            return;
        }
        let (label, read) = track(source);
        *reads = Some(read);
        self.set_label(label);
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        let pressed_visual = self.press != Press::None && self.armed;
        // The painter decides per-scale whether the frame needs a crisp
        // physical-pixel pass — this widget just hands it logical bounds.
        painter.button(self.rect, theme, pressed_visual, self.shows_default());

        // When pressed, push the label one pixel down/right for tactile feel.
        let mut label_rect = self.rect;
        if pressed_visual {
            label_rect.x += 1;
            label_rect.y += 1;
        }
        paint_face(
            painter,
            label_rect,
            &self.label,
            self.icon.as_ref(),
            self.enabled,
            theme,
        );

        // Dotted focus rectangle inside the bevel — the same chrome Win 3.1
        // drew on its focused buttons. Keep it inset enough that it doesn't
        // collide with the raised bevel highlights. `focus_rect` applies the
        // same per-scale crisp treatment as the frame.
        if self.focused && self.enabled {
            let inset = if self.shows_default() { 4 } else { 3 };
            painter.focus_rect(self.rect.inset(inset), theme.text);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if !self.enabled {
            return;
        }
        // Sinking and raising the button repaints only the button. Where a
        // press takes the focus, the container repaints whatever had it.
        match event {
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            } if self.rect.contains(*pos) && self.press == Press::None => {
                self.press = Press::Mouse;
                self.armed = true;
                ctx.request_focus();
                ctx.request_paint_rect(self.rect);
            }
            Event::PointerMove { pos } if self.press == Press::Mouse => {
                let armed_now = self.rect.contains(*pos);
                if armed_now != self.armed {
                    self.armed = armed_now;
                    ctx.request_paint_rect(self.rect);
                }
            }
            Event::PointerUp {
                pos,
                button: MouseButton::Left,
                ..
            } if self.press == Press::Mouse => {
                let fire = self.armed && self.rect.contains(*pos);
                self.press = Press::None;
                self.armed = false;
                ctx.request_paint_rect(self.rect);
                if fire {
                    self.fire(ctx);
                }
            }
            Event::PointerLeave if self.press == Press::Mouse && self.armed => {
                self.armed = false;
                ctx.request_paint_rect(self.rect);
            }
            // Alt with the `&`-marked letter presses the button, wherever the
            // focus is. Most backends send it as a `KeyDown` carrying the
            // letter, some as a `Char`.
            Event::KeyDown {
                key: Key::Char(ch),
                modifiers,
            }
            | Event::Char { ch, modifiers }
                if modifiers.mnemonic_alt() && self.mnemonic == Some(ch.to_ascii_lowercase()) =>
            {
                ctx.request_focus();
                ctx.request_paint_rect(self.rect);
                self.fire(ctx);
                // The rest of the keystroke — its text, where a backend types
                // it, and its release — reaches nothing, as for a caption.
                ctx.swallow_key_until_release();
                ctx.consume_event();
            }
            // Keyboard arm: Enter / Space while focused (or Enter anywhere when
            // we're the default-button accelerator) sinks the button; the action
            // waits for the matching KeyUp, so a held key fires once, on release,
            // just like a mouse press. The *first* KeyDown arms; an autorepeated
            // one is a no-op — but we still consume it, so a held default-button
            // accelerator can't leak past us to a focused sibling (e.g. in a
            // `Container`) and arm that one too.
            Event::KeyDown { key, modifiers }
                if self.press != Press::Mouse
                    && !modifiers.has_command()
                    && self.keyboard_arms(key) =>
            {
                if self.press == Press::None {
                    self.press = Press::Keyboard;
                    self.armed = true;
                    ctx.request_paint_rect(self.rect);
                }
                ctx.consume_event();
            }
            // Keyboard fire: release of the arming key activates if still armed.
            // If the user pressed Escape mid-press (handled below) we land here
            // with `armed == false` and just clean up without firing.
            Event::KeyUp { key, modifiers }
                if self.press == Press::Keyboard
                    && !modifiers.has_command()
                    && self.keyboard_arms(key) =>
            {
                let fire = self.armed;
                self.press = Press::None;
                self.armed = false;
                ctx.request_paint_rect(self.rect);
                if fire {
                    self.fire(ctx);
                }
                ctx.consume_event();
            }
            // Escape during a keyboard press cancels the arm — the matching
            // KeyUp won't fire. We consume the event so a hosting modal /
            // dialog *doesn't* also treat the same Escape as a dismiss
            // request: the first Esc backs out of the in-flight press, the
            // next one closes the dialog.
            Event::KeyDown {
                key: Key::Named(NamedKey::Escape),
                ..
            } if self.press == Press::Keyboard => {
                self.press = Press::None;
                self.armed = false;
                ctx.request_paint_rect(self.rect);
                ctx.consume_event();
            }
            _ => {}
        }
    }

    fn captures_pointer(&self) -> bool {
        self.press == Press::Mouse
    }

    /// Focused, the button takes Enter ahead of the dialog's default button:
    /// Enter presses the button the focus is on.
    fn takes_key(&self, key: Key, modifiers: Modifiers) -> bool {
        self.focused
            && self.enabled
            && key == Key::Named(NamedKey::Enter)
            && !modifiers.has_command()
    }

    fn has_default_button(&mut self) -> bool {
        self.default
    }

    fn show_default(&mut self, shown: DefaultShown) {
        let was = self.shows_default();
        self.default_shown = shown;
        if self.shows_default() != was {
            self.redraw.request();
        }
    }

    fn button_label(&self) -> Option<&str> {
        Some(&self.label)
    }

    fn focusable(&self) -> bool {
        self.enabled
    }

    fn set_focused(&mut self, focused: bool) {
        if self.focused != focused {
            self.redraw.request();
        }
        self.focused = focused;
        // Losing focus mid keyboard-press (the user tabbed away while holding
        // Enter) cancels the arm — there's no way to receive the matching
        // KeyUp here, and we don't want to fire when focus returns later.
        if !focused && self.press == Press::Keyboard {
            self.press = Press::None;
            self.armed = false;
        }
    }

    fn layout(&mut self, bounds: Rect) {
        self.fit = false;
        self.set_rect(bounds);
    }

    fn fit(&mut self, painter: &Painter, theme: &Theme) {
        if !self.fit {
            return;
        }
        let measure = |label: &str| {
            let display = parse_label(label).display;
            painter
                .measure_text_styled(
                    &display,
                    theme.font_size,
                    FontFamily::Sans,
                    theme.button_style,
                )
                .w
        };
        let text_w = std::iter::once(&self.label)
            .chain(&self.room_for)
            .map(|l| measure(l))
            .max()
            .unwrap_or(0);
        let line = painter.measure_text("", theme.font_size).h;
        let face = match (&self.icon, self.label.is_empty()) {
            (None, _) => text_w,
            (Some(_), true) => ICON_SIZE,
            (Some(_), false) => ICON_SIZE + ICON_GAP + text_w,
        };
        let w = (face + 2 * FIT_PAD_X).max(FIT_MIN_W);
        let h = line.max(ICON_SIZE) + 2 * FIT_PAD_Y;
        self.rect = Rect::new(self.rect.x, self.rect.y, w, h);
    }

    /// A default button doubles as an Enter accelerator for the entire
    /// container — pressing Enter while any non-button widget holds focus
    /// fires the default action. We piggyback on the existing accelerator
    /// routing so the parent container forwards keyboard events here
    /// even when the focus is parked on a sibling. A disabled default
    /// button gives up the accelerator so Enter falls through.
    /// A button with an `&` mnemonic takes its Alt+letter the same way.
    fn accepts_accelerators(&self) -> bool {
        (self.default || self.mnemonic.is_some()) && self.enabled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Modifiers;
    use crate::geometry::Point;

    fn enter() -> Event {
        Event::KeyDown {
            key: Key::Named(NamedKey::Enter),
            modifiers: Modifiers::default(),
        }
    }

    #[test]
    fn a_button_leaves_the_pointer_at_the_default_arrow() {
        // Like every modern toolkit, a push button keeps the normal arrow — the
        // hand/finger is reserved for hyperlinks. Hovering must not request a
        // cursor, so the runtime falls back to `Cursor::Default`.
        let mut button = Button::new(Rect::new(0, 0, 70, 26), "OK");
        let mut ctx = EventCtx::new();
        button.event(
            &Event::PointerMove {
                pos: Point::new(10, 10),
            },
            &mut ctx,
        );
        assert_eq!(ctx.cursor_request, None);
    }

    #[test]
    fn held_default_button_consumes_its_autorepeat() {
        // A default button arms on Enter even unfocused (the dialog
        // accelerator). While it stays armed, every autorepeated Enter must
        // also be consumed — otherwise, hosted in a `Container` next to a
        // focused sibling, the held key would leak through and arm that one too
        // (the "both buttons depressed" bug).
        let mut button = Button::new(Rect::new(0, 0, 70, 26), "OK").with_default(true);

        let mut ctx = EventCtx::new();
        button.event(&enter(), &mut ctx);
        assert!(ctx.is_consumed(), "the first Enter arms and is consumed");

        let mut ctx = EventCtx::new();
        button.event(&enter(), &mut ctx);
        assert!(
            ctx.is_consumed(),
            "an autorepeated Enter is still consumed while armed"
        );
    }

    #[test]
    fn button_from_closure_updates_when_shared_state_changes() {
        use crate::mock::MockBackend;

        let count = crate::shared(0_usize);
        let button = Button::from(crate::clone!(count, move || match count.get() {
            0 => "Attach…".into(),
            n => format!("Attached: {n}…"),
        }));
        assert_eq!(button.label(), "Attach…");

        let mut button = button;
        let backend = MockBackend::new(200, 60);
        backend.render(&mut button);

        count.set(2);
        backend.dispatch(&mut button, &Event::Tick);
        assert_eq!(button.label(), "Attached: 2…");
    }

    #[test]
    fn the_focused_button_takes_over_from_the_default_one() {
        use crate::WidgetExt;
        use crate::mock::MockBackend;
        use crate::widgets::{Container, TextInput};
        use std::cell::Cell;
        use std::rc::Rc;

        let (oks, cancels) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (o, c) = (oks.clone(), cancels.clone());
        let input = TextInput::new(Rect::new(10, 10, 150, 22)).shared();
        let ok = Button::new(Rect::new(10, 50, 70, 26), "OK")
            .with_default(true)
            .on_click(move |_, _| o.set(o.get() + 1))
            .shared();
        let cancel = Button::new(Rect::new(90, 50, 70, 26), "Cancel")
            .on_click(move |_, _| c.set(c.get() + 1))
            .shared();
        let mut root = Container::new(200, 100)
            .add(input.clone())
            .add(ok.clone())
            .add(cancel.clone());
        let backend = MockBackend::new(200, 100).with_damage_check(true);
        backend.render(&mut root);
        let press = |root: &mut Container, key: NamedKey| {
            backend.keystroke(root, Key::Named(key), Modifiers::default());
        };
        let shown = || {
            (
                ok.with(Button::shows_default),
                cancel.with(Button::shows_default),
            )
        };

        press(&mut root, NamedKey::Tab);
        assert!(input.with(|i| i.is_focused()));
        assert_eq!(shown(), (true, false), "the default button shows as such");

        press(&mut root, NamedKey::Tab);
        assert!(ok.with(Button::is_focused));
        assert_eq!(shown(), (true, false), "focused, it still does");

        press(&mut root, NamedKey::Tab);
        assert!(cancel.with(Button::is_focused));
        assert_eq!(shown(), (false, true), "the focused button takes over");
        press(&mut root, NamedKey::Enter);
        assert_eq!((oks.get(), cancels.get()), (0, 1), "and Enter presses it");

        press(&mut root, NamedKey::Tab);
        assert!(input.with(|i| i.is_focused()));
        assert_eq!(shown(), (true, false), "off a button, the default is back");
        press(&mut root, NamedKey::Enter);
        assert_eq!((oks.get(), cancels.get()), (1, 1), "and Enter presses it");
    }

    #[test]
    fn without_a_default_button_none_shows_as_one() {
        use crate::WidgetExt;
        use crate::mock::MockBackend;
        use crate::widgets::Container;

        let a = Button::new(Rect::new(10, 10, 70, 26), "A").shared();
        let b = Button::new(Rect::new(90, 10, 70, 26), "B").shared();
        let mut root = Container::new(200, 60).add(a.clone()).add(b.clone());
        let backend = MockBackend::new(200, 60);
        backend.render(&mut root);
        backend.keystroke(&mut root, Key::Named(NamedKey::Tab), Modifiers::default());
        assert!(a.with(Button::is_focused));
        assert!(!a.with(Button::shows_default));
        assert!(!b.with(Button::shows_default));
    }
}
