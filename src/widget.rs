use std::cell::RefCell;
use std::rc::Rc;

use crate::event::{EditCommand, EditCommands, Event, EventCtx, Key, Modifiers, NamedKey};
use crate::geometry::{Rect, Size};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;

/// What kind of subordinate top-level a widget is asking the runtime to
/// host. The runtime maps this onto different windowing-system objects:
/// menus get override-redirect / xdg_popup chrome that's anchored to the
/// parent surface, dialogs get a real top-level window with transient /
/// modal hints and no fixed position.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PopupKind {
    /// Borderless dropdown-style popup, anchored to a point inside the
    /// parent surface. Used by [`MenuBar`](crate::widgets::MenuBar) and
    /// other "floating chrome" widgets.
    Popup,
    /// Decorationless modal dialog window. The widget paints its own
    /// chrome (title bar, border) and the runtime opens a real top-level
    /// window transient to the parent — without override-redirect on X11
    /// and as a regular `xdg_toplevel` on Wayland.
    Dialog,
}

/// Which popup a [`PopupRequest`] is for.
///
/// The runtime keeps a popup's window open for as long as it is asked for
/// with the same id, and paints it with a [`Painter`] whose
/// [`popup_id`](Painter::popup_id) is that id: a widget draws its popup's
/// body only in the pass whose id is its own. Several popups can be open at
/// once, of the same size at the same place, so nothing else tells them
/// apart.
///
/// A widget takes an id with [`PopupId::new`] and keeps it while its popup
/// is open. Taking a fresh one asks for a new window: a dialog does that
/// each time it opens, so the next one gets a window and a title of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PopupId(u64);

impl PopupId {
    /// An id no other popup has.
    pub fn new() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        PopupId(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl Default for PopupId {
    fn default() -> Self {
        Self::new()
    }
}

/// A widget asks the runtime to host its popup in a separate top-level
/// window. The runtime polls `Widget::popup_request` after each event and
/// matches the request against any existing popup window — opening,
/// repositioning, or closing as needed.
///
/// Made with [`PopupRequest::popup`] or [`PopupRequest::dialog`].
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct PopupRequest {
    /// Which popup this is: see [`PopupId`].
    pub id: PopupId,
    /// Popup's logical bounds in the *root widget's* coordinate space.
    /// The runtime translates this into screen coordinates by adding the
    /// main window's inner position and scaling by the current DPI for
    /// [`PopupKind::Popup`]. For [`PopupKind::Dialog`] only the size is
    /// significant — the WM / compositor decides the final placement.
    pub rect: Rect,
    /// What kind of host window the widget needs.
    pub kind: PopupKind,
    /// OS-level window title. `Some` for [`PopupKind::Dialog`] so the
    /// compositor / WM can label the toplevel; `None` for
    /// [`PopupKind::Popup`], which has no decorations to label.
    pub title: Option<String>,
}

impl PopupRequest {
    /// A borderless [`PopupKind::Popup`] — a menu, a dropdown's list — at
    /// `rect`.
    pub fn popup(id: PopupId, rect: Rect) -> Self {
        Self {
            id,
            rect,
            kind: PopupKind::Popup,
            title: None,
        }
    }

    /// A [`PopupKind::Dialog`] window of `rect`'s size, titled `title`.
    pub fn dialog(id: PopupId, rect: Rect, title: impl Into<String>) -> Self {
        Self {
            id,
            rect,
            kind: PopupKind::Dialog,
            title: Some(title.into()),
        }
    }
}

/// A part of the window a widget asks to have shown on a surface of its own,
/// which the compositor moves about and stacks without anything being drawn
/// again: see [`Widget::collect_panes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pane {
    /// What the widget knows the pane by, handed back to
    /// [`Widget::paint_pane`]. It has to stay the same for as long as the pane
    /// is shown — it is what tells a pane that moved from one that went away
    /// and another that came.
    pub id: u64,
    /// Where the pane is, in the *root widget's* coordinate space. What is
    /// painted outside it is cut off.
    pub rect: Rect,
}

/// The fundamental UI abstraction.
///
/// A widget owns its state, draws itself, and reacts to typed input events.
/// It does not own peer widgets and never reaches into the runtime directly —
/// repaint / close / focus requests are issued via [`EventCtx`].
///
/// A widget that wraps another one — to give it a type and methods of its
/// own, or to change a little of what it does — implements
/// [`Decorator`](crate::decorator::Decorator) instead, which passes every
/// hook it doesn't name on to the widget inside. A control of the app's own
/// that edits a value is a [`ValueWidget`](crate::ValueWidget) too, and binds
/// to a model like the built-in ones; [`Handlers`](crate::Handlers) keeps the
/// handlers it tells of the user's changes.
pub trait Widget {
    /// Logical bounds relative to the window root, in saudade pixels.
    fn bounds(&self) -> Rect;

    /// Render the widget in the normal pass.
    ///
    /// Paint what the widget's state is, and leave the state alone: a window
    /// repainted in part (see
    /// [`EventCtx::request_paint_rect`](crate::EventCtx::request_paint_rect)
    /// and [`Redraw`]) is painted clipped to the damage, up to a few times a
    /// frame, and containers skip the children that lie outside it. A model
    /// brought up to date here, or anything else changed, shows only inside
    /// the damage; the rest of the window keeps showing what was there. Bring
    /// state up to date in `event` (an [`Event::Tick`](crate::Event::Tick) for
    /// polling) and ask for the repaint it needs.
    ///
    /// A widget that holds children should paint only those
    /// [`Painter::should_paint`] says yes to, as the built-in containers do:
    /// the rest are clipped away anyway.
    fn paint(&mut self, painter: &mut Painter, theme: &Theme);

    /// Render anything that needs to float on top of *every* sibling — open
    /// menu popups, tooltips, drag previews. Runs after every widget's
    /// regular `paint` is finished. Default: no-op.
    fn paint_overlay(&mut self, _painter: &mut Painter, _theme: &Theme) {}

    /// Handle a typed input event. Default: ignore.
    fn event(&mut self, _event: &Event, _ctx: &mut EventCtx) {}

    /// Hand each widget this one holds to `f`: every child it owns and
    /// paints, open or closed, shown or not.
    ///
    /// The runtime walks the tree through this to find the widgets'
    /// [`Redraw`] handles — what lets a widget ask for its own repaint from a
    /// setter, see [`redraw_handle`](Self::redraw_handle) — and the widgets
    /// that want [`on_update`](Self::on_update). Every container implements
    /// it, and so does a shared `Rc<RefCell<W>>`, handing over the widget
    /// inside.
    ///
    /// A widget of the app's own that holds others needn't: the built-in
    /// widgets inside it still repaint just where they were painted. Only
    /// what can't say where it shows repaints the whole window — a widget
    /// that moved, a [`Redraw::request`] of a widget of the app's own — and
    /// the widgets that poll aren't polled. That last part is easy to miss:
    /// inside a container that doesn't hand over its children, every
    /// [`update_with`](crate::WidgetExt::update_with),
    /// [binding](crate::ValueWidget::bind),
    /// [`enabled_when`](crate::WidgetExt::enabled_when) and
    /// [`repaint_on_change`](crate::WidgetExt::repaint_on_change) quietly
    /// does nothing — so a container that holds any of them implements this.
    ///
    /// Default: no children.
    fn for_each_child(&mut self, _f: &mut dyn FnMut(&mut dyn Widget)) {}

    /// The handle this widget asks for its repaints with, outside its own
    /// [`event`](Self::event) — see [`Redraw`].
    ///
    /// A widget whose look changes only in its own `event`, through
    /// [`EventCtx::request_paint_rect`](crate::EventCtx::request_paint_rect),
    /// needs none, nor does one that only passes things on to its children,
    /// nor one that only asks with [`Redraw::request_rect`], which says where.
    /// Default: none.
    fn redraw_handle(&self) -> Option<&Redraw> {
        None
    }

    /// Everything the widget paints, in the same coordinates as
    /// [`bounds`](Self::bounds): where a [`Redraw::request`] repaints, and
    /// what a container checks against the part of the window being repainted
    /// before painting the widget at all.
    ///
    /// Widgets paint inside their bounds, as the default says; one that paints
    /// a little outside them — a focus ring, a shadow — says how far here, or
    /// it is cut off where a repaint of part of the window stops at its
    /// bounds. Popups and menus painted in
    /// [`paint_overlay`](Self::paint_overlay) needn't count.
    fn paint_bounds(&self) -> Rect {
        self.bounds()
    }

    /// Bring what the widget shows up to date with state it can't hear change
    /// — a model other widgets share and change — and ask for the repaint
    /// that needs.
    ///
    /// Called after every event, but only on widgets whose
    /// [`redraw_handle`](Self::redraw_handle) was made with
    /// [`Redraw::polling`]; the runtime reaches them through
    /// [`for_each_child`](Self::for_each_child). Note what was last shown,
    /// compare here, and ask [`Redraw::request`] (or
    /// [`EventCtx::request_paint_rect`](crate::EventCtx::request_paint_rect))
    /// for what differs. Runs after every event, pointer moves included, so
    /// keep it cheap.
    ///
    /// Usually the better way round is for whatever changes the state to ask
    /// for the repaint, with a clone of the widget's [`Redraw`]; this is for
    /// state that changes in too many places to keep track of.
    ///
    /// Requests that steer the dispatch — [`EventCtx::request_dismiss`],
    /// [`EventCtx::consume_event`], focus — come too late here; make them in
    /// `event`. Default: nothing.
    fn on_update(&mut self, _ctx: &mut EventCtx) {}

    /// Called after [`on_update`](Self::on_update) has been called on the
    /// widget and on every one under it that polls, on a widget whose
    /// [`redraw_handle`](Self::redraw_handle) polls: for a wrapper that
    /// hears what its children did in their `on_update`.
    #[doc(hidden)]
    fn after_update(&mut self, _ctx: &mut EventCtx) {}

    /// Called when the widget is *cancelled* — closed by Escape or a window's
    /// close button (which the runtime maps to Escape), with no child consuming
    /// that Escape first — rather than dismissed by its own request. A hosting
    /// [`Modal`](crate::widgets::Modal) calls it on its content just before
    /// tearing it down; the runtime calls it on the *root* widget when the main
    /// window is closed, so a dialog used directly as the window root gets the
    /// same hook. It does *not* fire when the content asked to be dismissed
    /// itself (e.g. an OK / Cancel button calling
    /// [`EventCtx::request_dismiss`]), since that path already chose what to
    /// commit or revert. A dialog that previews edits live overrides this to
    /// roll them back. Default: no-op.
    fn on_cancel(&mut self, _ctx: &mut EventCtx) {}

    /// Internal hook for capture-on-press dispatch. Default: never captured.
    /// Implementations like [`Button`](crate::widgets::Button) override this so
    /// pointer events keep flowing to them while a press is in progress, even
    /// if the cursor leaves the widget's bounds.
    fn captures_pointer(&self) -> bool {
        false
    }

    /// The size the widget would take if it had the room — for a row or a
    /// column, what its children need — even once it has been laid out at
    /// another: what a [`ScrollView`](crate::ScrollView) scrolls. `None`
    /// by default, for a widget whose bounds as it was built are its size.
    #[doc(hidden)]
    fn natural_size(&self) -> Option<Size> {
        None
    }

    /// Where the widget holding the keyboard focus is, inside this one: a
    /// container answers for the child it routes the keyboard to, and a
    /// focused widget with no children is its bounds. `None` for a widget
    /// with nothing focused in it — and by default, which leaves it to the
    /// container around. A [`ScrollView`](crate::ScrollView) scrolls it into
    /// view.
    #[doc(hidden)]
    fn focus_rect(&self) -> Option<Rect> {
        None
    }

    /// Whether the widget shows and takes up room: a [`Row`](crate::Row), a
    /// [`Column`](crate::Column) or a [`Form`](crate::Form) lays out only
    /// the children that are, as if the others weren't there. A widget
    /// [shown while a model says so](crate::WidgetExt::visible_when) answers
    /// it, and paints, takes events and the focus only while it is visible.
    /// `true` by default.
    fn is_visible(&self) -> bool {
        true
    }

    /// `true` if this widget accepts keyboard focus. The parent container
    /// remembers the last focusable widget the user clicked, and routes
    /// keyboard events only there.
    fn focusable(&self) -> bool {
        false
    }

    /// Enable or disable the widget: a disabled control greys out, takes no
    /// input and no focus. The default passes it on to every child (see
    /// [`for_each_child`](Self::for_each_child)), so a row, a column, a
    /// [`Form`](crate::Form) or a whole dialog body is enabled and disabled
    /// with everything in it; the built-in controls apply it to themselves.
    ///
    /// [`WidgetExt::enabled_when`](crate::WidgetExt::enabled_when) keeps it in
    /// step with a model.
    fn set_enabled(&mut self, enabled: bool) {
        self.for_each_child(&mut |child| child.set_enabled(enabled));
    }

    /// Inform the widget that it has gained or lost keyboard focus.
    /// Default: ignore. Editing widgets override this to show/hide their
    /// cursor or to commit pending input.
    fn set_focused(&mut self, _focused: bool) {}

    /// `true` if this widget should receive every keyboard event regardless
    /// of focus. Used by menu bars so that Alt+letter accelerators reach
    /// them even while a sibling (e.g., a text editor) holds focus.
    fn accepts_accelerators(&self) -> bool {
        false
    }

    /// Whether this widget, focused, takes `key` itself, ahead of the
    /// accelerators of the widgets around it: a multi-line editor takes Enter
    /// for a new line, where it would otherwise press a dialog's default
    /// button. A container answers for the child it has focused. Default:
    /// `false`.
    fn takes_key(&self, _key: Key, _modifiers: Modifiers) -> bool {
        false
    }

    /// Size the widget to what it shows, measured with the fonts and the theme
    /// it is painted with: a [`Label::fit`](crate::Label::fit) to its text, a
    /// [`Button::fit`](crate::Button::fit) to its label.
    ///
    /// The runtime calls it on every widget in the tree — reaching them
    /// through [`for_each_child`](Self::for_each_child), children before the
    /// widget holding them, so a [`Row`](crate::Row) or
    /// [`Column`](crate::Column) takes its children's new sizes — before the
    /// window opens, so a window [as big as its root](crate::WindowConfig::new)
    /// is as big as what the root shows. A widget added to the tree later isn't
    /// fit, but for the content of a [`Modal`](crate::Modal), which is fit as
    /// it is shown. Only measure here, the painter has nothing to paint into.
    ///
    /// Default: nothing.
    fn fit(&mut self, _painter: &Painter, _theme: &Theme) {}

    /// Position the widget inside the rectangle the parent has allocated.
    ///
    /// Layout containers (`Column`, etc.) call this to tell each child where
    /// it lives now; the widget should store the rect and propagate to its
    /// own children. The default is a no-op: widgets with absolute, fixed
    /// positions (the ones in retrofetch's about box) ignore the call and
    /// stay where they were placed at construction.
    fn layout(&mut self, _bounds: Rect) {}

    /// Ask the runtime to host a popup window for this widget. Returning
    /// `Some` makes the runtime open (or move) a borderless top-level
    /// window at the indicated logical-coord rect so the popup can extend
    /// past the main window's edges. Container widgets propagate this from
    /// their children. Default: no popup.
    ///
    /// Most callers should use [`collect_popups`](Widget::collect_popups),
    /// which gathers the *whole* active popup stack (e.g. a dropdown opened
    /// inside a dialog) rather than just one request.
    fn popup_request(&self) -> Option<PopupRequest> {
        None
    }

    /// Collect every popup this widget and its descendants currently want the
    /// runtime to host, outermost first.
    ///
    /// The runtime hosts these as a *stack* of popup windows: index 0 is the
    /// outermost (e.g. a modal dialog), later entries nest inside it (e.g. a
    /// [`Dropdown`](crate::widgets::Dropdown) list opened *within* that dialog).
    /// The default pushes this widget's own
    /// [`popup_request`](Widget::popup_request); container widgets override it
    /// to walk their children, and [`Modal`](crate::widgets::Modal) overrides it
    /// to also descend into its hosted content — that's what lets a dropdown in
    /// a dialog get its own popup window instead of being clipped to the dialog.
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        if let Some(req) = self.popup_request() {
            out.push(req);
        }
    }

    /// Collect the panes the window shows, bottom to top: parts of it that
    /// are each painted by [`paint_pane`](Widget::paint_pane), on top of what
    /// [`paint`](Widget::paint) draws. Only the *root* widget is asked.
    ///
    /// On Wayland each pane is a surface of its own (a subsurface of the
    /// window's), so moving one is the compositor's business and costs no
    /// drawing, and of a pane only the part a repaint asks for is drawn again
    /// (see [`EventCtx::request_paint_rect`]), and handed to the compositor
    /// only if it came out different. Elsewhere the panes are painted into the
    /// window like everything else. Either way a pane that moves, comes, goes
    /// or changes places with another needs no repaint asked for: the runtime
    /// looks at the panes after every event and puts that right itself.
    /// An [overlay](crate::WindowConfig::with_overlay) with panes shows *only* its
    /// panes on Wayland — its own surface is left bare, so that changing one
    /// part of it doesn't mean drawing the whole display again — so an overlay
    /// that has any should put everything it shows into them. Default: none.
    fn collect_panes(&self, _out: &mut Vec<Pane>) {}

    /// Paint pane `id`, in the root's coordinates like
    /// [`paint`](Widget::paint), with the painter clipped to the pane's rect.
    /// Default: nothing.
    fn paint_pane(&mut self, _id: u64, _painter: &mut Painter, _theme: &Theme) {}

    /// Try to give keyboard focus to this widget or one of its descendants.
    /// Returns `true` if a focusable target was located and now holds focus.
    ///
    /// The default implementation focuses `self` whenever
    /// [`Widget::focusable`] is true, which covers leaf widgets (TextEditor,
    /// List, …). Container widgets override this to walk their children and
    /// delegate, so a deeply-nested tree can still be initialized with a
    /// single top-level call.
    ///
    /// The runtime calls this on the root widget once after the first
    /// layout, so apps no longer need to wire focus manually unless they
    /// want a non-default initial target.
    fn focus_first(&mut self) -> bool {
        if self.focusable() {
            self.set_focused(true);
            true
        } else {
            false
        }
    }

    /// Like [`focus_first`](Self::focus_first), but the *last* focusable widget
    /// in this one: where Shift+Tab lands coming into it from the widget after.
    /// Default: [`focus_first`](Self::focus_first), the same for a widget that
    /// holds no others.
    fn focus_last(&mut self) -> bool {
        self.focus_first()
    }

    /// Move the keyboard focus one step on among the widgets inside this one,
    /// forward for a positive `dir` and back for a negative one, and say
    /// whether it could; `false` once the focus would leave it, at its last
    /// (or first) focusable widget, and the container around it moves on.
    ///
    /// This is how Tab gets through containers nested in containers: the
    /// outermost one sees the key first and asks its focused child to step on,
    /// down to the innermost. The built-in containers implement it; a widget
    /// that holds no others has nowhere to step. Default: `false`.
    fn focus_next(&mut self, _dir: i32, _ctx: &mut EventCtx) -> bool {
        false
    }

    /// How many widgets in this one take the focus, itself included: Tab moves
    /// the focus only where there are two or more, and leaves the key to a
    /// lone `TextEditor` otherwise. Containers add up their children's.
    /// Default: one if [`focusable`](Self::focusable), none otherwise.
    fn focus_count(&self) -> usize {
        usize::from(self.focusable())
    }

    /// `true` if this widget paints every pixel of its own
    /// [`bounds`](Widget::bounds) opaquely.
    ///
    /// The runtime asks the *root* widget this before each frame. When the
    /// answer is yes it lays the window background — the desktop pattern behind
    /// the widget tree — only in the letterbox around those bounds instead of
    /// across the whole surface, because the rest of it would be covered again
    /// before the frame is presented. On a HiDPI window that backdrop is the
    /// most expensive thing in the frame, and overdrawing it is the easiest
    /// thing in the frame to skip.
    ///
    /// Only say yes if it is true: the pixels the backdrop skips are left
    /// holding whatever the surface buffer happened to contain, which on most
    /// platforms is not the previous frame and not blank either. Default: no.
    fn paints_own_background(&self) -> bool {
        false
    }

    /// The label of a button or a checkbox — what
    /// [`MockBackend::click`](crate::mock::MockBackend::click) and
    /// [`click_dialog_button`](crate::mock::MockBackend::click_dialog_button)
    /// find it by. Default: `None`.
    fn button_label(&self) -> Option<&str> {
        None
    }

    /// Whether the widget has a use for more width than it asks for: a text
    /// field, a slider and an editor do; a dropdown, a number, a button or a
    /// row of swatches is best left as wide as it is. A [`Form`](crate::Form)
    /// row lays its control out by it. Default: `true`.
    fn stretches(&self) -> bool {
        true
    }

    /// The widget as an `Any`, for a test to read it by its caption:
    /// [`MockBackend::find`](crate::mock::MockBackend::find). The built-in
    /// controls give themselves; a container or a decorator need not, as the
    /// search goes on into its children. Default: `None`.
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        None
    }

    /// `true` if this widget needs periodic [`Event::Tick`](crate::event::Event::Tick)
    /// events to drive an animation. The runtime polls this after every
    /// dispatch and, while any widget in the tree wants ticks, fires
    /// `Tick` at roughly 60 Hz. Container widgets propagate from
    /// children. Default: no animation.
    fn wants_ticks(&self) -> bool {
        false
    }

    /// Called on the app's root widget when a [`Event::KeyDown`] reaches an
    /// open dialog hosted in [`App`](crate::App)'s dialog stack and neither
    /// the dialog nor its content consumes or closes on it — for app-wide
    /// shortcuts such as `F1` context-sensitive help (which can inspect
    /// [`dialogs::top_title`](crate::dialogs::top_title)). Return `true` to
    /// mark the key event consumed. Default: `false`.
    fn on_dialog_key(&mut self, _key: Key, _modifiers: Modifiers, _ctx: &mut EventCtx) -> bool {
        false
    }

    /// Carry out an Edit menu's `command` — Cut, Copy, Paste, Undo — as the
    /// widget with the keyboard focus, or pass it on to the focused one
    /// inside: what a menu item made by
    /// [`MenuItem::edit`](crate::MenuItem::edit) does. Whether it did. A
    /// container passes it on to its focused child. Default: `false`.
    fn edit(&mut self, _command: EditCommand, _ctx: &mut EventCtx) -> bool {
        false
    }

    /// The edit commands the widget — or the focused one inside it, for a
    /// container — can carry out now, and whether it takes text: what the
    /// Edit menu is enabled from (see [`focused_edits`](crate::focused_edits)).
    /// Default: none.
    fn edit_commands(&self) -> EditCommands {
        EditCommands::NONE
    }

    /// Whether this widget is, or holds, a [default](crate::Button::with_default)
    /// button — not counting the ones in a dialog it holds, which keeps its
    /// own. The runtime asks after every event, see
    /// [`show_default`](Self::show_default). Default: whether any child does,
    /// found through [`for_each_child`](Self::for_each_child).
    #[doc(hidden)]
    fn has_default_button(&mut self) -> bool {
        let mut found = false;
        self.for_each_child(&mut |child| found |= child.has_default_button());
        found
    }

    /// Tell the buttons in this widget which of them shows as the default —
    /// the one Enter presses. A focused button takes Enter, so once the focus
    /// is on one, it shows as the default in place of the default button.
    /// Default: tell every child, found through
    /// [`for_each_child`](Self::for_each_child).
    #[doc(hidden)]
    fn show_default(&mut self, shown: DefaultShown) {
        self.for_each_child(&mut |child| child.show_default(shown));
    }
}

/// Which button shows as the default in a window or a dialog: see
/// [`Widget::show_default`].
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DefaultShown {
    /// There is no default button: none shows as one.
    None,
    /// Enter presses the default button, which shows as one.
    Default,
    /// The focused widget takes Enter itself: a focused button shows as the
    /// default, and the default button doesn't.
    Focused,
}

/// Work out which button of the window or dialog `root` shows as the default
/// — see [`Widget::show_default`] — and tell them. A dialog in it does the
/// same for its own.
pub(crate) fn show_default_button(root: &mut dyn Widget) {
    let shown = if !root.has_default_button() {
        DefaultShown::None
    } else if root.takes_key(Key::Named(NamedKey::Enter), Modifiers::default()) {
        DefaultShown::Focused
    } else {
        DefaultShown::Default
    };
    root.show_default(shown);
}

/// A widget shared with the handlers that change it: the tree holds one clone
/// of the `Rc`, a callback another, and either can reach the widget.
///
/// ```ignore
/// let button = Rc::new(RefCell::new(Button::new(rect, "Launch")));
/// let check = Checkbox::new(rect, "Armed")
///     .on_toggle(clone!(button, move |_, _, on| button.borrow_mut().set_enabled(on)));
/// let root = Container::new(w, h).add(check).add(button);
/// ```
///
/// An app is better served by [`Shared`](crate::Shared), which
/// [`WidgetExt::shared`](crate::WidgetExt::shared) makes: it never hands out a
/// borrow, so a change can't collide with the runtime's.
///
/// Every hook is passed on to the widget inside, which the runtime also finds
/// through [`for_each_child`](Widget::for_each_child) — so its setters repaint
/// just it, and [`on_update`](Widget::on_update) reaches it there. A callback
/// mustn't hold a borrow of it while the runtime dispatches, paints or lays
/// out; `RefCell` panics if one does.
impl<W: Widget> Widget for Rc<RefCell<W>> {
    fn bounds(&self) -> Rect {
        self.borrow().bounds()
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        self.borrow_mut().paint(painter, theme);
    }
    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.borrow_mut().paint_overlay(painter, theme);
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.borrow_mut().event(event, ctx);
    }
    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut *self.borrow_mut());
    }
    fn paint_bounds(&self) -> Rect {
        self.borrow().paint_bounds()
    }
    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        self.borrow_mut().on_cancel(ctx);
    }
    fn captures_pointer(&self) -> bool {
        self.borrow().captures_pointer()
    }
    fn is_visible(&self) -> bool {
        self.borrow().is_visible()
    }
    fn focus_rect(&self) -> Option<Rect> {
        self.borrow().focus_rect()
    }
    fn natural_size(&self) -> Option<Size> {
        self.borrow().natural_size()
    }
    fn focusable(&self) -> bool {
        self.borrow().focusable()
    }
    fn set_focused(&mut self, focused: bool) {
        self.borrow_mut().set_focused(focused);
    }
    fn set_enabled(&mut self, enabled: bool) {
        self.borrow_mut().set_enabled(enabled);
    }
    fn accepts_accelerators(&self) -> bool {
        self.borrow().accepts_accelerators()
    }
    fn takes_key(&self, key: Key, modifiers: Modifiers) -> bool {
        self.borrow().takes_key(key, modifiers)
    }
    fn layout(&mut self, bounds: Rect) {
        self.borrow_mut().layout(bounds);
    }
    fn popup_request(&self) -> Option<PopupRequest> {
        self.borrow().popup_request()
    }
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.borrow().collect_popups(out);
    }
    fn focus_first(&mut self) -> bool {
        self.borrow_mut().focus_first()
    }
    fn focus_last(&mut self) -> bool {
        self.borrow_mut().focus_last()
    }
    fn focus_next(&mut self, dir: i32, ctx: &mut EventCtx) -> bool {
        self.borrow_mut().focus_next(dir, ctx)
    }
    fn focus_count(&self) -> usize {
        self.borrow().focus_count()
    }
    fn paints_own_background(&self) -> bool {
        self.borrow().paints_own_background()
    }
    fn wants_ticks(&self) -> bool {
        self.borrow().wants_ticks()
    }
    fn on_dialog_key(&mut self, key: Key, modifiers: Modifiers, ctx: &mut EventCtx) -> bool {
        self.borrow_mut().on_dialog_key(key, modifiers, ctx)
    }
    fn edit(&mut self, command: EditCommand, ctx: &mut EventCtx) -> bool {
        self.borrow_mut().edit(command, ctx)
    }
    fn edit_commands(&self) -> EditCommands {
        self.borrow().edit_commands()
    }
    fn stretches(&self) -> bool {
        self.borrow().stretches()
    }
    fn collect_panes(&self, out: &mut Vec<Pane>) {
        self.borrow().collect_panes(out);
    }
    fn paint_pane(&mut self, id: u64, painter: &mut Painter, theme: &Theme) {
        self.borrow_mut().paint_pane(id, painter, theme);
    }
}

/// A boxed widget is a widget: every hook is the one of the widget inside.
impl Widget for Box<dyn Widget> {
    fn bounds(&self) -> Rect {
        (**self).bounds()
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        (**self).paint(painter, theme);
    }
    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        (**self).paint_overlay(painter, theme);
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        (**self).event(event, ctx);
    }
    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        (**self).for_each_child(f);
    }
    fn redraw_handle(&self) -> Option<&Redraw> {
        (**self).redraw_handle()
    }
    fn paint_bounds(&self) -> Rect {
        (**self).paint_bounds()
    }
    fn on_update(&mut self, ctx: &mut EventCtx) {
        (**self).on_update(ctx);
    }
    fn after_update(&mut self, ctx: &mut EventCtx) {
        (**self).after_update(ctx);
    }
    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        (**self).on_cancel(ctx);
    }
    fn captures_pointer(&self) -> bool {
        (**self).captures_pointer()
    }
    fn is_visible(&self) -> bool {
        (**self).is_visible()
    }
    fn focus_rect(&self) -> Option<Rect> {
        (**self).focus_rect()
    }
    fn natural_size(&self) -> Option<Size> {
        (**self).natural_size()
    }
    fn focusable(&self) -> bool {
        (**self).focusable()
    }
    fn set_enabled(&mut self, enabled: bool) {
        (**self).set_enabled(enabled);
    }
    fn set_focused(&mut self, focused: bool) {
        (**self).set_focused(focused);
    }
    fn accepts_accelerators(&self) -> bool {
        (**self).accepts_accelerators()
    }
    fn takes_key(&self, key: Key, modifiers: Modifiers) -> bool {
        (**self).takes_key(key, modifiers)
    }
    fn fit(&mut self, painter: &Painter, theme: &Theme) {
        (**self).fit(painter, theme);
    }
    fn layout(&mut self, bounds: Rect) {
        (**self).layout(bounds);
    }
    fn popup_request(&self) -> Option<PopupRequest> {
        (**self).popup_request()
    }
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        (**self).collect_popups(out);
    }
    fn collect_panes(&self, out: &mut Vec<Pane>) {
        (**self).collect_panes(out);
    }
    fn paint_pane(&mut self, id: u64, painter: &mut Painter, theme: &Theme) {
        (**self).paint_pane(id, painter, theme);
    }
    fn focus_first(&mut self) -> bool {
        (**self).focus_first()
    }
    fn focus_last(&mut self) -> bool {
        (**self).focus_last()
    }
    fn focus_next(&mut self, dir: i32, ctx: &mut EventCtx) -> bool {
        (**self).focus_next(dir, ctx)
    }
    fn focus_count(&self) -> usize {
        (**self).focus_count()
    }
    fn paints_own_background(&self) -> bool {
        (**self).paints_own_background()
    }
    fn button_label(&self) -> Option<&str> {
        (**self).button_label()
    }
    fn wants_ticks(&self) -> bool {
        (**self).wants_ticks()
    }
    fn on_dialog_key(&mut self, key: Key, modifiers: Modifiers, ctx: &mut EventCtx) -> bool {
        (**self).on_dialog_key(key, modifiers, ctx)
    }
    fn edit(&mut self, command: EditCommand, ctx: &mut EventCtx) -> bool {
        (**self).edit(command, ctx)
    }
    fn edit_commands(&self) -> EditCommands {
        (**self).edit_commands()
    }
    fn stretches(&self) -> bool {
        (**self).stretches()
    }
    fn has_default_button(&mut self) -> bool {
        (**self).has_default_button()
    }
    fn show_default(&mut self, shown: DefaultShown) {
        (**self).show_default(shown);
    }
}

/// [Fit](Widget::fit) `widget` and everything in it, children first.
pub(crate) fn fit_tree(widget: &mut dyn Widget, painter: &Painter, theme: &Theme) {
    widget.for_each_child(&mut |child| fit_tree(child, painter, theme));
    widget.fit(painter, theme);
}

thread_local! {
    /// The theme the app fits its widgets with: see [`set_fit_theme`].
    static FIT_THEME: RefCell<Option<Theme>> = const { RefCell::new(None) };
    /// The fonts widgets are fit with outside a paint, in place of the
    /// system's: see [`set_fit_fonts`].
    static FIT_FONTS: RefCell<Option<FitFonts>> = const { RefCell::new(None) };
}

/// Sans, serif and mono, as [`set_fit_fonts`] takes them.
pub(crate) type FitFonts = [Option<std::rc::Rc<crate::font::Font>>; 3];

/// Fit widgets with `theme` from now on — the app's light theme, which it fits
/// its root with — wherever they are fit after the window opens: in a
/// [`Modal`](crate::Modal) shown later.
pub(crate) fn set_fit_theme(theme: Theme) {
    FIT_THEME.set(Some(theme));
}

/// Fit widgets with `fonts` from now on, where they are fit outside a paint,
/// rather than with the system's: the fonts a
/// [`MockBackend`](crate::mock::MockBackend) paints with, so what it shows
/// later is measured with the fonts it is drawn in.
pub(crate) fn set_fit_fonts(fonts: FitFonts) {
    FIT_FONTS.set(Some(fonts));
}

/// Run `f` with a painter that measures as the windows paint — with the
/// system's fonts, or those [`set_fit_fonts`] gave — and the theme the app
/// fits with (the default theme before an app runs): for widgets measured
/// outside a paint, when they are shown.
pub(crate) fn with_fit_painter<R>(f: impl FnOnce(&Painter, &Theme) -> R) -> R {
    use crate::font::{Font, FontFamily, FontSet};
    let fonts = FIT_FONTS
        .with_borrow(|fonts| fonts.clone())
        .unwrap_or_else(|| {
            [FontFamily::Sans, FontFamily::Serif, FontFamily::Mono].map(Font::system)
        });
    let [sans, serif, mono] = &fonts;
    let set = FontSet {
        sans: sans.as_deref(),
        serif: serif.as_deref(),
        mono: mono.as_deref(),
    };
    let mut nothing: [u32; 0] = [];
    let painter = Painter::new(&mut nothing, 0, 0, 1.0, 0, 0, set);
    let theme = FIT_THEME
        .with_borrow(|theme| theme.clone())
        .unwrap_or_default();
    f(&painter, &theme)
}

/// [Fit](Widget::fit) `widget` and everything in it outside a paint — see
/// [`with_fit_painter`].
pub(crate) fn fit_with_system_fonts(widget: &mut dyn Widget) {
    with_fit_painter(|painter, theme| fit_tree(widget, painter, theme));
}

/// Paint `root` the way a window that has no surfaces to give its panes shows
/// it: [`Widget::paint`], then each pane on top in turn, clipped to its rect —
/// those that lie in the part of the window being repainted.
pub(crate) fn paint_with_panes(root: &mut dyn Widget, painter: &mut Painter, theme: &Theme) {
    root.paint(painter, theme);
    let mut panes = Vec::new();
    root.collect_panes(&mut panes);
    for pane in panes {
        if !painter.visible(pane.rect) {
            continue;
        }
        let clip = painter.push_clip(pane.rect);
        root.paint_pane(pane.id, painter, theme);
        painter.restore_clip(clip);
    }
}
