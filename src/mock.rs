//! Offscreen backend for snapshot / image-based tests.
//!
//! The [`MockBackend`] mirrors the rendering pipeline of the live runtime
//! (`App::paint_main` and friends) but draws into an owned ARGB32 pixel
//! buffer instead of a winit/softbuffer surface. After a render the
//! resulting [`Snapshot`] exposes the raw pixels or a PNG encoding suitable
//! for `insta::assert_binary_snapshot!`.
//!
//! ```no_run
//! use saudade::*;
//! use saudade::mock::MockBackend;
//!
//! let mut root = Container::new(120, 40)
//!     .with_background(Color::WHITE)
//!     .add(Label::new(Rect::new(10, 12, 100, 16), "Hi"));
//!
//! let snap = MockBackend::new(120, 40).with_scale(2.0).render(&mut root);
//! let png_bytes = snap.to_png();
//! ```
//!
//! Input simulation is not implemented yet — once added, callers will be
//! able to feed [`Event`]s into the same backend to
//! drive widgets between renders.
//!
//! The backend renders a widget, not an [`App`](crate::App), so a menu bar
//! handed to [`App::with_menu_bar`](crate::App::with_menu_bar) isn't part of
//! what it draws. [`MenuBar::above`](crate::MenuBar::above) is the window the
//! runtime builds around the root for one on Windows, X11 and Wayland — render
//! that to show the app with its bar, the same on every host:
//!
//! ```no_run
//! # use saudade::*;
//! # use saudade::mock::MockBackend;
//! # let (menu_bar, root) = (MenuBar::new(Rect::new(0, 0, 0, 20)), Container::new(1, 1));
//! let mut window = menu_bar.above(root);
//! let snap = MockBackend::new(520, 340).render(&mut window);
//! ```

use std::rc::Rc;

use crate::background::{BackgroundPattern, BackgroundState};
use crate::chrome::{self, WindowChrome};
use crate::damage::Damage;
use crate::event::{DropAction, Event, EventCtx, Key, Modifiers, MouseButton, NamedKey};
use crate::font::{Font, FontSet};
use crate::geometry::{Color, Point, Rect, Size};
use crate::ime::ImeTracker;
use crate::painter::Painter;
use crate::redraw::WindowRedraw;
use crate::theme::Theme;
use crate::widget::{PopupKind, PopupRequest, Widget};
pub use crate::widgets::ShownDialog;
use crate::widgets::{DialogHost, Dialogs, DialogsHandle};

/// Offscreen renderer used by snapshot tests.
pub struct MockBackend {
    logical_size: Size,
    scale: f32,
    theme: Theme,
    font: Option<Rc<Font>>,
    serif_font: Option<Rc<Font>>,
    mono_font: Option<Rc<Font>>,
    /// The window background pattern painted behind the widget tree, exactly
    /// as the live backend's main surface does. Only [`Self::render_framed`]
    /// honors it (and only for non-dialog frames); the bare [`Self::render`]
    /// client-area pass stays plain.
    bg: BackgroundState,
    /// What [`Painter::screen_area`] reports, for widgets that place a popup
    /// against the display. `None` — the default — is the honest answer for an
    /// offscreen render; [`Self::with_screen_area`] fakes one.
    screen: Option<Rect>,
    /// What [`Painter::display_dpi`] reports. `None` by default, for the same
    /// reason; [`Self::with_display_dpi`] fakes one.
    display_dpi: Option<f32>,
    /// Whether the pretend window is fullscreen: what dispatches report through
    /// [`EventCtx::is_fullscreen`], updated as soon as a widget asks — the
    /// mock honors [`EventCtx::set_fullscreen`] on the spot. A `Cell` because
    /// [`Self::dispatch`] takes `&self`.
    fullscreen: std::cell::Cell<bool>,
    /// The modifier keys dispatches report through [`EventCtx::modifiers`] —
    /// see [`Self::set_modifiers`].
    modifiers: std::cell::Cell<Modifiers>,
    /// Whether a drag the window started is going on — see
    /// [`Self::set_dragging_out`].
    dragging_out: std::cell::Cell<bool>,
    /// The title a widget last gave the window with
    /// [`EventCtx::set_window_title`] — see [`Self::window_title`].
    title: std::cell::RefCell<Option<String>>,
    /// Whether the focused widget takes text, and what is being composed, as
    /// the live runtime keeps track of it — see [`Self::ime_area`].
    ime: std::cell::RefCell<ImeTracker>,
    /// Whether every [`Self::dispatch`] checks that the repaint it asks for
    /// covers what it changed — see [`Self::with_damage_check`].
    check_damage: bool,
    /// Whether [`Self::render`] or one of its kind has painted a tree yet:
    /// the damage check waits for it — see [`Self::with_damage_check`].
    rendered: std::cell::Cell<bool>,
    /// Where the widgets' [`Redraw`](crate::Redraw) handles take their
    /// requests, as on a live window.
    redraw: WindowRedraw,
    /// The dialogs handlers opened with [`EventCtx::show_info`],
    /// [`EventCtx::show_modal`] and their siblings, kept over the tree each
    /// call is handed, as an [`App`](crate::App) keeps them over its root —
    /// see [`Self::dialogs`].
    dialogs: DialogsHandle,
}

/// Which backdrop the content pass fills behind the widget tree, mirroring the
/// two fills the live runtime uses: a plain theme fill for the popup/dialog
/// pass, and the window background pattern for a regular main window.
#[derive(Clone, Copy)]
enum Backdrop {
    Plain,
    Pattern,
}

impl MockBackend {
    /// Create a backend that paints into a buffer matching a logical
    /// window of `width × height` pixels. The physical buffer size is
    /// `logical × scale` (rounded), exactly as the live runtime would
    /// receive from winit at the same DPI.
    pub fn new(width: i32, height: i32) -> Self {
        let backend = Self {
            logical_size: Size::new(width.max(1), height.max(1)),
            scale: 1.0,
            theme: Theme::default(),
            font: None,
            serif_font: None,
            mono_font: None,
            // The live runtime's default backdrop (`BackgroundState::from_env`
            // with nothing set): a forward-diagonal hatch in the theme's faint
            // ink — `superlight` on the default theme.
            bg: BackgroundState {
                pattern: BackgroundPattern::DiagonalForward,
                color: None,
            },
            screen: None,
            display_dpi: None,
            fullscreen: std::cell::Cell::new(false),
            modifiers: std::cell::Cell::new(Modifiers::default()),
            dragging_out: std::cell::Cell::new(false),
            title: std::cell::RefCell::new(None),
            ime: std::cell::RefCell::new(ImeTracker::default()),
            check_damage: crate::damage::checking(),
            rendered: std::cell::Cell::new(false),
            redraw: WindowRedraw::new(false),
            dialogs: Dialogs::handle(),
        };
        backend.sync_fit_context();
        backend
    }

    /// Repaint everything after any handler a widget runs, as
    /// [`App::with_repaint_after_handlers`](crate::App::with_repaint_after_handlers)
    /// does for a live window. Off by default.
    pub fn with_repaint_after_handlers(mut self, on: bool) -> Self {
        self.redraw.set_repaint_after_handlers(on);
        self
    }

    /// Check, on every [`Self::dispatch`], that what the event asked to have
    /// repainted covers everything it changed, and panic if it doesn't.
    ///
    /// The widget tree is painted before the event and after it, as it is laid
    /// out (no layout pass runs, as none does between frames in the live
    /// runtime), and the first frame is repainted where the event's damage
    /// says, the way the runtime would: any pixel that then still differs from
    /// the second frame is one the window would show stale. An event that
    /// asked for no repaint at all must change nothing; one that asked for a
    /// whole repaint is not checked.
    ///
    /// Events are checked only once this backend has rendered, as the live
    /// runtime always has painted the window before it delivers one. A widget
    /// that learns something while it paints (an editor its text metrics,
    /// say) would otherwise behave differently with the check on in a test
    /// that sends it events before it was ever painted.
    ///
    /// On by default when `SAUDADE_CHECK_DAMAGE` is set, so an app's existing
    /// UI tests check every event they send with
    /// `SAUDADE_CHECK_DAMAGE=1 cargo test`. Costs two extra paints per event.
    pub fn with_damage_check(mut self, check: bool) -> Self {
        self.check_damage = check;
        self
    }

    /// Start with the pretend window fullscreen (or not, the default). Widgets
    /// see it through [`EventCtx::is_fullscreen`], and [`Self::render_framed`]
    /// leaves the window chrome off, as a fullscreen window has none.
    pub fn with_fullscreen(self, fullscreen: bool) -> Self {
        self.fullscreen.set(fullscreen);
        self
    }

    /// Whether the pretend window is fullscreen — as configured, or as a widget
    /// last asked through [`EventCtx::set_fullscreen`] while handling an event
    /// from [`Self::dispatch`].
    pub fn is_fullscreen(&self) -> bool {
        self.fullscreen.get()
    }

    /// Pretend `modifiers` are held from now on: every later [`Self::dispatch`]
    /// reports them through [`EventCtx::modifiers`], as the live runtime does
    /// for whatever keys are down. (Key and button events still carry the
    /// modifiers they're built with.)
    pub fn set_modifiers(&self, modifiers: Modifiers) {
        self.modifiers.set(modifiers);
    }

    /// Pretend a drag the window started is going on (or not, the default):
    /// widgets see it through [`EventCtx::is_dragging_out`].
    pub fn set_dragging_out(&self, dragging: bool) {
        self.dragging_out.set(dragging);
    }

    /// The title a widget last gave the pretend window through
    /// [`EventCtx::set_window_title`] while handling an event from
    /// [`Self::dispatch`], or `None` if none has.
    pub fn window_title(&self) -> Option<String> {
        self.title.borrow().clone()
    }

    /// The dialogs open over the tree, bottom to top: the message boxes and
    /// dialogs handlers opened with [`EventCtx::show_info`],
    /// [`EventCtx::show_modal`] and their siblings.
    ///
    /// The mock keeps them as an [`App`](crate::App) keeps them over its root
    /// widget: over the tree each call is handed, the top one taking the
    /// events [`Self::dispatch`] sends — a key into the field of a dialog, a
    /// click on its OK — and [`Self::render`] opening the windows they show
    /// in. A dialog that closes is gone from here.
    ///
    /// ```
    /// # use saudade::*;
    /// # use saudade::mock::MockBackend;
    /// let mut root = Container::new(100, 40).add(
    ///     Button::new(Rect::new(8, 8, 80, 24), "Book")
    ///         .on_click(|_, cx| {
    ///             cx.show_info("Booked", "Have a nice flight.");
    ///         }),
    /// );
    /// let backend = MockBackend::new(100, 40);
    /// backend.render(&mut root);
    /// let (pos, button, modifiers) = (Point::new(40, 20), MouseButton::Left, Modifiers::default());
    /// backend.dispatch(&mut root, &Event::PointerDown { pos, button, modifiers });
    /// backend.dispatch(&mut root, &Event::PointerUp { pos, button, modifiers });
    ///
    /// let shown = backend.dialogs();
    /// assert_eq!(shown[0].message.as_deref(), Some("Have a nice flight."));
    ///
    /// let escape = Event::KeyDown { key: Key::Named(NamedKey::Escape), modifiers };
    /// backend.dispatch(&mut root, &escape);
    /// assert!(backend.dialogs().is_empty());
    /// ```
    pub fn dialogs(&self) -> Vec<ShownDialog> {
        self.dialogs.borrow().shown()
    }

    /// Click the button labeled `label` inside the topmost open dialog.
    /// Returns `true` if the button was found and clicked.
    ///
    /// Dispatches a left press and release at the button's center, going
    /// through the normal dialog event path (so handlers, validation, and
    /// closing all behave as they do for a real user click).
    pub fn click_dialog_button(&self, root: &mut dyn Widget, label: &str) -> bool {
        let Some(rect) = self.dialogs.borrow_mut().top_button_rect(label) else {
            return false;
        };
        self.click_at(root, Point::new(rect.x + rect.w / 2, rect.y + rect.h / 2));
        true
    }

    /// Click the button or the checkbox labeled `label` — with or without
    /// its `&` — as the user would: in the topmost dialog, if one is open,
    /// and in `root` otherwise. Whether there was one to click.
    ///
    /// ```
    /// # use saudade::*;
    /// # use saudade::mock::MockBackend;
    /// let sync = shared(false);
    /// let mut root = Form::new().unlabeled(Checkbox::fit("&Sync").bind(&sync, |s| s));
    /// let backend = MockBackend::new(200, 60);
    /// backend.render(&mut root);
    /// assert!(backend.click(&mut root, "Sync"));
    /// assert!(sync.get());
    /// ```
    pub fn click(&self, root: &mut dyn Widget, label: &str) -> bool {
        if !self.dialogs().is_empty() {
            return self.click_dialog_button(root, label);
        }
        let Some(rect) = find_button_rect(root, label) else {
            return false;
        };
        self.click_at(root, Point::new(rect.x + rect.w / 2, rect.y + rect.h / 2));
        true
    }

    /// Focus the field the caption `caption` names, with the Alt and the
    /// letter its `&` marks, as the user would: `"&Name:"` presses Alt+N.
    /// Whether the caption has a letter to press.
    ///
    /// ```
    /// # use saudade::*;
    /// # use saudade::mock::MockBackend;
    /// #[derive(Clone, Default)]
    /// struct Contact { name: String, email: String }
    ///
    /// let draft = shared(Contact::default());
    /// let mut root = Form::new()
    ///     .row("&Name:", TextInput::fit(12).bind(&draft, |c| &mut c.name))
    ///     .row("&Email:", TextInput::fit(12).bind(&draft, |c| &mut c.email));
    /// let backend = MockBackend::new(300, 80);
    /// backend.render(&mut root);
    /// backend.focus(&mut root, "&Email:");
    /// backend.type_text(&mut root, "ada@example.com");
    /// assert_eq!(draft.with(|c| c.email.clone()), "ada@example.com");
    /// ```
    pub fn focus(&self, root: &mut dyn Widget, caption: &str) -> bool {
        let Some(letter) = crate::widgets::mnemonic::parse_label(caption).mnemonic_char else {
            return false;
        };
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        self.keystroke(root, Key::Char(letter.to_ascii_lowercase()), alt);
        true
    }

    /// Read the control of type `T` that `caption` names — the first after
    /// a [`Form`](crate::Form) row's caption, or a checkbox or button with
    /// that label, in the window or a dialog open over it — with `read`, and
    /// hand back what it says; `None` if there is none. The caption matches
    /// with or without its `&`.
    ///
    /// ```
    /// # use saudade::*;
    /// # use saudade::mock::MockBackend;
    /// let open = shared(false);
    /// let mut root = Form::new()
    ///     .row("&Name:", TextInput::fit(12).with_text("Ada"))
    ///     .row("&Port:", NumberInput::fit(5).enabled_when(open.map(|o| *o)))
    ///     .unlabeled(Checkbox::fit("&Secure"));
    /// let backend = MockBackend::new(300, 100);
    /// backend.render(&mut root);
    /// assert_eq!(backend.find(&mut root, "Name:", |f: &TextInput| f.text()), Some("Ada".into()));
    /// assert_eq!(backend.find(&mut root, "&Port:", NumberInput::is_enabled), Some(false));
    /// assert_eq!(backend.find(&mut root, "Secure", Checkbox::is_checked), Some(false));
    /// ```
    pub fn find<T: 'static, R>(
        &self,
        root: &mut dyn Widget,
        caption: &str,
        read: impl FnOnce(&T) -> R,
    ) -> Option<R> {
        let wanted = crate::widgets::mnemonic::parse_label(caption).display;
        let mut read = Some(read);
        let mut result = None;
        let mut after_caption = false;
        fn search<T: 'static, R>(
            widget: &mut dyn Widget,
            wanted: &str,
            after_caption: &mut bool,
            read: &mut Option<impl FnOnce(&T) -> R>,
            result: &mut Option<R>,
        ) {
            if result.is_some() || !widget.is_visible() {
                return;
            }
            let labelled = widget
                .button_label()
                .is_some_and(|l| crate::widgets::mnemonic::parse_label(l).display == wanted);
            if let Some(any) = widget.as_any() {
                if let Some(t) = any.downcast_ref::<T>()
                    && (*after_caption || labelled)
                    && let Some(read) = read.take()
                {
                    *result = Some(read(t));
                    return;
                }
                if let Some(label) = any.downcast_ref::<crate::widgets::FocusLabel>() {
                    *after_caption = label.text() == wanted;
                    return;
                }
            }
            widget.for_each_child(&mut |child| search(child, wanted, after_caption, read, result));
        }
        // The window, and the dialogs open over it.
        let mut root = self.hosted(root);
        search(
            &mut root,
            &wanted,
            &mut after_caption,
            &mut read,
            &mut result,
        );
        result
    }

    /// Let `by` go by for the tasks that [sleep](crate::sleep) — at once,
    /// without waiting — and run those whose sleep is over, as a
    /// [`Tick`](Event::Tick) the live runtime would send then.
    pub fn advance(&self, root: &mut dyn Widget, by: std::time::Duration) -> DispatchOutcome {
        crate::tasks::advance_clock(by);
        self.dispatch(root, &Event::Tick)
    }

    /// Type `text` into whatever has the focus, a [keystroke](Self::keystroke)
    /// at a time: `'\n'` presses Enter and `'\t'` Tab.
    pub fn type_text(&self, root: &mut dyn Widget, text: &str) {
        let modifiers = self.modifiers.get();
        for ch in text.chars() {
            let key = match ch {
                '\n' => Key::Named(NamedKey::Enter),
                '\t' => Key::Named(NamedKey::Tab),
                ' ' => Key::Named(NamedKey::Space),
                ch => Key::Char(ch),
            };
            self.keystroke(root, key, modifiers);
        }
    }

    /// Click in the middle of `widget` — a handle on a widget in `root`, a
    /// field with no label to find it by, say.
    pub fn click_on(&self, root: &mut dyn Widget, widget: &dyn Widget) {
        let b = widget.bounds();
        self.click_at(root, Point::new(b.x + b.w / 2, b.y + b.h / 2));
    }

    /// Press the left button at `pos`, and let go.
    pub fn click_at(&self, root: &mut dyn Widget, pos: Point) {
        let button = MouseButton::Left;
        let modifiers = self.modifiers.get();
        self.dispatch(
            root,
            &Event::PointerDown {
                pos,
                button,
                modifiers,
            },
        );
        self.dispatch(
            root,
            &Event::PointerUp {
                pos,
                button,
                modifiers,
            },
        );
    }

    /// Cancel the topmost open dialog by dispatching Escape.
    pub fn cancel_dialog(&self, root: &mut dyn Widget) {
        self.dispatch(
            root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::Escape),
                modifiers: self.modifiers.get(),
            },
        );
    }

    /// Close the topmost open dialog programmatically without running its
    /// handlers. Returns `true` if a dialog was open.
    pub fn close_dialog(&self) -> bool {
        self.dialogs.borrow_mut().close_top()
    }

    /// Pretend the window sits on a display whose usable area is `area`, in the
    /// root widget's coordinates — what the live runtime works out from the
    /// monitor and the window's position. Widgets that keep a popup on screen
    /// (a [`ContextMenu`](crate::ContextMenu) panel) read it back through
    /// [`Painter::screen_area`], so this is how a test exercises that placement
    /// without a window server. Unset by default, which reads as "no screen to
    /// speak of" and leaves such a widget unbounded.
    pub fn with_screen_area(mut self, area: Rect) -> Self {
        self.screen = Some(area);
        self
    }

    /// Pretend the window sits on a display fitting `dpi` device pixels to the
    /// inch, which widgets drawing something at its real size read back through
    /// [`Painter::display_dpi`]. Unset by default: an offscreen render has no
    /// glass to measure.
    pub fn with_display_dpi(mut self, dpi: f32) -> Self {
        self.display_dpi = Some(dpi);
        self
    }

    /// Set the logical→physical scale factor. Defaults to 1.0. Use this
    /// to exercise fractional-DPI snapping at e.g. 1.25, 1.5, 2.0.
    pub fn with_scale(mut self, scale: f32) -> Self {
        self.scale = scale.max(0.01);
        self
    }

    pub fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self.sync_fit_context();
        self
    }

    /// Supply the sans-serif font used for [`Painter::text`]. Tests should
    /// bundle a known font (e.g. via `include_bytes!`) so glyph output stays
    /// byte-identical across machines.
    pub fn with_sans_font(mut self, font: Font) -> Self {
        self.font = Some(Rc::new(font));
        self.sync_fit_context();
        self
    }

    /// Supply the serif font used for [`Painter::text_styled`] with
    /// [`FontFamily::Serif`](crate::FontFamily::Serif).
    pub fn with_serif_font(mut self, font: Font) -> Self {
        self.serif_font = Some(Rc::new(font));
        self.sync_fit_context();
        self
    }

    /// Supply the monospace font used by the text editors and by
    /// [`Painter::text_styled`] with [`FontFamily::Mono`](crate::FontFamily::Mono).
    pub fn with_mono_font(mut self, font: Font) -> Self {
        self.mono_font = Some(Rc::new(font));
        self.sync_fit_context();
        self
    }

    /// Override the window background pattern painted behind the widget tree by
    /// [`Self::render_framed`] for regular (resizable / fixed) windows. Defaults
    /// to the live runtime's default — a forward-diagonal hatch in the theme's
    /// faint ink, `superlight` on the default theme.
    /// Dialog frames ignore this and stay plain, matching the live backend.
    pub fn with_background_pattern(mut self, pattern: BackgroundPattern, color: Color) -> Self {
        self.bg = BackgroundState {
            pattern,
            color: Some(color),
        };
        self
    }

    /// Make the pretend window as big as the runtime makes the window `config`
    /// describes around `root`: `config.size`, or else as big as `root`.
    /// Call it once the fonts are in, as an app's own [`App`](crate::App)
    /// would have them.
    ///
    /// `root` is [fit](Widget::fit) to what it shows first, as the runtime
    /// does before its window opens.
    pub fn sized_for(mut self, config: &crate::WindowConfig, root: &mut dyn Widget) -> Self {
        self.fit(root);
        let size = config.size_for(root);
        self.logical_size = Size::new(size.w.max(1), size.h.max(1));
        self
    }

    /// Logical size of the pretend window.
    pub fn logical_size(&self) -> Size {
        self.logical_size
    }

    /// Physical pixel size of the buffer that [`Self::render`] will
    /// produce.
    pub fn physical_size(&self) -> Size {
        let w = (self.logical_size.w as f32 * self.scale).round().max(1.0) as i32;
        let h = (self.logical_size.h as f32 * self.scale).round().max(1.0) as i32;
        Size::new(w, h)
    }

    /// Send a synthetic event to a widget tree, returning the
    /// [`DispatchOutcome`] flags the widget set on its `EventCtx`. Used by
    /// tests to drive focus / keyboard behavior without spinning up the
    /// full winit / Wayland runtime.
    ///
    /// The input method is kept track of as the live runtime does it: after a
    /// key, a click or a drop the focused widget is asked again whether it
    /// takes text (see [`EventCtx::set_ime_area`]), and
    /// [`DispatchOutcome::ime_area`] tells what came of it. An
    /// [`Event::Ime`](crate::Event::Ime) dispatched here counts as the
    /// platform's, so a later [`Ime::Preedit`](crate::Ime::Preedit) a probe
    /// sends repeats it.
    ///
    /// With [`Self::with_damage_check`] on, panics if the repaint the event
    /// asked for misses something it changed.
    pub fn dispatch(&self, root: &mut dyn Widget, event: &Event) -> DispatchOutcome {
        let mut root = self.hosted(root);
        let root: &mut dyn Widget = &mut root;
        let before =
            (self.check_damage && self.rendered.get()).then(|| self.paint_as_laid_out(root));
        let outcome = self.dispatch_unchecked(root, event);
        if let Some(before) = before {
            self.check_damage(root, event, before, &outcome.damage);
        }
        outcome
    }

    /// Press and release `key` with `modifiers` held, as the live runtime
    /// hands a key press to the tree: the [`KeyDown`](Event::KeyDown), then
    /// the [`Char`](Event::Char) it types — a letter, a space, a tab, but
    /// nothing while Ctrl, Alt or the logo key is held (see
    /// [`Modifiers::suppresses_text`]) — and the [`KeyUp`](Event::KeyUp). A
    /// widget that [swallows](EventCtx::swallow_key_until_release) the press,
    /// as a mnemonic does, drops the rest, as there.
    pub fn keystroke(&self, root: &mut dyn Widget, key: Key, modifiers: Modifiers) {
        if self
            .dispatch(root, &Event::KeyDown { key, modifiers })
            .swallowed
        {
            return;
        }
        let text = match key {
            Key::Char(ch) => Some(ch),
            Key::Named(NamedKey::Space) => Some(' '),
            Key::Named(NamedKey::Tab) => Some('\t'),
            _ => None,
        };
        if let Some(ch) = text
            && !modifiers.suppresses_text()
            && self
                .dispatch(root, &Event::Char { ch, modifiers })
                .swallowed
        {
            return;
        }
        self.dispatch(root, &Event::KeyUp { key, modifiers });
    }

    /// Panic if repainting `before` — `root` painted before `event` — where
    /// `damage` says doesn't give `root` as it paints now.
    fn check_damage(
        &self,
        root: &mut dyn Widget,
        event: &Event,
        before: Snapshot,
        damage: &Damage,
    ) {
        if damage.is_full() {
            return;
        }
        let mut repainted = before;
        if !damage.is_empty() {
            self.repaint_hosted(root, &mut repainted, damage);
        }
        let after = self.paint_as_laid_out(root);
        let area = (0, 0, after.width, after.height);
        if let Some((count, (x, y))) =
            crate::damage::differing(&repainted.pixels, &after.pixels, after.width, area, &[])
        {
            panic!(
                "saudade: {count} stale pixels after {event:?}, which asked to repaint {:?} \
                 (first at device pixel {x}, {y}); whatever changed there needs \
                 EventCtx::request_paint or a request_paint_rect covering it",
                damage.rects()
            );
        }
    }

    /// Paint `root` as it is laid out now, without a layout pass.
    fn paint_as_laid_out(&self, root: &mut dyn Widget) -> Snapshot {
        let physical = self.physical_size();
        let mut pixels = vec![0u32; (physical.w * physical.h) as usize];
        self.paint_pass(root, &mut pixels, physical, Backdrop::Plain, true, None);
        Snapshot {
            width: physical.w,
            height: physical.h,
            pixels,
        }
    }

    fn dispatch_unchecked(&self, root: &mut dyn Widget, event: &Event) -> DispatchOutcome {
        self.ime.borrow_mut().observe(event);
        let ctx = self.dispatch_once(root, event);
        let probe = self.ime.borrow_mut().settle(event, ctx.ime_area);
        let mut outcome = self.outcome(&ctx);
        if let Some(probe) = probe {
            let answer = self.dispatch_once(root, &probe);
            outcome.paint_requested |= answer.paint_requested;
            outcome.damage.merge(&answer.damage);
            self.ime.borrow_mut().probed(answer.ime_area);
        }
        self.turn_ime_off_unwanted();
        outcome.ime_area = self.ime_area();
        outcome
    }

    /// What the live runtime does as it turns the input method off: the
    /// composition is gone with it.
    fn turn_ime_off_unwanted(&self) {
        let mut ime = self.ime.borrow_mut();
        if ime.wanted().is_none() {
            let _ = ime.cancel();
        }
    }

    /// Ask the focused widget of `root` whether it takes text, as the live
    /// runtime does when its window opens — once the first focusable widget
    /// has the focus — and whenever the window comes to the front. The
    /// widget is sent the composition in progress as an
    /// [`Ime::Preedit`](crate::Ime::Preedit), an empty one when there is none.
    pub fn probe_ime(&self, root: &mut dyn Widget) -> DispatchOutcome {
        let mut root = self.hosted(root);
        let root: &mut dyn Widget = &mut root;
        let probe = self.ime.borrow().probe();
        let ctx = self.dispatch_once(root, &probe);
        self.ime.borrow_mut().probed(ctx.ime_area);
        self.turn_ime_off_unwanted();
        self.outcome(&ctx)
    }

    /// Where the input method would be anchored now — the caret area the
    /// focused widget last gave [`EventCtx::set_ime_area`] — or `None` while
    /// no widget that takes text has the focus, when the live runtime keeps
    /// the input method off.
    pub fn ime_area(&self) -> Option<Rect> {
        self.ime.borrow().wanted()
    }

    fn dispatch_once(&self, root: &mut dyn Widget, event: &Event) -> EventCtx {
        let mut ctx = EventCtx::with_fullscreen(self.fullscreen.get());
        ctx.modifiers = self.modifiers.get();
        ctx.dragging_out = self.dragging_out.get();
        crate::event::note_enter(event);
        root.event(event, &mut ctx);
        // An Edit menu's command, for the focused widget.
        if let Some(command) = ctx.edit_request.take() {
            root.edit(command, &mut ctx);
        }
        self.redraw.update(root, &mut ctx);
        if crate::event::note_focused_edits(root.edit_commands()) {
            self.redraw.update(root, &mut ctx);
        }
        // The tasks the event woke, or whose sleep is over, and what they
        // changed, as the live runtime runs them before it waits again.
        crate::tasks::fire_timers();
        if crate::tasks::run_ready() {
            root.event(&Event::Tick, &mut ctx);
            self.redraw.update(root, &mut ctx);
        }
        if crate::tasks::take_close_request() {
            ctx.close_requested = true;
        }
        // A dialog asked for from an `on_update`, or by code that isn't a
        // handler: what the live runtime opens before it waits again.
        if self.dialogs.borrow_mut().update(Some(&mut ctx)) {
            ctx.request_paint();
        }
        if let Some(fullscreen) = ctx.fullscreen_request {
            self.fullscreen.set(fullscreen);
        }
        if let Some(title) = ctx.title_request.take() {
            *self.title.borrow_mut() = Some(title);
        }
        ctx
    }

    fn outcome(&self, ctx: &EventCtx) -> DispatchOutcome {
        DispatchOutcome {
            paint_requested: ctx.paint_requested,
            damage: ctx.damage(),
            close_requested: ctx.close_requested,
            fullscreen_request: ctx.fullscreen_request,
            accepted_drop: ctx.accepted_drop,
            tick_at: ctx.tick_at,
            ime_area: self.ime_area(),
            swallowed: ctx.swallow_key,
        }
    }

    /// Lay out the widget at the backend's logical size, paint into a
    /// fresh buffer, and return a [`Snapshot`]. If the widget reports a
    /// [`PopupRequest`], the popup pass is
    /// composited on top of the main pass so the snapshot looks the same
    /// as what the user sees on-screen.
    pub fn render(&self, root: &mut dyn Widget) -> Snapshot {
        let mut root = self.hosted(root);
        let root: &mut dyn Widget = &mut root;
        // The bare client-area pass stays plain, like the live popup/dialog
        // pass; the window background pattern is reserved for the framed,
        // regular-window path (see [`Self::render_framed`]).
        let snapshot = self.render_backdrop(root, Backdrop::Plain, true);
        crate::tasks::frame_painted();
        snapshot
    }

    /// Shared body of [`Self::render`] and the content pass of
    /// [`Self::render_framed`] and [`Self::place_window`]. `backdrop` selects
    /// what is filled behind the
    /// widget tree before it paints — a plain theme fill or the window
    /// background pattern — exactly mirroring the live runtime's two passes.
    ///
    /// Without `dialogs`, an open dialog — and anything opened in it — is left
    /// out, as it is a window of its own on a [`Desktop`].
    fn render_backdrop(
        &self,
        root: &mut dyn Widget,
        backdrop: Backdrop,
        dialogs: bool,
    ) -> Snapshot {
        let physical = self.physical_size();
        // The runtime derives the logical content rect from the actual
        // physical buffer size rather than the requested logical size —
        // mirror that here so fractional scales (1.25, 1.5) match.
        let logical_w = (physical.w as f32 / self.scale).round().max(1.0) as i32;
        let logical_h = (physical.h as f32 / self.scale).round().max(1.0) as i32;
        // Widgets not yet laid out fit what they show first, as in the live
        // runtime before its window opens.
        self.fit(root);
        // What was asked for outside a dispatch — by a test, at startup, a
        // task — is open by the time the live runtime paints.
        crate::tasks::run_ready();
        self.dialogs.borrow_mut().update(None);
        root.layout(Rect::new(0, 0, logical_w, logical_h));
        // A whole frame shows everything as it is now: whatever the widgets'
        // repaint handles asked for is in it, as in the live runtime's first.
        let mut ctx = EventCtx::with_fullscreen(self.fullscreen.get());
        self.redraw.update(root, &mut ctx);

        let mut pixels = vec![0u32; (physical.w * physical.h) as usize];
        self.paint_pass(root, &mut pixels, physical, backdrop, dialogs, None);
        self.rendered.set(true);
        Snapshot {
            width: physical.w,
            height: physical.h,
            pixels,
        }
    }

    /// Repaint the part of `snapshot` — a [`Self::render`] of `root` — that
    /// `damage` covers, the way the live runtime does after a widget called
    /// [`EventCtx::request_paint_rect`]: the widget tree is painted clipped to
    /// the damage and every other pixel is left as it was. [`Damage::FULL`]
    /// repaints it all, as [`Self::render`] would.
    ///
    /// The tree isn't laid out again, as the runtime doesn't between frames.
    /// Comparing the result with a fresh [`Self::render`] tells whether a
    /// widget's damage covers everything it changed.
    pub fn repaint(&self, root: &mut dyn Widget, snapshot: &mut Snapshot, damage: &Damage) {
        let mut root = self.hosted(root);
        self.repaint_hosted(&mut root, snapshot, damage);
    }

    /// [`Self::repaint`] of a tree with the dialogs over it already.
    fn repaint_hosted(&self, root: &mut dyn Widget, snapshot: &mut Snapshot, damage: &Damage) {
        let physical = Size::new(snapshot.width, snapshot.height);
        if damage.is_full() {
            self.paint_pass(
                root,
                &mut snapshot.pixels,
                physical,
                Backdrop::Plain,
                true,
                None,
            );
            return;
        }
        let (origin_x, origin_y) = origin_centered(self.logical_size, self.scale, physical);
        let rects = crate::damage::to_physical(
            damage,
            self.scale,
            (origin_x, origin_y),
            physical.w,
            physical.h,
        );
        for clip in rects {
            self.paint_pass(
                root,
                &mut snapshot.pixels,
                physical,
                Backdrop::Plain,
                true,
                Some(clip),
            );
        }
    }

    /// One pass of the widget tree and the popups it has open over `pixels`,
    /// confined to `clip` (physical, end exclusive) if given.
    fn paint_pass(
        &self,
        root: &mut dyn Widget,
        pixels: &mut [u32],
        physical: Size,
        backdrop: Backdrop,
        dialogs: bool,
        clip: Option<crate::damage::PhysRect>,
    ) {
        let (origin_x, origin_y) = origin_centered(self.logical_size, self.scale, physical);
        let (clip_x0, clip_y0, clip_x1, clip_y1) = clip.unwrap_or((0, 0, physical.w, physical.h));

        {
            let mut painter = Painter::new(
                pixels,
                physical.w,
                physical.h,
                self.scale,
                origin_x,
                origin_y,
                self.fonts(),
            )
            .with_screen(self.screen)
            .with_display_dpi(self.display_dpi)
            .with_redraw_root(self.redraw.root_handle());
            painter.set_clip_phys(clip_x0, clip_y0, clip_x1 - clip_x0, clip_y1 - clip_y0);
            match backdrop {
                Backdrop::Plain => painter.fill_pattern(
                    self.theme.background,
                    BackgroundPattern::None,
                    self.theme.background,
                ),
                // Mirrors the live runtime: a root that paints its own
                // background gets only the letterbox around it.
                Backdrop::Pattern if root.paints_own_background() => painter.fill_pattern_around(
                    self.theme.background,
                    self.bg.pattern,
                    self.bg.ink(&self.theme),
                    root.bounds(),
                ),
                Backdrop::Pattern => painter.fill_pattern(
                    self.theme.background,
                    self.bg.pattern,
                    self.bg.ink(&self.theme),
                ),
            }
            crate::widget::paint_with_panes(root, &mut painter, &self.theme);
        }

        // Composite the popup stack outermost-first, so a dropdown opened
        // inside a dialog lands on top of the dialog — exactly the layering the
        // live runtime produces with its stack of popup windows.
        let mut popups = Vec::new();
        root.collect_popups(&mut popups);
        for req in &popups {
            // Outermost-first, so whatever follows a dialog was opened in it.
            if !dialogs && req.kind == PopupKind::Dialog {
                break;
            }
            let popup_phys_x = origin_x + (req.rect.x as f32 * self.scale).round() as i32;
            let popup_phys_y = origin_y + (req.rect.y as f32 * self.scale).round() as i32;
            let popup_phys_w = (req.rect.w as f32 * self.scale).round() as i32;
            let popup_phys_h = (req.rect.h as f32 * self.scale).round() as i32;
            let popup = (
                popup_phys_x,
                popup_phys_y,
                popup_phys_x + popup_phys_w,
                popup_phys_y + popup_phys_h,
            );
            let Some((x0, y0, x1, y1)) =
                crate::damage::intersect_phys(popup, (clip_x0, clip_y0, clip_x1, clip_y1))
            else {
                continue;
            };
            let mut painter = Painter::new(
                pixels,
                physical.w,
                physical.h,
                self.scale,
                origin_x,
                origin_y,
                self.fonts(),
            )
            .with_popup(req.id)
            .with_screen(self.screen)
            .with_display_dpi(self.display_dpi);
            painter.set_clip_phys(x0, y0, x1 - x0, y1 - y0);
            root.paint(&mut painter, &self.theme);
            painter.clear_clip();
        }
    }

    /// Render `root` at the backend's logical size, then compose Canoe-style
    /// window chrome around it — a desktop backdrop, a soft drop shadow, a
    /// title bar with window controls, and a frame — returning a [`Snapshot`]
    /// of the whole framed window. This is the screenshot path for capturing a
    /// window the way a user sees it on the desktop, rather than just its
    /// client area (which is what [`Self::render`] produces).
    ///
    /// A regular ([`WindowFrame::Resizable`] / [`WindowFrame::Fixed`]) window
    /// paints the [background pattern](Self::with_background_pattern) behind its
    /// content, exactly as the live backend's main surface does; a
    /// [`WindowFrame::Dialog`] stays plain, matching the live runtime's
    /// popup/dialog pass.
    ///
    /// The window is drawn *active* (focused) unless the chrome is
    /// [inactive](WindowChrome::with_active). [`WindowChrome`] picks the title and
    /// the frame style — [`WindowFrame::Resizable`], [`WindowFrame::Fixed`], or
    /// [`WindowFrame::Dialog`] — which differ in their window controls and
    /// border, matching Canoe's three window paints.
    ///
    /// With no desktop to put it on, a dialog `root` has open is drawn inside
    /// the window, as [`Self::render`] draws it. To show it as the window of
    /// its own it is on a real desktop, arrange both on a [`Desktop`].
    ///
    /// A [fullscreen](Self::is_fullscreen) window has no chrome to draw: it is
    /// the whole display, so the snapshot is just its content, over the
    /// window background.
    ///
    /// [`WindowFrame::Resizable`]: crate::WindowFrame::Resizable
    /// [`WindowFrame::Fixed`]: crate::WindowFrame::Fixed
    /// [`WindowFrame::Dialog`]: crate::WindowFrame::Dialog
    pub fn render_framed(&self, root: &mut dyn Widget, chrome: &WindowChrome) -> Snapshot {
        let mut root = self.hosted(root);
        let root: &mut dyn Widget = &mut root;
        let content = self.render_backdrop(root, Backdrop::for_chrome(chrome), true);
        if self.is_fullscreen() {
            return content;
        }
        let m = chrome::metrics(content.size(), self.scale, chrome);
        let mut framed = Snapshot::filled(m.buffer, chrome.desktop_background());
        self.paint_frame(&mut framed, (0, 0), &m, chrome, &content);
        framed
    }

    /// Render `root` and place it on `desktop`, framed in `chrome`, with its
    /// frame's top-left corner at `at` (logical desktop pixels) — the
    /// several-windows version of [`Self::render_framed`]. The window and its
    /// drop shadow go over whatever is already on the desktop, so place windows
    /// back to front. The desktop has its own color and size, so the chrome's
    /// desktop color and margin don't apply.
    ///
    /// A dialog `root` has open is left out: on a desktop it is a window of its
    /// own, which [`Self::place_dialog`] places. An open popup — a menu, a
    /// dropdown's list — still draws over the window, as it does in
    /// [`Self::render`].
    pub fn place_window(
        &self,
        desktop: &mut Desktop,
        at: Point,
        root: &mut dyn Widget,
        chrome: &WindowChrome,
    ) {
        let mut root = self.hosted(root);
        let root: &mut dyn Widget = &mut root;
        let content = self.render_backdrop(root, Backdrop::for_chrome(chrome), false);
        self.place(desktop, at, &content, chrome);
    }

    /// Place the dialog `root` has open on `desktop` as the window of its own
    /// the live runtime opens for it: framed as a dialog and titled with the
    /// dialog's title, its frame's top-left corner at `at` (logical desktop
    /// pixels). It is drawn active, as a modal dialog has the focus. Of several
    /// open dialogs, the frontmost is placed.
    ///
    /// Returns `false`, placing nothing, if `root` has no dialog open.
    pub fn place_dialog(&self, desktop: &mut Desktop, at: Point, root: &mut dyn Widget) -> bool {
        let mut root = self.hosted(root);
        let root: &mut dyn Widget = &mut root;
        // The main pass first, as the live runtime paints the main window
        // before its popups: it lays the tree out for the dialog to find its
        // size in.
        let _ = self.render_backdrop(root, Backdrop::Plain, false);
        let mut popups = Vec::new();
        root.collect_popups(&mut popups);
        let Some(dialog) = popups.into_iter().rfind(|p| p.kind == PopupKind::Dialog) else {
            return false;
        };
        let content = self.render_popup(root, &dialog);
        let chrome = WindowChrome::dialog(dialog.title.unwrap_or_default());
        self.place(desktop, at, &content, &chrome);
        true
    }

    /// Paint `req`'s window on its own, sized to it, as the live runtime paints
    /// each window it opens for a popup or dialog.
    fn render_popup(&self, root: &mut dyn Widget, req: &PopupRequest) -> Snapshot {
        let phys = |v: i32| (v as f32 * self.scale).round() as i32;
        let size = Size::new(phys(req.rect.w).max(1), phys(req.rect.h).max(1));
        let mut pixels = vec![0u32; (size.w * size.h) as usize];
        {
            let mut painter = Painter::new(
                &mut pixels,
                size.w,
                size.h,
                self.scale,
                -phys(req.rect.x),
                -phys(req.rect.y),
                self.fonts(),
            )
            .with_popup(req.id)
            .with_screen(self.screen)
            .with_display_dpi(self.display_dpi);
            painter.fill(self.theme.background);
            painter.set_clip_phys(0, 0, size.w, size.h);
            root.paint(&mut painter, &self.theme);
        }
        Snapshot {
            width: size.w,
            height: size.h,
            pixels,
        }
    }

    /// Frame `content` in `chrome` on `desktop`, the frame's top-left corner at
    /// `at` (logical desktop pixels).
    fn place(&self, desktop: &mut Desktop, at: Point, content: &Snapshot, chrome: &WindowChrome) {
        // Lay the frame out with just enough margin for its whole shadow; the
        // metrics put the frame at that margin, and the offset moves it to `at`.
        let chrome = chrome.clone().with_margin(chrome::SHADOW_SIZE);
        let m = chrome::metrics(content.size(), self.scale, &chrome);
        let x = (at.x as f32 * desktop.scale).round() as i32 - m.frame.x;
        let y = (at.y as f32 * desktop.scale).round() as i32 - m.frame.y;
        self.paint_frame(&mut desktop.snapshot, (x, y), &m, &chrome, content);
    }

    /// Paint the chrome `m` lays out, then blit `content` into its content
    /// slot, onto `canvas` shifted by `(x, y)` physical pixels — over whatever
    /// the canvas already holds, which shows through the drop shadow.
    fn paint_frame(
        &self,
        canvas: &mut Snapshot,
        (x, y): (i32, i32),
        m: &chrome::Metrics,
        chrome: &WindowChrome,
        content: &Snapshot,
    ) {
        {
            let mut painter = Painter::new(
                &mut canvas.pixels,
                canvas.width,
                canvas.height,
                // The chrome metrics are already in physical pixels, so the
                // painter draws 1:1 — no second scale pass over the frame.
                1.0,
                x,
                y,
                self.fonts(),
            );
            chrome::paint_window(&mut painter, m, chrome);
        }
        canvas.blit(content, x + m.content.x, y + m.content.y);
    }

    fn sync_fit_context(&self) {
        crate::widget::set_fit_fonts([
            self.font.clone(),
            self.serif_font.clone(),
            self.mono_font.clone(),
        ]);
        crate::widget::set_fit_theme(self.theme.clone());
    }

    /// [Fit](Widget::fit) `root` to what it shows, with the backend's fonts
    /// and theme.
    /// `root` with the dialogs the mock keeps over it, as an
    /// [`App`](crate::App) keeps them over its root: what each call that
    /// takes a tree works on. Widgets measured outside a paint from here on —
    /// a dialog shown — are measured with the fonts and theme the mock paints
    /// with.
    fn hosted<'a>(&self, root: &'a mut dyn Widget) -> DialogHost<&'a mut dyn Widget> {
        self.sync_fit_context();
        self.dialogs.borrow().publish_state();
        DialogHost::new(root, self.dialogs.clone())
    }

    fn fit(&self, root: &mut dyn Widget) {
        let mut nothing: [u32; 0] = [];
        let painter = Painter::new(&mut nothing, 0, 0, 1.0, 0, 0, self.fonts());
        crate::widget::fit_tree(root, &painter, &self.theme);
    }

    fn fonts(&self) -> FontSet<'_> {
        FontSet {
            sans: self.font.as_deref(),
            serif: self.serif_font.as_deref(),
            mono: self.mono_font.as_deref(),
        }
    }
}

/// A stretch of desktop to arrange several framed windows on — an app next to
/// the dialog it has open, say — for a screenshot of more than one window.
/// [`MockBackend::place_window`] and [`MockBackend::place_dialog`] each draw a
/// window on it, over the windows placed before.
///
/// ```no_run
/// use saudade::*;
/// use saudade::mock::{Desktop, MockBackend};
///
/// let mut editor = Container::new(240, 120).with_background(Color::WHITE);
/// let mut about = Container::new(160, 80);
///
/// let mut desktop = Desktop::new(420, 220, 2.0);
/// MockBackend::new(240, 120).with_scale(2.0).place_window(
///     &mut desktop,
///     Point::new(20, 20),
///     &mut editor,
///     &WindowChrome::resizable("Editor").with_active(false),
/// );
/// MockBackend::new(160, 80).with_scale(2.0).place_window(
///     &mut desktop,
///     Point::new(220, 100),
///     &mut about,
///     &WindowChrome::fixed("About"),
/// );
/// std::fs::write("desktop.png", desktop.snapshot().to_png()).unwrap();
/// ```
pub struct Desktop {
    scale: f32,
    snapshot: Snapshot,
}

impl Desktop {
    /// An empty desktop of `width × height` logical pixels, in Canoe's teal, at
    /// `scale` — the scale of the backends that place windows on it.
    pub fn new(width: i32, height: i32, scale: f32) -> Self {
        let scale = scale.max(0.01);
        let phys = |v: i32| ((v as f32 * scale).round() as i32).max(1);
        Self {
            scale,
            snapshot: Snapshot::filled(
                Size::new(phys(width), phys(height)),
                chrome::DESKTOP_BACKGROUND,
            ),
        }
    }

    /// Fill the desktop with `color` instead of the teal. It paints over every
    /// window placed so far, so pick the color first.
    pub fn with_background(mut self, color: Color) -> Self {
        self.snapshot.pixels.fill(color.0);
        self
    }

    /// The desktop, with every window placed on it so far.
    pub fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }
}

impl Backdrop {
    /// What a window framed in `chrome` fills behind its widgets.
    fn for_chrome(chrome: &WindowChrome) -> Self {
        if chrome.paints_background_pattern() {
            Backdrop::Pattern
        } else {
            Backdrop::Plain
        }
    }
}

fn origin_centered(logical: Size, scale: f32, physical: Size) -> (i32, i32) {
    let content_w = (logical.w as f32 * scale).round() as i32;
    let content_h = (logical.h as f32 * scale).round() as i32;
    let ox = ((physical.w - content_w) / 2).max(0);
    let oy = ((physical.h - content_h) / 2).max(0);
    (ox, oy)
}

/// Flags a widget can set on its `EventCtx` after handling an event,
/// surfaced for tests so they can confirm a button fired, focus moved,
/// etc.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DispatchOutcome {
    /// A widget called [`EventCtx::request_paint`]: the whole window is
    /// repainted.
    pub paint_requested: bool,
    /// What is repainted: [`Damage::FULL`] after a
    /// [`EventCtx::request_paint`], else whatever widgets gave
    /// [`EventCtx::request_paint_rect`]. [`MockBackend::repaint`] repaints it.
    pub damage: Damage,
    pub close_requested: bool,
    /// What a widget asked for with [`EventCtx::set_fullscreen`], if anything.
    pub fullscreen_request: Option<bool>,
    /// What a drop would do, as a widget said with [`EventCtx::accept_drop`]
    /// or [`EventCtx::accept_drop_as`]; `None` if none would take it.
    pub accepted_drop: Option<DropAction>,
    /// The earliest deadline a widget asked to be ticked at with
    /// [`EventCtx::request_tick_at`], if any. The mock keeps no clock: a test
    /// dispatches the [`Event::Tick`](crate::Event::Tick) itself.
    pub tick_at: Option<std::time::Instant>,
    /// Where the input method is anchored once the dispatch is over — the
    /// caret area the focused widget gave [`EventCtx::set_ime_area`] — or
    /// `None` when the live runtime would have it turned off: no widget that
    /// takes text has the focus. The same as [`MockBackend::ime_area`] then.
    pub ime_area: Option<Rect>,
    /// A widget asked for the rest of the key press to be dropped, with
    /// [`EventCtx::swallow_key_until_release`]: the text it would type and
    /// its release. [`MockBackend::keystroke`] heeds it, as the live runtime
    /// does.
    pub swallowed: bool,
}

/// Result of [`MockBackend::render`]. Holds a physical-pixel ARGB32
/// framebuffer plus its dimensions.
pub struct Snapshot {
    width: i32,
    height: i32,
    pixels: Vec<u32>,
}

impl Snapshot {
    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// Raw ARGB32 pixel buffer, row-major, top-down.
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// A `size` buffer filled with `color`.
    fn filled(size: Size, color: Color) -> Self {
        Self {
            width: size.w,
            height: size.h,
            pixels: vec![color.0; (size.w * size.h) as usize],
        }
    }

    fn size(&self) -> Size {
        Size::new(self.width, self.height)
    }

    /// Copy `src` in with its top-left corner at `(x, y)`, cropped to fit.
    fn blit(&mut self, src: &Snapshot, x: i32, y: i32) {
        let x0 = x.max(0);
        let x1 = (x + src.width).min(self.width);
        if x0 >= x1 {
            return;
        }
        let n = (x1 - x0) as usize;
        for row in y.max(0)..(y + src.height).min(self.height) {
            let from = ((row - y) * src.width + (x0 - x)) as usize;
            let to = (row * self.width + x0) as usize;
            self.pixels[to..to + n].copy_from_slice(&src.pixels[from..from + n]);
        }
    }

    /// Encode the framebuffer as a deterministic PNG byte stream — the
    /// canonical artifact for `insta::assert_binary_snapshot!`.
    pub fn to_png(&self) -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut buf, self.width as u32, self.height as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            let mut writer = encoder.write_header().expect("saudade::mock: png header");
            let mut rgba = Vec::with_capacity(self.pixels.len() * 4);
            for &px in &self.pixels {
                let a = ((px >> 24) & 0xFF) as u8;
                let r = ((px >> 16) & 0xFF) as u8;
                let g = ((px >> 8) & 0xFF) as u8;
                let b = (px & 0xFF) as u8;
                rgba.extend_from_slice(&[r, g, b, a]);
            }
            writer
                .write_image_data(&rgba)
                .expect("saudade::mock: png data");
        }
        buf
    }
}

/// The bounds of the button or checkbox labeled `label` — with or without its
/// `&` — in `widget`, among what shows.
pub(crate) fn find_button_rect(widget: &mut dyn Widget, label: &str) -> Option<Rect> {
    let wanted = crate::widgets::mnemonic::parse_label(label).display;
    fn search(widget: &mut dyn Widget, label: &str) -> Option<Rect> {
        if !widget.is_visible() {
            return None;
        }
        if widget
            .button_label()
            .is_some_and(|l| crate::widgets::mnemonic::parse_label(l).display == label)
        {
            return Some(widget.bounds());
        }
        let mut found = None;
        widget.for_each_child(&mut |child| {
            if found.is_none() {
                found = search(child, label);
            }
        });
        found
    }
    search(widget, &wanted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Container;
    use crate::background::PATTERN_COLORS;

    /// A regular (resizable / fixed) framed window paints the window background
    /// pattern behind its content, exactly like the live main surface; a dialog
    /// stays plain. With a `Solid` pattern and a transparent root the whole
    /// content slot is flooded with the pattern color for a regular window and
    /// left at the (plain) theme background for a dialog, so a pixel census of
    /// the framed buffer distinguishes the two without any baseline image.
    #[test]
    fn framed_regular_window_paints_pattern_but_dialog_stays_plain() {
        // A color the Canoe chrome palette never uses, so every matching pixel
        // came from the content backdrop.
        let distinct = Color::rgb(0xAB, 0xCD, 0xEF);
        // Transparent container: paints nothing, so the backdrop shows through.
        let build = || Container::new(40, 30);
        let backend =
            MockBackend::new(40, 30).with_background_pattern(BackgroundPattern::Solid, distinct);

        let census = |snap: &Snapshot| snap.pixels().iter().filter(|&&px| px == distinct.0).count();
        let content_px = (backend.physical_size().w * backend.physical_size().h) as usize;

        let resizable = backend.render_framed(&mut build(), &WindowChrome::resizable("App"));
        let dialog = backend.render_framed(&mut build(), &WindowChrome::dialog("App"));

        // Regular window: the entire content slot is the pattern color.
        assert_eq!(census(&resizable), content_px);
        // Dialog: the pattern is suppressed, so it appears nowhere.
        assert_eq!(census(&dialog), 0);
    }

    /// The default backend paints the live runtime's default backdrop — a
    /// `superlight` forward-diagonal hatch — behind a regular framed window, and
    /// suppresses it for a dialog.
    #[test]
    fn framed_uses_live_default_pattern() {
        let hatch = PATTERN_COLORS[0].1.0; // superlight, the default fg
        let build = || Container::new(40, 30);
        let backend = MockBackend::new(40, 30);

        let has_hatch = |snap: &Snapshot| snap.pixels().contains(&hatch);

        let resizable = backend.render_framed(&mut build(), &WindowChrome::resizable("App"));
        let dialog = backend.render_framed(&mut build(), &WindowChrome::dialog("App"));

        assert!(
            has_hatch(&resizable),
            "regular window should show the default hatch"
        );
        assert!(!has_hatch(&dialog), "dialog must stay plain");
    }

    /// The bare client-area pass keeps its plain fill — the pattern is reserved
    /// for the framed, regular-window path.
    #[test]
    fn bare_render_stays_plain() {
        let distinct = Color::rgb(0xAB, 0xCD, 0xEF);
        let mut root = Container::new(40, 30);
        let snap = MockBackend::new(40, 30)
            .with_background_pattern(BackgroundPattern::Solid, distinct)
            .render(&mut root);
        assert!(snap.pixels().iter().all(|&px| px != distinct.0));
    }

    fn count(snap: &Snapshot, color: Color) -> usize {
        snap.pixels().iter().filter(|&&px| px == color.0).count()
    }

    /// An inactive window's title bar is white where an active one's is navy.
    #[test]
    fn inactive_window_has_white_title_bar() {
        let backend = MockBackend::new(120, 30);
        let active =
            backend.render_framed(&mut Container::new(120, 30), &WindowChrome::fixed("App"));
        let inactive = backend.render_framed(
            &mut Container::new(120, 30),
            &WindowChrome::fixed("App").with_active(false),
        );
        assert!(count(&active, Color::NAVY) > 0);
        assert_eq!(count(&inactive, Color::NAVY), 0);
    }

    /// Windows on a desktop stack back to front: a later window covers an
    /// earlier one where they overlap, and its drop shadow falls over it.
    #[test]
    fn desktop_stacks_windows_back_to_front() {
        let distinct = Color::rgb(0xAB, 0xCD, 0xEF);
        let backend =
            MockBackend::new(40, 30).with_background_pattern(BackgroundPattern::Solid, distinct);
        let chrome = WindowChrome::fixed("App");
        let mut desktop = Desktop::new(120, 100, 1.0);

        backend.place_window(
            &mut desktop,
            Point::new(10, 10),
            &mut Container::new(40, 30),
            &chrome,
        );
        assert_eq!(count(desktop.snapshot(), distinct), 40 * 30);
        // The pixel the second window's shadow will fall on: inside the first
        // window's content, left of the second window's frame.
        let at = |desktop: &Desktop| desktop.snapshot().pixels()[50 * 120 + 25];
        assert_eq!(at(&desktop), distinct.0);

        backend.place_window(
            &mut desktop,
            Point::new(30, 30),
            &mut Container::new(40, 30),
            &chrome,
        );
        // The second window's content is whole, the first lost the overlap.
        assert!(count(desktop.snapshot(), distinct) < 2 * 40 * 30);
        assert!(count(desktop.snapshot(), distinct) >= 40 * 30);
        let shaded = at(&desktop);
        assert!(
            shaded & 0xFF < distinct.0 & 0xFF,
            "no shadow over the window behind"
        );
    }

    /// A dialog opened with `show_dialog` draws its content in the window
    /// `place_dialog` places, as the live runtime paints an opaque dialog
    /// window: with the main pass alone.
    #[test]
    fn place_dialog_draws_the_content_of_a_shown_dialog() {
        let backend = MockBackend::new(200, 150);
        let mut root = crate::Container::new(200, 150);
        backend.render(&mut root);
        let red = Color::rgb(200, 0, 0);
        crate::dialogs::show_dialog(
            "T",
            crate::DialogFrame::ok_cancel(crate::Container::new(60, 40).with_background(red)),
        );
        backend.render(&mut root);
        assert_eq!(backend.dialogs().len(), 1);
        let mut desktop = Desktop::new(400, 300, 1.0);
        assert!(backend.place_dialog(&mut desktop, Point::new(10, 10), &mut root));
        assert!(
            count(desktop.snapshot(), red) >= 60 * 40,
            "the dialog's content should be drawn"
        );
    }

    /// On a desktop, a dialog is a window of its own: `place_window` leaves it
    /// out of its parent, and `place_dialog` places it, framed and active.
    #[test]
    fn desktop_shows_dialog_as_window_of_its_own() {
        let backend = MockBackend::new(200, 150);
        let place = |dialog: crate::Dialog| {
            let mut root = crate::Column::new().add_overlay(dialog);
            let mut desktop = Desktop::new(300, 250, 1.0);
            let chrome = WindowChrome::fixed("App").with_active(false);
            backend.place_window(&mut desktop, Point::new(10, 10), &mut root, &chrome);
            let parent = desktop.snapshot().pixels().to_vec();
            let placed = backend.place_dialog(&mut desktop, Point::new(60, 60), &mut root);
            (parent, placed, count(desktop.snapshot(), Color::NAVY))
        };

        let (closed, placed, _) = place(crate::Dialog::new());
        assert!(!placed, "no dialog open, none to place");

        let mut dialog = crate::Dialog::new();
        dialog.show_info("Note", "Hello");
        let (parent, placed, navy) = place(dialog);
        assert_eq!(parent, closed, "the dialog drew inside its parent window");
        assert!(placed);
        assert!(navy > 0, "the dialog should have an active title bar");
    }
}
