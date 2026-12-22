use crate::event::{Event, EventCtx};
use crate::geometry::{Color, Rect, Size};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::{PopupRequest, Widget};
use crate::widgets::flex::{self, Align, Child, SizeMode};
use crate::widgets::{TabAction, focus, tab_action};

/// Vertical layout container. Each child is given a horizontal slice of the
/// column's bounds: either a *fixed* height it asked for, or it shares the
/// space left after every fixed child has been laid out (a *fill* child).
/// Optional *overlay* children sit on top of everything else — useful for
/// modal dialogs that should float over the menu bar / editor.
///
/// `Column` propagates `layout` to its children whenever its own bounds
/// change, which makes it the building block for windows whose chrome (menu
/// bar, status bar) sits at fixed sizes around a content widget that flexes
/// with the window — exactly what Notepad needs.
///
/// Like `Container`, it handles pointer capture, keyboard focus, accelerator
/// routing, and the overlay paint pass.
pub struct Column {
    bounds: Rect,
    background: Option<Color>,
    children: Vec<Child>,
    redraw: Redraw,
    /// Widgets that live on top of the column's normal layout. They
    /// receive the column's full bounds via `layout`, paint last (so they
    /// appear above siblings), and pre-empt event dispatch whenever they
    /// report `captures_pointer() == true` — the mechanism that makes
    /// modal dialogs actually modal.
    overlays: Vec<Box<dyn Widget>>,
    captured: Option<usize>,
    /// The child the pointer was last over, which is told when it leaves.
    hovered: Option<usize>,
    focused: Option<usize>,
    /// True while the focused child's focus is *visually* suspended because a
    /// menu or a modal overlay is up and owns the keyboard. The focus index in
    /// `focused` is kept so it can be handed straight back when the menu or
    /// overlay goes away; only the child's `set_focused` flag is toggled. See
    /// [`Column::sync_focus_suspend`].
    focus_suspended: bool,
    /// Logical pixels between neighbouring children.
    spacing: i32,
    /// Logical pixels between the column's edges and its children.
    padding: i32,
    align: Align,
    /// Laid out at least once; until then the column's bounds are its natural
    /// size, at the origin.
    laid_out: bool,
}

impl Column {
    pub fn new() -> Self {
        Self {
            bounds: Rect::new(0, 0, 0, 0),
            // Transparent by default (see `Container::new`): the runtime fills
            // the window with `theme.background`, so an opaque white here is
            // redundant. Set one only to override what shows behind the column.
            background: None,
            children: Vec::new(),
            redraw: Redraw::new(),
            overlays: Vec::new(),
            captured: None,
            hovered: None,
            focused: None,
            focus_suspended: false,
            spacing: 0,
            padding: 0,
            align: Align::Stretch,
            laid_out: false,
        }
    }

    /// Leave `spacing` logical pixels between neighbouring children.
    pub fn with_spacing(mut self, spacing: i32) -> Self {
        self.set_spacing(spacing);
        self
    }

    pub(crate) fn set_spacing(&mut self, spacing: i32) {
        self.spacing = spacing;
        self.refresh_natural();
    }

    /// Leave `padding` logical pixels between the column's edges and its
    /// children, all round. Overlays still get the whole column.
    pub fn with_padding(mut self, padding: i32) -> Self {
        self.set_padding(padding);
        self
    }

    pub(crate) fn set_padding(&mut self, padding: i32) {
        self.padding = padding;
        self.refresh_natural();
    }

    /// Put each child across the column as `align` says: stretched to the
    /// column's width (the default), or as wide as it was built, at the left,
    /// in the middle or at the right.
    pub fn with_align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Add a child as tall as it was built — its bounds' height — or as it
    /// [fits](Widget::fit) what it shows. With an [`Align`] other than
    /// `Stretch` it keeps its width too.
    // `add` is an intentional builder-style method name, not an arithmetic op.
    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, widget: impl Widget + 'static) -> Self {
        self.push(widget);
        self
    }

    pub fn push(&mut self, widget: impl Widget + 'static) {
        // Laid out again, every child may move.
        self.redraw.request();
        self.children
            .push(Child::new(Box::new(widget), SizeMode::Natural));
        self.refresh_natural();
    }

    /// Insert a natural-sized child at `index`, keeping focus and capture
    /// indices pointing at the same widgets.
    pub(crate) fn insert(&mut self, index: usize, widget: impl Widget + 'static) {
        self.redraw.request();
        let index = index.min(self.children.len());
        self.children
            .insert(index, Child::new(Box::new(widget), SizeMode::Natural));
        if let Some(f) = self.focused.as_mut()
            && *f >= index
        {
            *f += 1;
        }
        if let Some(c) = self.captured.as_mut()
            && *c >= index
        {
            *c += 1;
        }
        self.refresh_natural();
    }

    pub(crate) fn is_laid_out(&self) -> bool {
        self.laid_out
    }

    /// Update a natural-sized child's preferred height (e.g. a wrapped error
    /// line inside [`DialogFrame`](crate::DialogFrame)) and re-layout if
    /// already laid out.
    pub(crate) fn set_child_natural_height(&mut self, index: usize, height: i32) {
        if let Some(child) = self.children.get_mut(index)
            && child.natural.h != height
        {
            child.natural.h = height;
            self.redraw.request();
            if self.laid_out {
                let bounds = self.bounds;
                self.layout(bounds);
            } else {
                self.refresh_natural();
            }
        }
    }

    /// The size that fits every child at its own size: until the column is
    /// laid out, its bounds, so a column nests in a row or another column at
    /// that size.
    fn refresh_natural(&mut self) {
        if !self.laid_out {
            let h = flex::natural_length(&self.children, |s| s.h, self.spacing, self.padding);
            let w = flex::natural_breadth(&self.children, |s| s.w, self.padding);
            self.bounds = Rect::new(0, 0, w, h);
        }
    }

    pub fn with_background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    pub fn background(&self) -> Option<Color> {
        self.background
    }

    /// Fill the column with `background` behind its children, or with nothing,
    /// repainting it.
    pub fn set_background(&mut self, background: Option<Color>) {
        if background != self.background {
            self.background = background;
            self.redraw.request();
        }
    }

    /// Add a child with a *fixed* logical-pixel height. Width is always the
    /// full column width.
    pub fn add_fixed(mut self, widget: impl Widget + 'static, height: i32) -> Self {
        self.push_fixed(widget, height);
        self
    }

    pub fn push_fixed(&mut self, widget: impl Widget + 'static, height: i32) {
        // Laid out again, every child may move.
        self.redraw.request();
        self.children
            .push(Child::new(Box::new(widget), SizeMode::Fixed(height)));
        self.refresh_natural();
    }

    /// Add a child that fills the leftover height. Multiple fill children
    /// split the remaining space equally.
    pub fn add_fill(mut self, widget: impl Widget + 'static) -> Self {
        self.push_fill(widget);
        self
    }

    pub fn push_fill(&mut self, widget: impl Widget + 'static) {
        self.push_fill_boxed(Box::new(widget));
    }

    /// [`push_fill`](Self::push_fill) for a widget that is boxed already — an
    /// [`App`](crate::App)'s root, which it puts beneath its menu bar.
    pub(crate) fn push_fill_boxed(&mut self, widget: Box<dyn Widget>) {
        // Laid out again, every child may move.
        self.redraw.request();
        self.children.push(Child::new(widget, SizeMode::Fill));
        self.refresh_natural();
    }

    /// Add a widget that floats over the column, receives the column's
    /// *full* bounds on layout, and pre-empts event dispatch while it
    /// reports `captures_pointer() == true`. Use this for modal dialogs.
    pub fn add_overlay(mut self, widget: impl Widget + 'static) -> Self {
        self.push_overlay(widget);
        self
    }

    pub fn push_overlay(&mut self, widget: impl Widget + 'static) {
        self.redraw.request();
        self.overlays.push(Box::new(widget));
    }

    /// Direct keyboard focus to a specific child by index (its position among
    /// all children — fixed and fill — in add order). Clears any previous
    /// focus and delegates into the child via `focus_first`, so wrapper
    /// widgets pick the right nested leaf. Returns `true` if the index named a
    /// focusable child. Use it to choose a non-default initial focus target
    /// (e.g. focus a content list rather than a leading toolbar field).
    pub fn focus_child(&mut self, index: usize) -> bool {
        if self.children.get(index).map(|c| c.widget.focusable()) != Some(true) {
            return false;
        }
        if let Some(old) = self.focused
            && old != index
            && let Some(c) = self.children.get_mut(old)
        {
            c.widget.set_focused(false);
            self.redraw.request_rect(c.widget.paint_bounds());
        }
        let focused = self.children[index].widget.focus_first();
        if focused {
            self.focused = Some(index);
            self.redraw
                .request_rect(self.children[index].widget.paint_bounds());
        }
        focused
    }

    /// The child at `index`, in add order (fixed and fill children alike).
    pub(crate) fn child(&self, index: usize) -> Option<&dyn Widget> {
        self.children.get(index).map(|c| c.widget.as_ref())
    }

    /// How many children the column has, overlays aside.
    pub(crate) fn len(&self) -> usize {
        self.children.len()
    }

    /// The child at `index`, in add order, to change.
    /// Put the child at `index` inside what `wrap` makes of it.
    pub(crate) fn wrap_child(
        &mut self,
        index: usize,
        wrap: impl FnOnce(Box<dyn Widget>) -> Box<dyn Widget>,
    ) {
        if let Some(child) = self.children.get_mut(index) {
            let placeholder: Box<dyn Widget> = Box::new(Column::new());
            let widget = std::mem::replace(&mut child.widget, placeholder);
            child.widget = wrap(widget);
        }
    }

    pub(crate) fn child_mut(&mut self, index: usize) -> Option<&mut (dyn Widget + 'static)> {
        self.children.get_mut(index).map(|c| c.widget.as_mut())
    }

    /// The child holding the pointer, if it still holds it. A capture begins
    /// with a press but need not end with a pointer event: Escape closes the
    /// popup a child kept the pointer for. Nothing tells the container, so it
    /// asks the child rather than trust what it noted down.
    fn capturing(&self) -> Option<usize> {
        self.captured
            .filter(|&idx| self.children[idx].widget.captures_pointer())
    }

    /// Whether the focused child holds the pointer: an open popup, however it
    /// was opened.
    fn focused_captures(&self) -> bool {
        self.focused
            .and_then(|i| self.children.get(i))
            .is_some_and(|c| c.widget.captures_pointer())
    }

    fn choose_target(&self, event: &Event) -> Option<usize> {
        if event.is_keyboard() {
            return self.focused;
        }
        if let Some(idx) = self.captured {
            return Some(idx);
        }
        // A child holding an open popup (e.g. a `MenuBar` opened from the
        // keyboard) owns pointer events even though no press ever established
        // capture — otherwise a click would fall through to whatever sits behind
        // the popup that's drawn on top (the icon underneath an open menu).
        if let Some(idx) = self
            .children
            .iter()
            .position(|c| c.widget.accepts_accelerators() && c.widget.captures_pointer())
        {
            return Some(idx);
        }
        let pos = event.position()?;
        (0..self.children.len()).rev().find(|&i| {
            let child = &self.children[i].widget;
            child.is_visible() && child.bounds().contains(pos)
        })
    }

    /// True while a non-focused child menu is open and owns the keyboard.
    fn menu_capturing(&self) -> bool {
        self.children.iter().enumerate().any(|(i, c)| {
            Some(i) != self.focused
                && c.widget.accepts_accelerators()
                && c.widget.captures_pointer()
        })
    }

    /// Suspend the focused child's focus visual while a menu or modal overlay
    /// owns the keyboard, and hand it back when they go away — so the content
    /// behind an open menu / dialog reads as unfocused (e.g. a gray rather than
    /// blue selection) and, crucially, *also* drops out of keyboard-handling
    /// paths gated on its `focused` flag. Without this, an Enter that an open
    /// modal handles can — when the dispatcher or the windowing layer routes
    /// it twice (e.g. on X11, where focus across our own pop-up windows is
    /// the WM's call) — also reach the iconbox / list behind the dialog and
    /// reactivate it. The focus *index* is preserved throughout; only the
    /// child's `set_focused` flag is toggled, so the same widget regains
    /// focus the moment the menu / overlay goes away. Idempotent: the
    /// `focus_suspended` latch means each transition fires `set_focused`
    /// exactly once.
    fn sync_focus_suspend(&mut self) {
        let suspended = self.menu_capturing() || self.active_overlay().is_some();
        if suspended == self.focus_suspended {
            return;
        }
        self.focus_suspended = suspended;
        if let Some(idx) = self.focused
            && let Some(child) = self.children.get_mut(idx)
        {
            child.widget.set_focused(!suspended);
            self.redraw.request_rect(child.widget.paint_bounds());
        }
    }

    /// Index of the first overlay that's currently asserting pre-emptive
    /// capture (typically: a dialog that's just been shown).
    fn active_overlay(&self) -> Option<usize> {
        self.overlays.iter().position(|o| o.captures_pointer())
    }

    /// Whether the focused child takes `event`'s key itself — see
    /// [`Widget::takes_key`] — so that no accelerator around it gets it first.
    fn focused_takes(&self, event: &Event) -> bool {
        match event {
            Event::KeyDown { key, modifiers } | Event::KeyUp { key, modifiers } => {
                Widget::takes_key(self, *key, *modifiers)
            }
            _ => false,
        }
    }

    fn change_focus(&mut self, new_focus: Option<usize>, ctx: &mut EventCtx) {
        if new_focus == self.focused {
            // Already the branch the focus is in here — though the focus may
            // have left it since, or sit deeper in it than its first control:
            // a mnemonic means that first control, as Tab into the branch
            // would. Whatever in it shows the focus stops, and the branch is
            // entered afresh.
            if let Some(c) = new_focus.and_then(|i| self.children.get_mut(i)) {
                c.widget.set_focused(false);
                c.widget.focus_first();
                ctx.request_paint_rect(c.widget.paint_bounds());
            }
            return;
        }
        // Only the widget losing the focus and the one taking it change, so
        // only they are repainted — however they show it, whether or not they
        // can ask for a repaint of their own.
        if let Some(old) = self.focused
            && let Some(c) = self.children.get_mut(old)
        {
            c.widget.set_focused(false);
            ctx.request_paint_rect(c.widget.paint_bounds());
        }
        if let Some(new) = new_focus
            && let Some(c) = self.children.get_mut(new)
        {
            // Use `focus_first` so wrapper widgets that delegate focus to a
            // nested target get a chance to set up the right leaf.
            c.widget.focus_first();
            ctx.request_paint_rect(c.widget.paint_bounds());
        }
        self.focused = new_focus;
    }

    /// Index of the first focusable child after `from`, or `None` if there is
    /// none. Used to resolve a [`FocusLabel`]'s focus-next request.
    fn next_focusable_after(&self, from: usize) -> Option<usize> {
        (from + 1..self.children.len()).find(|&i| self.children[i].widget.focusable())
    }
}

impl Default for Column {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Column {
    fn natural_size(&self) -> Option<Size> {
        let h = flex::natural_length(&self.children, |s| s.h, self.spacing, self.padding);
        let w = flex::natural_breadth(&self.children, |s| s.w, self.padding);
        Some(Size::new(w, h))
    }

    fn focus_rect(&self) -> Option<Rect> {
        focus::rect(&self.children, self.focused)
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            f(child.widget.as_mut());
        }
        for overlay in &mut self.overlays {
            f(overlay.as_mut());
        }
    }

    /// Take the sizes the children fit to for theirs, until laid out.
    fn fit(&mut self, _painter: &Painter, _theme: &Theme) {
        if !self.laid_out {
            flex::refit(&mut self.children);
            self.refresh_natural();
        }
    }

    fn layout(&mut self, bounds: Rect) {
        if bounds != self.bounds {
            self.redraw.request_moved();
        }
        self.bounds = bounds;

        self.laid_out = true;

        let inner = bounds.inset(self.padding);
        let align = self.align;
        flex::lay_out(
            &mut self.children,
            |s| s.h,
            inner.y,
            inner.h,
            self.spacing,
            |child, y, h| {
                let (x, w) = flex::across(align, inner.x, inner.w, child.natural.w);
                child.widget.layout(Rect::new(x, y, w, h));
            },
        );

        // Overlays float over the whole column, so they receive the
        // column's bounds rather than a slot.
        for overlay in &mut self.overlays {
            overlay.layout(bounds);
        }
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        // Reconcile the focus visual with menu / overlay state just before
        // drawing, so an open menu or modal's keyboard ownership is reflected
        // (suspended content focus) regardless of which event-dispatch path
        // opened or closed it.
        self.sync_focus_suspend();
        if let Some(bg) = self.background {
            painter.fill_rect(self.bounds, bg);
        }
        for child in &mut self.children {
            if painter.should_paint(child.widget.as_ref()) {
                child.widget.paint(painter, theme);
            }
        }
        for child in &mut self.children {
            child.widget.paint_overlay(painter, theme);
        }
        for overlay in &mut self.overlays {
            overlay.paint(painter, theme);
            overlay.paint_overlay(painter, theme);
        }
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        for child in &mut self.children {
            child.widget.paint_overlay(painter, theme);
        }
        for overlay in &mut self.overlays {
            overlay.paint_overlay(painter, theme);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        // Forget a capture its holder gave up since the last event.
        self.captured = self.capturing();
        // Reconcile the focus visual *before* dispatching, so widgets that gate
        // their handlers on `self.focused` (the iconbox's Enter activation, the
        // list's keyboard nav) stop firing the moment a menu / overlay takes
        // over the keyboard — even if the windowing layer happens to leak the
        // same key event back to them after the overlay handled it.
        self.sync_focus_suspend();
        // Modal capture: any overlay that's actively capturing swallows
        // every event before normal dispatch can see it. Returns must
        // happen before any borrow of self.children is taken.
        if let Some(idx) = self.active_overlay() {
            self.overlays[idx].event(event, ctx);
            return;
        }

        if !event.is_keyboard() && event.position().is_none() && self.captured.is_none() {
            for child in &mut self.children {
                child.widget.event(event, ctx);
            }
            return;
        }

        // A focused child that's itself capturing the pointer — an open
        // `Dropdown`, or a `Container` whose open dropdown it forwards — owns
        // the keyboard while it's up. Skip the accelerator pass (so a sibling
        // default button's Enter can't pre-empt it) and Tab cycling; the
        // focused dispatch below still delivers the key.
        let focused_capturing = self
            .focused
            .and_then(|i| self.children.get(i))
            .is_some_and(|c| c.widget.captures_pointer());

        if event.is_keyboard() && !focused_capturing {
            let mut accelerator_blocking = false;
            // See `Container::event`: capture a `FocusLabel`'s focus-next request
            // here and act on it after the borrow on children is released.
            let mut focus_next_from: Option<usize> = None;
            let mut focus_entered_at: Option<usize> = None;
            let offer = super::offers_accelerators(event) && !self.focused_takes(event);
            for (idx, child) in self.children.iter_mut().enumerate() {
                if offer && child.widget.accepts_accelerators() && Some(idx) != self.focused {
                    child.widget.event(event, ctx);
                    if ctx.focus_next_requested {
                        ctx.focus_next_requested = false;
                        focus_next_from = Some(idx);
                        break;
                    }
                    if ctx.focus_entered {
                        focus_entered_at = Some(idx);
                        break;
                    }
                    if ctx.is_consumed() {
                        return;
                    }
                    if child.widget.captures_pointer() {
                        accelerator_blocking = true;
                    }
                }
            }
            if let Some(target) = focus_entered_at {
                // A widget deep inside that child took the focus — a
                // mnemonic's field: the child it was in loses it, and shows
                // that.
                if self.focused != Some(target) {
                    if let Some(old) = self.focused {
                        let old = &mut self.children[old].widget;
                        old.set_focused(false);
                        ctx.request_paint_rect(old.paint_bounds());
                    }
                    self.focused = Some(target);
                }
                return;
            }
            if let Some(from) = focus_next_from {
                if let Some(target) = self.next_focusable_after(from) {
                    self.change_focus(Some(target), ctx);
                    ctx.focus_entered = true;
                }
                return;
            }
            if accelerator_blocking {
                return;
            }

            // Tab / Shift+Tab cycle focus between sibling focusable
            // children before the event reaches the focused widget. The
            // matching `Char('\t')` is swallowed so a single Tab press
            // doesn't move focus twice; when this column has fewer than
            // two focusable children we let both events fall through so
            // a sole `TextEditor` can still receive `'\t'`.
            match tab_action(event) {
                Some(TabAction::Cycle(dir))
                    if focus::tab(&mut self.children, &mut self.focused, dir, ctx) =>
                {
                    return;
                }
                Some(TabAction::Swallow) if focus::count(&self.children) >= 2 => return,
                _ => {}
            }
        }

        if matches!(event, Event::PointerMove { .. }) {
            // A child the pointer moved off hears so, as the window tells
            // the whole tree when the pointer leaves it.
            let over = self.choose_target(event);
            if over != self.hovered {
                if let Some(child) = self.hovered.and_then(|i| self.children.get_mut(i)) {
                    child.widget.event(&Event::PointerLeave, ctx);
                }
                self.hovered = over;
            }
        }

        let Some(idx) = self.choose_target(event) else {
            return;
        };

        let captured_was_set = self.captured == Some(idx);
        {
            let child = &mut self.children[idx];
            child.widget.event(event, ctx);

            if !event.is_keyboard() {
                if child.widget.captures_pointer() {
                    self.captured = Some(idx);
                } else if captured_was_set {
                    self.captured = None;
                }
            }
        }

        // A focused child may itself ask to advance focus; move to its successor.
        if ctx.focus_next_requested {
            ctx.focus_next_requested = false;
            if let Some(target) = self.next_focusable_after(idx) {
                self.change_focus(Some(target), ctx);
            }
        }

        if ctx.focus_requested {
            ctx.focus_requested = false;
            if self.focused == Some(idx) {
                self.children[idx].widget.set_focused(true);
            } else {
                self.change_focus(Some(idx), ctx);
            }
        }
        // A widget further down took the focus: this child is the way to it.
        focus::follow(&mut self.children, &mut self.focused, idx, ctx);
        if ctx.focus_released {
            ctx.focus_released = false;
            if self.focused == Some(idx) {
                self.change_focus(None, ctx);
            }
        }
    }

    /// Holding the pointer: a press began a capture here, an overlay is up,
    /// or the focused child holds it — a popup opened from the keyboard,
    /// which no press noted down.
    fn captures_pointer(&self) -> bool {
        self.capturing().is_some() || self.active_overlay().is_some() || self.focused_captures()
    }

    fn accepts_accelerators(&self) -> bool {
        self.children
            .iter()
            .any(|c| c.widget.accepts_accelerators())
    }

    fn edit(&mut self, command: crate::event::EditCommand, ctx: &mut EventCtx) -> bool {
        let Some(i) = self.focused else { return false };
        self.children
            .get_mut(i)
            .is_some_and(|c| c.widget.edit(command, ctx))
    }

    fn edit_commands(&self) -> crate::event::EditCommands {
        self.focused
            .and_then(|i| self.children.get(i))
            .map_or(crate::event::EditCommands::NONE, |c| {
                c.widget.edit_commands()
            })
    }

    fn takes_key(&self, key: crate::event::Key, modifiers: crate::event::Modifiers) -> bool {
        self.focused
            .and_then(|i| self.children.get(i))
            .is_some_and(|c| c.widget.takes_key(key, modifiers))
    }

    fn focusable(&self) -> bool {
        self.children.iter().any(|c| c.widget.focusable())
            || self.overlays.iter().any(|o| o.focusable())
    }

    /// Pass a focus change from the parent on to the child holding the focus
    /// here. A leaf would show or hide its caret; a `Column` nested in another
    /// container — the content beneath an [`App`](crate::App)'s menu bar —
    /// has its focused widget do so instead, so that one reads as unfocused
    /// while a menu of the parent's owns the keyboard. Focus this column has
    /// suspended itself, for a menu or dialog of its own, stays suspended.
    fn set_focused(&mut self, focused: bool) {
        let suspended = self.focus_suspended;
        if let Some(idx) = self.focused
            && let Some(child) = self.children.get_mut(idx)
        {
            child.widget.set_focused(focused && !suspended);
        }
    }

    fn focus_first(&mut self) -> bool {
        focus::enter(&mut self.children, &mut self.focused, 1)
    }

    fn focus_last(&mut self) -> bool {
        focus::enter(&mut self.children, &mut self.focused, -1)
    }

    fn focus_next(&mut self, dir: i32, ctx: &mut EventCtx) -> bool {
        focus::step(&mut self.children, &mut self.focused, dir, ctx)
    }

    fn focus_count(&self) -> usize {
        focus::count(&self.children)
    }

    fn popup_request(&self) -> Option<PopupRequest> {
        for overlay in &self.overlays {
            if let Some(req) = overlay.popup_request() {
                return Some(req);
            }
        }
        for child in &self.children {
            if let Some(req) = child.widget.popup_request() {
                return Some(req);
            }
        }
        None
    }

    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        // Overlays first (a modal dialog sits over the page), then the page
        // children — so a dropdown opened inside a modal nests after it.
        for overlay in &self.overlays {
            overlay.collect_popups(out);
        }
        for child in &self.children {
            child.widget.collect_popups(out);
        }
    }

    fn wants_ticks(&self) -> bool {
        self.children.iter().any(|c| c.widget.wants_ticks())
            || self.overlays.iter().any(|o| o.wants_ticks())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Key, Modifiers, MouseButton, NamedKey};
    use crate::geometry::Point;
    use crate::painter::Painter;
    use crate::theme::Theme;
    use crate::widgets::{Menu, MenuBar, MenuItem};
    use std::cell::Cell;
    use std::rc::Rc;

    /// A focusable leaf that records whether it ever received a pointer-down
    /// and tracks its current focus state.
    struct Sensor {
        rect: Rect,
        hit: Rc<Cell<bool>>,
        focused: Rc<Cell<bool>>,
    }

    impl Widget for Sensor {
        fn bounds(&self) -> Rect {
            self.rect
        }
        fn layout(&mut self, bounds: Rect) {
            self.rect = bounds;
        }
        fn paint(&mut self, _: &mut Painter, _: &Theme) {}
        fn event(&mut self, event: &Event, _: &mut EventCtx) {
            if let Event::PointerDown { .. } = event {
                self.hit.set(true);
            }
        }
        fn focusable(&self) -> bool {
            true
        }
        fn set_focused(&mut self, focused: bool) {
            self.focused.set(focused);
        }
    }

    /// A `Column` of a one-menu bar above a [`Sensor`] fill child, plus the
    /// cells the sensor reports through. Laid out and focused (focus lands on
    /// the sensor — the bar isn't focusable).
    fn menu_over_sensor() -> (Column, Rc<Cell<bool>>, Rc<Cell<bool>>) {
        let hit = Rc::new(Cell::new(false));
        let focused = Rc::new(Cell::new(false));
        let bar = MenuBar::new(Rect::new(0, 0, 200, 20))
            .add_menu(Menu::new("&File", vec![MenuItem::action("&New", |_| {})]));
        let sensor = Sensor {
            rect: Rect::new(0, 0, 0, 0),
            hit: hit.clone(),
            focused: focused.clone(),
        };
        let mut col = Column::new().add_fixed(bar, 20).add_fill(sensor);
        col.layout(Rect::new(0, 0, 200, 200));
        col.focus_first();
        (col, hit, focused)
    }

    fn open_file_menu(col: &mut Column) {
        // Alt+F. No mouse ever touches the bar, so the old code never marked it
        // as capturing the pointer.
        let alt = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let mut ctx = EventCtx::new();
        col.event(
            &Event::KeyDown {
                key: Key::Char('f'),
                modifiers: alt,
            },
            &mut ctx,
        );
    }

    fn press(col: &mut Column, x: i32, y: i32) {
        let mut ctx = EventCtx::new();
        col.event(
            &Event::PointerDown {
                pos: Point::new(x, y),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
        );
    }

    /// A stand-in for a widget with a popup: a press opens it and keeps the
    /// pointer for as long as it is up, and Escape closes it.
    struct Popup {
        rect: Rect,
        open: bool,
    }

    impl Widget for Popup {
        fn bounds(&self) -> Rect {
            self.rect
        }
        fn layout(&mut self, bounds: Rect) {
            self.rect = bounds;
        }
        fn paint(&mut self, _: &mut Painter, _: &Theme) {}
        fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
            match event {
                Event::PointerDown { .. } => {
                    self.open = true;
                    ctx.request_focus();
                }
                Event::KeyDown {
                    key: Key::Named(NamedKey::Escape),
                    ..
                } => self.open = false,
                _ => {}
            }
        }
        fn captures_pointer(&self) -> bool {
            self.open
        }
        fn focusable(&self) -> bool {
            true
        }
    }

    /// While a focused child's popup is up the menu bar's accelerators wait,
    /// and they must be back the moment it closes — also when a key closed it,
    /// with the popup's owner nested in a row inside the column.
    #[test]
    fn accelerators_return_when_a_key_closes_a_nested_popup() {
        let fired = Rc::new(Cell::new(0));
        let bar = MenuBar::new(Rect::new(0, 0, 200, 20)).add_menu(Menu::new(
            "&View",
            vec![
                MenuItem::action("&Refresh", {
                    let fired = fired.clone();
                    move |_| fired.set(fired.get() + 1)
                })
                .with_accel(crate::accel::Accel::new(NamedKey::F5)),
            ],
        ));
        let popup = Popup {
            rect: Rect::new(0, 0, 0, 0),
            open: false,
        };
        let row = crate::widgets::Row::new().add_fill(popup);
        let mut col = Column::new().add_fixed(bar, 20).add_fill(row);
        col.layout(Rect::new(0, 0, 200, 200));
        col.focus_first();

        let key = |col: &mut Column, key: NamedKey| {
            let mut ctx = EventCtx::new();
            col.event(
                &Event::KeyDown {
                    key: Key::Named(key),
                    modifiers: Modifiers::default(),
                },
                &mut ctx,
            );
        };
        key(&mut col, NamedKey::F5);
        assert_eq!(fired.get(), 1);

        press(&mut col, 40, 100);
        assert!(col.captures_pointer());
        key(&mut col, NamedKey::F5);
        assert_eq!(fired.get(), 1, "the open popup owns the keyboard");

        key(&mut col, NamedKey::Escape);
        assert!(!col.captures_pointer());
        key(&mut col, NamedKey::F5);
        assert_eq!(fired.get(), 2, "closed, it gives the keyboard back");
    }

    #[test]
    fn keyboard_opened_menu_owns_the_pointer() {
        let (mut col, hit, _focused) = menu_over_sensor();
        open_file_menu(&mut col);
        // A press in the sensor's area — below the bar, where the open menu's
        // popup is drawn on top — must be owned by the menu, not leak through to
        // the widget behind the popup.
        press(&mut col, 40, 100);
        assert!(
            !hit.get(),
            "an open menu must swallow clicks over the popup, not pass them to the widget underneath"
        );
    }

    #[test]
    fn closed_menu_lets_clicks_reach_the_widget_below() {
        // The same setup, but without opening the menu: a press must reach the
        // widget under the cursor as usual.
        let (mut col, hit, _focused) = menu_over_sensor();
        press(&mut col, 40, 100);
        assert!(hit.get(), "with no menu open, the click reaches the sensor");
    }

    #[test]
    fn open_menu_suspends_content_focus_then_restores_it() {
        let (mut col, _hit, focused) = menu_over_sensor();
        assert!(focused.get(), "the sensor starts focused");

        // Opening the menu (reconciled at paint time) suspends the content's
        // focus visual so focus reads as belonging to the menu.
        open_file_menu(&mut col);
        let backend = crate::mock::MockBackend::new(200, 200);
        backend.render(&mut col);
        assert!(
            !focused.get(),
            "content focus is suspended while the menu is open"
        );

        // Closing the menu (Escape) hands the same focus straight back.
        let mut ctx = EventCtx::new();
        col.event(
            &Event::KeyDown {
                key: Key::Named(NamedKey::Escape),
                modifiers: Modifiers::default(),
            },
            &mut ctx,
        );
        backend.render(&mut col);
        assert!(focused.get(), "focus is restored once the menu closes");
    }
}
