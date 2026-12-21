use crate::event::{Event, EventCtx};
use crate::geometry::{Color, Point, Rect, Size};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::{PopupRequest, Widget};
use crate::widgets::{TabAction, focus, tab_action};

/// A flat collection of widgets at absolute positions inside a fixed-size area.
///
/// The container suits fixed-size layouts that shouldn't reflow, such as
/// dialogs and about boxes; for children that flex with the window, use a
/// [`Column`](crate::Column) or [`Row`](crate::Row). It is responsible for
/// three runtime concerns:
///
/// * **hit testing**: pointer events are routed to the top-most child whose
///   bounds contain the cursor;
/// * **pointer capture**: a child that returns `captures_pointer() == true`
///   keeps receiving pointer events until it stops capturing — used by
///   buttons and menus to keep events flowing while a press is in progress;
/// * **keyboard focus**: clicking a focusable child makes it the keyboard
///   target. Keyboard events are routed to the focused child only.
///
/// An overlay paint pass runs after every child has rendered, so widgets like
/// menus can draw popups on top of their siblings.
///
/// Children are added at positions relative to the container's own top-left.
/// [`layout`](Widget::layout) shifts them all by the origin it is given, so a
/// `Container` can be placed anywhere — including as the content of a
/// [`Modal`](crate::widgets::Modal), which centers it at a non-zero origin.
/// Laid out at `(0, 0)` (the common app-root case) the shift is zero, so this
/// is backward compatible with containers used directly as a window root.
pub struct Container {
    size: Size,
    background: Option<Color>,
    border: Option<Color>,
    children: Vec<Box<dyn Widget>>,
    captured: Option<usize>,
    focused: Option<usize>,
    /// Top-left the children are currently positioned against. Children are
    /// authored relative to `(0, 0)`; each `layout` translates them by the
    /// delta to the new origin and records it here.
    origin: Point,
    redraw: Redraw,
}

impl Container {
    pub fn new(width: i32, height: i32) -> Self {
        Self {
            size: Size::new(width, height),
            // Transparent by default: the runtime already fills the window
            // with `theme.background`, so an opaque white here would just
            // repaint it. Set one explicitly (`with_background`) only when the
            // interior should differ from whatever sits behind the container —
            // e.g. a gray card, or to mask the window's background pattern.
            background: None,
            border: None,
            children: Vec::new(),
            captured: None,
            focused: None,
            origin: Point::new(0, 0),
            redraw: Redraw::new(),
        }
    }

    pub fn with_background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    pub fn with_border(mut self, color: Color) -> Self {
        self.border = Some(color);
        self
    }

    // `add` is an intentional builder-style method name, not an arithmetic op.
    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, widget: impl Widget + 'static) -> Self {
        self.push(widget);
        self
    }

    /// Add `widget`, repainting where it shows.
    pub fn push(&mut self, widget: impl Widget + 'static) {
        self.push_boxed(Box::new(widget));
    }

    pub(crate) fn push_boxed(&mut self, widget: Box<dyn Widget>) {
        self.redraw.request_rect(widget.paint_bounds());
        self.children.push(widget);
    }

    /// How big the container is.
    pub fn size(&self) -> Size {
        self.size
    }

    /// Make the container `size` big, repainting where it was and where it
    /// is.
    pub fn set_size(&mut self, size: Size) {
        if size != self.size {
            self.size = size;
            self.redraw.request_moved();
        }
    }

    pub fn background(&self) -> Option<Color> {
        self.background
    }

    /// Fill the container with `background` behind its children, or with
    /// nothing, repainting it.
    pub fn set_background(&mut self, background: Option<Color>) {
        if background != self.background {
            self.background = background;
            self.redraw.request();
        }
    }

    pub fn border(&self) -> Option<Color> {
        self.border
    }

    /// Frame the container in `border`, or in nothing, repainting it.
    pub fn set_border(&mut self, border: Option<Color>) {
        if border != self.border {
            self.border = border;
            self.redraw.request();
        }
    }

    /// Index of the currently-focused child, or `None` if nothing has been
    /// focused yet. Exposed mainly so tests can verify focus cycling.
    pub fn focused_index(&self) -> Option<usize> {
        self.focused
    }

    /// Direct keyboard focus to a specific child by index (its position in add
    /// order), delegating into it via `focus_first` so wrapper widgets pick the
    /// right nested leaf. Returns `true` if the index named a focusable child.
    /// Use it to choose a non-default initial focus target — e.g. a confirm
    /// box opening with its Cancel button focused rather than the first one.
    pub fn focus_child(&mut self, index: usize) -> bool {
        if self.children.get(index).map(|c| c.focusable()) != Some(true) {
            return false;
        }
        if let Some(old) = self.focused
            && old != index
            && let Some(c) = self.children.get_mut(old)
        {
            c.set_focused(false);
            self.redraw.request_rect(c.paint_bounds());
        }
        let focused = self.children[index].focus_first();
        if focused {
            self.focused = Some(index);
            self.redraw
                .request_rect(self.children[index].paint_bounds());
        }
        focused
    }

    /// The child holding the pointer, if it still holds it. A capture begins
    /// with a press but need not end with a pointer event: Escape closes the
    /// popup a child kept the pointer for. Nothing tells the container, so it
    /// asks the child rather than trust what it noted down.
    ///
    /// Nor need a capture begin with a press: the focused child may open a
    /// popup from the keyboard (a `Dropdown` dropped open with Space). The
    /// popup reaches past the child's bounds, so hit testing would hand a
    /// click on it to whatever sits underneath.
    fn capturing(&self) -> Option<usize> {
        let holds = |idx: &usize| self.children[*idx].captures_pointer();
        self.captured.filter(holds).or(self.focused.filter(holds))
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
            .position(|c| c.accepts_accelerators() && c.captures_pointer())
        {
            return Some(idx);
        }
        let pos = event.position()?;
        (0..self.children.len())
            .rev()
            .find(|&i| self.children[i].bounds().contains(pos))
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
                c.set_focused(false);
                c.focus_first();
                ctx.request_paint_rect(c.paint_bounds());
            }
            return;
        }
        // Only the widget losing the focus and the one taking it change, so
        // only they are repainted — however they show it, whether or not they
        // can ask for a repaint of their own.
        if let Some(old) = self.focused
            && let Some(child) = self.children.get_mut(old)
        {
            child.set_focused(false);
            ctx.request_paint_rect(child.paint_bounds());
        }
        if let Some(new) = new_focus
            && let Some(child) = self.children.get_mut(new)
        {
            // Use `focus_first` so wrapper widgets that delegate focus to a
            // nested target get a chance to set up the right leaf, rather
            // than just marking themselves focused.
            child.focus_first();
            ctx.request_paint_rect(child.paint_bounds());
        }
        self.focused = new_focus;
    }

    /// Index of the first focusable child after `from`, or `None` if there is
    /// none (e.g. a buddy label that's the last child). Used to resolve a
    /// [`FocusLabel`]'s focus-next request, with `from` the index of the label
    /// that asked.
    fn next_focusable_after(&self, from: usize) -> Option<usize> {
        (from + 1..self.children.len()).find(|&i| self.children[i].focusable())
    }
}

impl Widget for Container {
    fn focus_rect(&self) -> Option<Rect> {
        focus::rect(&self.children, self.focused)
    }

    fn bounds(&self) -> Rect {
        Rect::new(self.origin.x, self.origin.y, self.size.w, self.size.h)
    }

    fn layout(&mut self, bounds: Rect) {
        // Shift every child by the delta from where they currently sit to the
        // container's new origin. Authored at `(0, 0)` and first laid out at a
        // non-zero origin, this moves them into place; laid out at `(0, 0)`
        // (a window root) the delta is zero and nothing moves.
        let dx = bounds.x - self.origin.x;
        let dy = bounds.y - self.origin.y;
        if dx != 0 || dy != 0 {
            self.redraw.request_moved();
            for child in &mut self.children {
                let b = child.bounds();
                child.layout(Rect::new(b.x + dx, b.y + dy, b.w, b.h));
            }
        }
        self.origin = Point::new(bounds.x, bounds.y);
    }

    /// A container with an explicit background fills its whole bounds before
    /// its children draw, so a window rooted in one needs no backdrop under it.
    fn paints_own_background(&self) -> bool {
        self.background.is_some()
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        if let Some(bg) = self.background {
            painter.fill_rect(self.bounds(), bg);
        }
        for child in &mut self.children {
            if painter.should_paint(child.as_ref()) {
                child.paint(painter, theme);
            }
        }
        if let Some(border) = self.border {
            painter.stroke_rect(self.bounds(), border);
        }
        // Overlay pass: floating UI (menus, tooltips) on top of every sibling.
        for child in &mut self.children {
            child.paint_overlay(painter, theme);
        }
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        for child in &mut self.children {
            child.paint_overlay(painter, theme);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        // Forget a capture its holder gave up since the last event.
        self.captured = self.capturing();
        // Non-positional, non-keyboard events with no current capture
        // (e.g. PointerLeave on its own): broadcast to all children.
        if !event.is_keyboard() && event.position().is_none() && self.captured.is_none() {
            for child in &mut self.children {
                child.event(event, ctx);
            }
            return;
        }

        // A focused child that's itself capturing the pointer — an open
        // `Dropdown`, for instance — owns the keyboard while it's up. Skip the
        // accelerator pass (so a sibling default button's Enter can't pre-empt
        // it) and Tab cycling; the focused dispatch below still delivers the
        // key. This mirrors the menu case (handled via `accelerator_blocking`
        // below), but for a popup that *holds focus* rather than floating
        // beside it.
        let focused_capturing = self
            .focused
            .and_then(|i| self.children.get(i))
            .is_some_and(|c| c.captures_pointer());

        // Keyboard events first go to every accelerator-accepting child
        // (e.g. a MenuBar listening for Alt+letter). If any of those is
        // *actively capturing* — typically a menubar with an open menu —
        // the focused widget below is locked out: the menu owns the user's
        // attention until it closes. This is what stops keystrokes from
        // leaking into an editor while a menu is up.
        if event.is_keyboard() && !focused_capturing {
            let mut accelerator_blocking = false;
            // Index of an accelerator child (e.g. a `FocusLabel`) that asked to
            // move focus to its successor. Captured here and acted on after the
            // loop, so the `iter_mut` borrow is released before we re-borrow
            // children to change focus.
            let mut focus_next_from: Option<usize> = None;
            // A child that took the focus somewhere inside it: a mnemonic in a
            // row or column of its own.
            let mut focus_entered_at: Option<usize> = None;
            let offer = super::offers_accelerators(event) && !self.focused_takes(event);
            for (idx, child) in self.children.iter_mut().enumerate() {
                if offer && child.accepts_accelerators() && Some(idx) != self.focused {
                    child.event(event, ctx);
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
                    if child.captures_pointer() {
                        accelerator_blocking = true;
                    }
                }
            }
            if let Some(target) = focus_entered_at {
                if self.focused != Some(target) {
                    if let Some(old) = self.focused {
                        let old = &mut self.children[old];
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
            // children before the event reaches whoever currently holds
            // focus. The runtime fires both `KeyDown(Tab)` and the
            // matching `Char('\t')` for a single press, so we cycle on
            // the KeyDown and swallow the paired Char so it doesn't
            // double-step focus or leak into the new widget. When this
            // container has fewer than two focusable children it lets
            // both events fall through — a lone `TextEditor` can then
            // still receive `'\t'` and insert it as indentation.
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

        let Some(idx) = self.choose_target(event) else {
            return;
        };

        let captured_was_set = self.captured == Some(idx);
        {
            let child = &mut self.children[idx];
            child.event(event, ctx);

            if !event.is_keyboard() {
                if child.captures_pointer() {
                    self.captured = Some(idx);
                } else if captured_was_set {
                    self.captured = None;
                }
            }
        }

        // A focused child can also ask to advance focus (e.g. a custom
        // mnemonic widget that holds focus). Move to its successor.
        if ctx.focus_next_requested {
            ctx.focus_next_requested = false;
            if let Some(target) = self.next_focusable_after(idx) {
                self.change_focus(Some(target), ctx);
                ctx.focus_entered = true;
            }
        }

        // Apply focus changes after dispatch so we can mutably borrow
        // a different child to notify it of focus-out.
        if ctx.focus_requested {
            ctx.focus_requested = false;
            if self.focused == Some(idx) {
                self.children[idx].set_focused(true);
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

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        for child in &mut self.children {
            f(child.as_mut());
        }
    }

    /// Holding the pointer: a press began a capture here, or the focused
    /// child holds it — a popup opened from the keyboard, which no press
    /// noted down.
    fn captures_pointer(&self) -> bool {
        self.capturing().is_some()
            || self
                .focused
                .and_then(|i| self.children.get(i))
                .is_some_and(|c| c.captures_pointer())
    }

    fn accepts_accelerators(&self) -> bool {
        self.children.iter().any(|c| c.accepts_accelerators())
    }

    fn edit(&mut self, command: crate::event::EditCommand, ctx: &mut EventCtx) -> bool {
        let Some(i) = self.focused else { return false };
        self.children
            .get_mut(i)
            .is_some_and(|c| c.edit(command, ctx))
    }

    fn edit_commands(&self) -> crate::event::EditCommands {
        self.focused
            .and_then(|i| self.children.get(i))
            .map_or(crate::event::EditCommands::NONE, |c| c.edit_commands())
    }

    fn takes_key(&self, key: crate::event::Key, modifiers: crate::event::Modifiers) -> bool {
        self.focused
            .and_then(|i| self.children.get(i))
            .is_some_and(|c| c.takes_key(key, modifiers))
    }

    fn focusable(&self) -> bool {
        self.children.iter().any(|c| c.focusable())
    }

    fn set_focused(&mut self, focused: bool) {
        focus::set_focused(&mut self.children, self.focused, focused);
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
        for child in &self.children {
            if let Some(req) = child.popup_request() {
                return Some(req);
            }
        }
        None
    }

    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        for child in &self.children {
            child.collect_popups(out);
        }
    }

    fn wants_ticks(&self) -> bool {
        self.children.iter().any(|c| c.wants_ticks())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Key, Modifiers, MouseButton};
    use crate::geometry::Point;
    use crate::widgets::FocusLabel;
    use std::cell::Cell;
    use std::rc::Rc;

    /// A focusable leaf that records its laid-out rect and whether a pointer
    /// press reached it, and asks for focus when pressed.
    struct Probe {
        rect: Rect,
        hit: Rc<Cell<bool>>,
    }

    impl Widget for Probe {
        fn bounds(&self) -> Rect {
            self.rect
        }
        fn layout(&mut self, bounds: Rect) {
            self.rect = bounds;
        }
        fn paint(&mut self, _: &mut Painter, _: &Theme) {}
        fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
            if let Event::PointerDown { .. } = event {
                self.hit.set(true);
                ctx.request_focus();
            }
        }
        fn focusable(&self) -> bool {
            true
        }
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
        fn paint(&mut self, _: &mut Painter, _: &Theme) {}
        fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
            match event {
                Event::PointerDown { .. } => {
                    self.open = true;
                    ctx.request_focus();
                }
                Event::KeyDown {
                    key: Key::Named(crate::event::NamedKey::Escape),
                    ..
                } => self.open = false,
                Event::KeyDown {
                    key: Key::Named(crate::event::NamedKey::Down),
                    ..
                } => self.open = true,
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

    /// A popup closed from the keyboard used to stay noted as the pointer's
    /// holder until the next pointer event, which it then swallowed — and a
    /// parent asking in the meantime was told the pointer was still taken.
    #[test]
    fn a_capture_ended_by_a_key_is_let_go() {
        let hit = Rc::new(Cell::new(false));
        let mut c = Container::new(200, 100)
            .add(Popup {
                rect: Rect::new(0, 0, 100, 100),
                open: false,
            })
            .add(Probe {
                rect: Rect::new(100, 0, 100, 100),
                hit: hit.clone(),
            });
        press(&mut c, 10, 10);
        assert!(c.captures_pointer(), "the open popup holds the pointer");

        let mut ctx = EventCtx::new();
        c.event(
            &Event::KeyDown {
                key: Key::Named(crate::event::NamedKey::Escape),
                modifiers: Modifiers::default(),
            },
            &mut ctx,
        );
        assert!(!c.captures_pointer(), "closed, it holds nothing");

        press(&mut c, 150, 10);
        assert!(hit.get(), "the next press goes where it lands");
    }

    /// A popup opened from the keyboard never saw a press, so nothing noted
    /// its holder: a click on it, which lands outside the widget's bounds,
    /// went to the sibling underneath instead.
    #[test]
    fn a_popup_opened_by_a_key_gets_the_clicks() {
        let hit = Rc::new(Cell::new(false));
        let mut c = Container::new(200, 100)
            .add(Popup {
                rect: Rect::new(0, 0, 100, 20),
                open: false,
            })
            .add(Probe {
                rect: Rect::new(0, 20, 100, 80),
                hit: hit.clone(),
            });
        assert!(c.focus_first());
        let mut ctx = EventCtx::new();
        c.event(
            &Event::KeyDown {
                key: Key::Named(crate::event::NamedKey::Down),
                modifiers: Modifiers::default(),
            },
            &mut ctx,
        );
        assert!(c.captures_pointer(), "the open popup holds the pointer");

        press(&mut c, 10, 40);
        assert!(!hit.get(), "the click on the popup reaches the popup");
    }

    fn press(c: &mut Container, x: i32, y: i32) {
        let mut ctx = EventCtx::new();
        c.event(
            &Event::PointerDown {
                pos: Point::new(x, y),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            &mut ctx,
        );
    }

    #[test]
    fn layout_shifts_children_to_the_container_origin() {
        let hit = Rc::new(Cell::new(false));
        let mut c = Container::new(100, 50).add(Probe {
            // Authored at a local (0,0)-relative position.
            rect: Rect::new(10, 8, 20, 12),
            hit: hit.clone(),
        });
        // Placed at a non-zero origin, as a Modal would center it.
        c.layout(Rect::new(200, 300, 100, 50));
        assert_eq!(c.bounds(), Rect::new(200, 300, 100, 50));

        // The child no longer answers at its authored position…
        press(&mut c, 15, 12);
        assert!(
            !hit.get(),
            "child must have moved off its authored position"
        );

        // …but does at the position shifted by the container's origin.
        press(&mut c, 215, 312);
        assert!(
            hit.get(),
            "child should be hit at its origin-shifted position"
        );
        assert_eq!(c.focused_index(), Some(0));
    }

    #[test]
    fn layout_at_origin_is_a_no_op() {
        let hit = Rc::new(Cell::new(false));
        let mut c = Container::new(100, 50).add(Probe {
            rect: Rect::new(10, 8, 20, 12),
            hit: hit.clone(),
        });
        // A window-root container laid out at (0,0): children stay put.
        c.layout(Rect::new(0, 0, 100, 50));
        press(&mut c, 15, 12);
        assert!(hit.get(), "at the origin the children must not move");
    }

    fn probe() -> Probe {
        Probe {
            rect: Rect::new(0, 0, 10, 10),
            hit: Rc::new(Cell::new(false)),
        }
    }

    /// Send Alt+`ch` as a keyboard accelerator.
    fn alt_key(c: &mut Container, ch: char) {
        let mut ctx = EventCtx::new();
        c.event(
            &Event::KeyDown {
                key: Key::Char(ch),
                modifiers: Modifiers {
                    alt: true,
                    ..Modifiers::default()
                },
            },
            &mut ctx,
        );
    }

    #[test]
    fn mnemonic_focuses_next_focusable_sibling() {
        let mut c = Container::new(100, 50)
            .add(FocusLabel::new(Rect::new(0, 0, 40, 16), "Last &name:"))
            .add(probe());
        assert_eq!(c.focused_index(), None);
        alt_key(&mut c, 'n');
        assert_eq!(
            c.focused_index(),
            Some(1),
            "Alt+N should focus the field after the label"
        );
    }

    #[test]
    fn unrelated_mnemonic_leaves_focus_untouched() {
        let mut c = Container::new(100, 50)
            .add(FocusLabel::new(Rect::new(0, 0, 40, 16), "&Name:"))
            .add(probe());
        alt_key(&mut c, 'x');
        assert_eq!(c.focused_index(), None, "Alt+X matches no label");
    }

    #[test]
    fn mnemonic_skips_non_focusable_widgets_to_the_next_field() {
        // A decorative widget sits between the label and the real field; focus
        // must skip it and land on the focusable one.
        let mut c = Container::new(100, 50)
            .add(FocusLabel::new(Rect::new(0, 0, 40, 16), "&Go:"))
            .add(FocusLabel::new(Rect::new(0, 0, 40, 16), "spacer")) // not focusable
            .add(probe());
        alt_key(&mut c, 'g');
        assert_eq!(
            c.focused_index(),
            Some(2),
            "focus advances past the non-focusable widget"
        );
    }

    #[test]
    fn buddy_label_with_no_following_field_is_harmless() {
        // A label whose mnemonic has no focusable widget after it must not
        // panic or focus anything.
        let mut c = Container::new(100, 50)
            .add(probe())
            .add(FocusLabel::new(Rect::new(0, 0, 40, 16), "&Tail:"));
        alt_key(&mut c, 't');
        assert_eq!(c.focused_index(), None);
    }
}
