use crate::event::{Event, EventCtx};
use crate::geometry::{Color, Rect, Size};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::{PopupRequest, Widget};
use crate::widgets::flex::{self, Align, Child, SizeMode};
use crate::widgets::{TabAction, focus, tab_action};

/// Horizontal layout container — the sibling of [`Column`](crate::widgets::Column).
///
/// Each child is given a vertical-full-height slice of the row's bounds:
/// either a *fixed* width it asked for, or it shares the space left after
/// every fixed child has been laid out (a *fill* child). `Row` propagates
/// `layout` to its children whenever its own bounds change, and handles
/// pointer capture, keyboard focus, accelerator routing and Tab cycling
/// exactly like `Column`.
///
/// Unlike `Column`, `Row` has no overlay layer: floating chrome (modal
/// dialogs, menus) belongs to the top-level container, so nesting a `Row`
/// inside a `Column` keeps a single overlay owner.
pub struct Row {
    bounds: Rect,
    background: Option<Color>,
    children: Vec<Child>,
    redraw: Redraw,
    captured: Option<usize>,
    /// The child the pointer was last over, which is told when it leaves.
    hovered: Option<usize>,
    focused: Option<usize>,
    /// Logical pixels between neighbouring children.
    spacing: i32,
    /// Logical pixels between the row's edges and its children.
    padding: i32,
    align: Align,
    /// Laid out at least once; until then the row's bounds are its natural
    /// size, at the origin.
    laid_out: bool,
}

impl Row {
    pub fn new() -> Self {
        Self {
            bounds: Rect::new(0, 0, 0, 0),
            background: None,
            children: Vec::new(),
            redraw: Redraw::new(),
            captured: None,
            hovered: None,
            focused: None,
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

    /// Leave `padding` logical pixels between the row's edges and its
    /// children, all round.
    pub fn with_padding(mut self, padding: i32) -> Self {
        self.padding = padding;
        self.refresh_natural();
        self
    }

    /// Put each child up and down the row as `align` says: stretched to the
    /// row's height (the default), or as tall as it was built, at the top, in
    /// the middle or at the bottom.
    pub fn with_align(mut self, align: Align) -> Self {
        self.align = align;
        self
    }

    /// Add a child as wide as it was built — its bounds' width — or as it
    /// [fits](Widget::fit) what it shows. With an [`Align`] other than
    /// `Stretch` it keeps its height too.
    // `add` is an intentional builder-style method name, not an arithmetic op.
    #[allow(clippy::should_implement_trait)]
    pub fn add(mut self, widget: impl Widget + 'static) -> Self {
        self.push(widget);
        self
    }

    pub fn push(&mut self, widget: impl Widget + 'static) {
        self.push_boxed(Box::new(widget));
    }

    pub(crate) fn push_boxed(&mut self, widget: Box<dyn Widget>) {
        // Laid out again, every child may move.
        self.redraw.request();
        self.children.push(Child::new(widget, SizeMode::Natural));
        self.refresh_natural();
    }

    /// The size that fits every child at its own size: until the row is laid
    /// out, its bounds, so a row nests in another row or column at that size.
    fn refresh_natural(&mut self) {
        if !self.laid_out {
            let w = flex::natural_length(&self.children, |s| s.w, self.spacing, self.padding);
            let h = flex::natural_breadth(&self.children, |s| s.h, self.padding);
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

    /// Fill the row with `background` behind its children, or with nothing,
    /// repainting it.
    pub fn set_background(&mut self, background: Option<Color>) {
        if background != self.background {
            self.background = background;
            self.redraw.request();
        }
    }

    /// Add a child with a *fixed* logical-pixel width. Height is always the
    /// full row height.
    pub fn add_fixed(mut self, widget: impl Widget + 'static, width: i32) -> Self {
        self.push_fixed(widget, width);
        self
    }

    pub fn push_fixed(&mut self, widget: impl Widget + 'static, width: i32) {
        // Laid out again, every child may move.
        self.redraw.request();
        self.children
            .push(Child::new(Box::new(widget), SizeMode::Fixed(width)));
        self.refresh_natural();
    }

    /// Add a child that fills the leftover width. Multiple fill children split
    /// the remaining space equally.
    pub fn add_fill(mut self, widget: impl Widget + 'static) -> Self {
        self.push_fill(widget);
        self
    }

    pub fn push_fill(&mut self, widget: impl Widget + 'static) {
        // Laid out again, every child may move.
        self.redraw.request();
        self.children
            .push(Child::new(Box::new(widget), SizeMode::Fill));
        self.refresh_natural();
    }

    /// Direct keyboard focus to a specific child by index. See
    /// [`Column::focus_child`](crate::widgets::Column::focus_child).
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

    /// The child holding the pointer, if it still holds it. A capture begins
    /// with a press but need not end with a pointer event: Escape closes the
    /// popup a child kept the pointer for. Nothing tells the container, so it
    /// asks the child rather than trust what it noted down.
    fn capturing(&self) -> Option<usize> {
        self.captured
            .filter(|&idx| self.children[idx].widget.captures_pointer())
    }

    fn choose_target(&self, event: &Event) -> Option<usize> {
        if event.is_keyboard() {
            return self.focused;
        }
        if let Some(idx) = self.captured {
            return Some(idx);
        }
        let pos = event.position()?;
        (0..self.children.len()).rev().find(|&i| {
            let child = &self.children[i].widget;
            child.is_visible() && child.bounds().contains(pos)
        })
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

impl Default for Row {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Row {
    fn natural_size(&self) -> Option<Size> {
        let w = flex::natural_length(&self.children, |s| s.w, self.spacing, self.padding);
        let h = flex::natural_breadth(&self.children, |s| s.h, self.padding);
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
            |s| s.w,
            inner.x,
            inner.w,
            self.spacing,
            |child, x, w| {
                let (y, h) = flex::across(align, inner.y, inner.h, child.natural.h);
                child.widget.layout(Rect::new(x, y, w, h));
            },
        );
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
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
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        for child in &mut self.children {
            child.widget.paint_overlay(painter, theme);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        // Forget a capture its holder gave up since the last event.
        self.captured = self.capturing();
        if !event.is_keyboard() && event.position().is_none() && self.captured.is_none() {
            for child in &mut self.children {
                child.widget.event(event, ctx);
            }
            return;
        }

        if event.is_keyboard() {
            let mut accelerator_blocking = false;
            // See `Container::event`: capture a `FocusLabel`'s focus-next request
            // and act on it after the children borrow is released.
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

    /// Holding the pointer: a press began a capture here, or the focused
    /// child holds it — a popup opened from the keyboard, which no press
    /// noted down.
    fn captures_pointer(&self) -> bool {
        self.capturing().is_some()
            || self
                .focused
                .and_then(|i| self.children.get(i))
                .is_some_and(|c| c.widget.captures_pointer())
    }

    fn focusable(&self) -> bool {
        self.children.iter().any(|c| c.widget.focusable())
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
            if let Some(req) = child.widget.popup_request() {
                return Some(req);
            }
        }
        None
    }

    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        for child in &self.children {
            child.widget.collect_popups(out);
        }
    }

    fn wants_ticks(&self) -> bool {
        self.children.iter().any(|c| c.widget.wants_ticks())
    }
}
