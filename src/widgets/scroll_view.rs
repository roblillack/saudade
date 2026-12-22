//! A view onto a widget taller than the room it is given, scrolled up and
//! down.

use crate::event::{Event, EventCtx, Key, Modifiers};
use crate::geometry::{Rect, Size};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::{PopupRequest, Widget};
use crate::widgets::scrollbar::{SCROLLBAR_THICKNESS, ScrollBar};

/// What the wheel and the scroll bar's arrows move the view by, in logical
/// pixels.
const LINE: i32 = 16;

/// A view onto `child` as tall as it needs to be, scrolled up and down
/// within the room the view is given, with a scroll bar at its right: for a
/// long [`Form`](crate::Form) in a panel or an inspector, say.
///
/// The child is as wide as the view, and as tall as it needs to be — or as
/// the view, if that is taller. Only a child taller than the view has a
/// scroll bar beside it, which it is that much narrower for. The wheel
/// scrolls it — once a control under the pointer that scrolls by itself, a
/// list or a text editor, has scrolled as far as it goes — and so does
/// moving the keyboard focus to a control out of sight, which scrolls it
/// into view.
///
/// ```
/// # use saudade::*;
/// let mut form = Form::new().with_padding(8);
/// for i in 1..=30 {
///     form = form.row(format!("Field {i}:"), TextInput::fit(12));
/// }
/// let inspector = Column::new().add_fill(ScrollView::vertical(form));
/// # let _ = inspector;
/// ```
///
/// Until it is laid out, the view is as big as the child; a
/// [`Column`](crate::Column) usually gives it what is left
/// ([`add_fill`](crate::Column::add_fill)). A child that changes size — a
/// [`Rebuild`](crate::Rebuild) building another form — scrolls as far as its
/// new size takes it once the window is laid out again.
pub struct ScrollView {
    bounds: Rect,
    child: Box<dyn Widget>,
    /// The child's size as it was built: its height is what scrolls, unless
    /// the child [says](Widget::natural_size) otherwise.
    natural: Size,
    bar: ScrollBar,
    /// Whether the child is taller than the view, and has the scroll bar
    /// beside it.
    overflows: bool,
    /// Where the focus was inside the child after the last event, to scroll
    /// to it when it moves.
    focus: Option<Rect>,
    laid_out: bool,
    redraw: Redraw,
}

impl ScrollView {
    /// A view scrolling `child` up and down.
    pub fn vertical(child: impl Widget + 'static) -> Self {
        let b = child.bounds();
        let mut bar = ScrollBar::vertical(Rect::new(0, 0, 0, 0));
        bar.set_line_step(LINE);
        Self {
            bounds: Rect::new(0, 0, b.w, b.h),
            child: Box::new(child),
            natural: Size::new(b.w, b.h),
            bar,
            overflows: false,
            focus: None,
            laid_out: false,
            redraw: Redraw::polling(),
        }
    }

    /// How far the view is scrolled down, in logical pixels.
    pub fn offset(&self) -> i32 {
        self.bar.value()
    }

    /// Scroll the view `offset` logical pixels down from the top, as far as
    /// the child goes.
    pub fn set_offset(&mut self, offset: i32) {
        self.bar.set_value(offset);
        self.place_child();
    }

    /// Where the child shows: the view, less the scroll bar if it has one.
    fn viewport(&self) -> Rect {
        let bar = if self.overflows {
            SCROLLBAR_THICKNESS
        } else {
            0
        };
        Rect::new(
            self.bounds.x,
            self.bounds.y,
            (self.bounds.w - bar).max(0),
            self.bounds.h,
        )
    }

    /// How tall the child would be.
    fn content_height(&self) -> i32 {
        self.child.natural_size().map_or(self.natural.h, |s| s.h)
    }

    /// Lay the child out where the scroll bar has scrolled it to.
    fn place_child(&mut self) {
        if !self.laid_out {
            return;
        }
        let view = self.viewport();
        let height = self.content_height().max(view.h);
        self.child
            .layout(Rect::new(view.x, view.y - self.bar.value(), view.w, height));
        self.redraw.request();
    }

    /// Scroll so that `rect`, in the child, shows: as little as that takes —
    /// for a row the app selected, say. (The focus moving to a control out
    /// of sight scrolls to it by itself.)
    pub fn reveal(&mut self, rect: Rect) {
        let view = self.viewport();
        let offset = self.bar.value();
        let target = if rect.y < view.y {
            offset - (view.y - rect.y)
        } else if rect.bottom() > view.bottom() {
            offset + (rect.bottom() - view.bottom()).min(rect.y - view.y)
        } else {
            return;
        };
        self.set_offset(target);
    }
}

impl Widget for ScrollView {
    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(self.child.as_mut());
        f(&mut self.bar);
    }

    /// Take the size the child fits to for its own, until laid out.
    fn fit(&mut self, _painter: &Painter, _theme: &Theme) {
        if !self.laid_out {
            let b = self.child.bounds();
            self.natural = Size::new(b.w, b.h);
            self.bounds = Rect::new(0, 0, b.w, b.h);
        }
    }

    fn layout(&mut self, bounds: Rect) {
        if bounds != self.bounds {
            self.redraw.request_moved();
        }
        self.bounds = bounds;
        self.laid_out = true;
        let content = self.content_height();
        self.overflows = content > bounds.h;
        let view = self.viewport();
        let height = content.max(view.h);
        self.bar.set_rect(if self.overflows {
            Rect::new(
                bounds.right() - SCROLLBAR_THICKNESS,
                bounds.y,
                SCROLLBAR_THICKNESS,
                bounds.h,
            )
        } else {
            Rect::new(bounds.right(), bounds.y, 0, 0)
        });
        self.bar.set_range(view.h, height - view.h);
        self.bar.set_content_rect(Some(bounds));
        self.place_child();
    }

    /// Scroll the control that took the focus into view.
    fn on_update(&mut self, _ctx: &mut EventCtx) {
        let focus = self.child.focus_rect();
        if focus != self.focus {
            self.focus = focus;
            if let Some(rect) = focus {
                self.reveal(rect);
                self.focus = self.child.focus_rect();
            }
        }
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        let saved = painter.push_clip(self.viewport());
        if painter.should_paint(self.child.as_ref()) {
            self.child.paint(painter, theme);
        }
        painter.restore_clip(saved);
        if self.overflows {
            self.bar.paint(painter, theme);
        }
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.child.paint_overlay(painter, theme);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        let before = self.bar.value();
        match event {
            Event::Scroll { pos, .. } if self.bounds.contains(*pos) => {
                // What is under the pointer scrolls first, if it can.
                if self.viewport().contains(*pos) {
                    self.child.event(event, ctx);
                }
                if !ctx.is_consumed() && self.overflows {
                    self.bar.event(event, ctx);
                }
            }
            _ if self.bar.captures_pointer() => self.bar.event(event, ctx),
            _ => match event.position() {
                Some(pos) if self.bar.rect().contains(pos) => self.bar.event(event, ctx),
                // What lies scrolled out of view can't be pointed at.
                Some(pos) if !self.viewport().contains(pos) && !self.child.captures_pointer() => {
                    if matches!(event, Event::PointerMove { .. }) {
                        self.child.event(&Event::PointerLeave, ctx);
                    }
                }
                _ => self.child.event(event, ctx),
            },
        }
        if self.bar.value() != before {
            self.place_child();
            ctx.request_paint_rect(self.bounds);
        }
    }

    fn captures_pointer(&self) -> bool {
        self.bar.captures_pointer() || self.child.captures_pointer()
    }

    fn focus_rect(&self) -> Option<Rect> {
        self.child.focus_rect()
    }

    fn natural_size(&self) -> Option<Size> {
        self.child.natural_size()
    }

    fn focusable(&self) -> bool {
        self.child.focusable()
    }

    fn set_focused(&mut self, focused: bool) {
        self.child.set_focused(focused);
    }

    fn accepts_accelerators(&self) -> bool {
        self.child.accepts_accelerators()
    }

    fn edit(&mut self, command: crate::event::EditCommand, ctx: &mut EventCtx) -> bool {
        self.child.edit(command, ctx)
    }

    fn edit_commands(&self) -> crate::event::EditCommands {
        self.child.edit_commands()
    }

    fn takes_key(&self, key: Key, modifiers: Modifiers) -> bool {
        self.child.takes_key(key, modifiers)
    }

    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        self.child.on_cancel(ctx);
    }

    fn popup_request(&self) -> Option<PopupRequest> {
        self.child.popup_request()
    }

    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.child.collect_popups(out);
    }

    fn focus_first(&mut self) -> bool {
        self.child.focus_first()
    }

    fn focus_last(&mut self) -> bool {
        self.child.focus_last()
    }

    fn focus_next(&mut self, dir: i32, ctx: &mut EventCtx) -> bool {
        self.child.focus_next(dir, ctx)
    }

    fn focus_count(&self) -> usize {
        self.child.focus_count()
    }

    fn wants_ticks(&self) -> bool {
        self.child.wants_ticks() || self.bar.wants_ticks()
    }

    fn on_dialog_key(&mut self, key: Key, modifiers: Modifiers, ctx: &mut EventCtx) -> bool {
        self.child.on_dialog_key(key, modifiers, ctx)
    }

    fn has_default_button(&mut self) -> bool {
        self.child.has_default_button()
    }

    fn show_default(&mut self, shown: crate::widget::DefaultShown) {
        self.child.show_default(shown);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{MouseButton, NamedKey};
    use crate::geometry::Point;
    use crate::mock::MockBackend;
    use crate::{Column, Form, Shared, TextInput, WidgetExt};

    fn form_of(n: usize) -> (Form, Vec<Shared<TextInput>>) {
        let mut form = Form::new();
        let mut fields = Vec::new();
        for i in 0..n {
            let field = TextInput::new(Rect::sized(80, 20)).shared();
            form = form.row(format!("Field {i}:"), field.clone());
            fields.push(field);
        }
        (form, fields)
    }

    #[test]
    fn the_wheel_scrolls_and_the_focus_is_scrolled_into_view() {
        let (form, fields) = form_of(20);
        let view = ScrollView::vertical(form).shared();
        let mut root = Column::new().add_fill(view.clone());
        let mock = MockBackend::new(200, 100);
        mock.render(&mut root);
        let first = fields[0].bounds();
        assert_eq!(view.with(ScrollView::offset), 0);

        mock.dispatch(
            &mut root,
            &Event::Scroll {
                pos: Point::new(50, 50),
                delta_x: 0.0,
                delta_y: 3.0,
            },
        );
        let scrolled = view.with(ScrollView::offset);
        assert!(scrolled > 0, "the wheel scrolled");
        assert_eq!(fields[0].bounds().y, first.y - scrolled);

        // What is scrolled out of view can't be clicked.
        let hidden = fields[0].bounds();
        assert!(hidden.bottom() < 0);

        // Tabbing to the last field brings it into view.
        root.focus_first();
        for _ in 1..20 {
            mock.keystroke(&mut root, Key::Named(NamedKey::Tab), Modifiers::default());
        }
        assert!(fields[19].with(TextInput::is_focused));
        let last = fields[19].bounds();
        assert!(last.y >= 0 && last.bottom() <= 100, "{last:?} shows");

        // A click lands on the field that shows there.
        let pos = Point::new(last.x + 5, last.y + 5);
        for event in [
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            Event::PointerUp {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        ] {
            mock.dispatch(&mut root, &event);
        }
        assert!(fields[19].with(TextInput::is_focused));
    }

    #[test]
    fn a_child_that_fits_has_no_scroll_bar_and_the_wheel_scrolls_a_list_first() {
        use crate::{List, Rebuild, shared};

        // Short enough: no bar, and the field as wide as the view.
        let (form, fields) = form_of(2);
        let mut root = Column::new().add_fill(ScrollView::vertical(form));
        let mock = MockBackend::new(200, 200);
        mock.render(&mut root);
        assert_eq!(fields[0].bounds().right(), 200);

        // A list inside scrolls with the wheel before the view does.
        let list = List::new(Rect::sized(150, 60))
            .with_items_from(|| (0..20).map(|i| (i, format!("Row {i}"))).collect::<Vec<_>>())
            .shared();
        let (form, _) = form_of(10);
        let form = form.row("List:", list.clone());
        let view = ScrollView::vertical(form).shared();
        let mut root = Column::new().add_fill(view.clone());
        mock.render(&mut root);
        let b = list.bounds();
        let wheel = Event::Scroll {
            pos: Point::new(b.x + 10, b.y + 10),
            delta_x: 0.0,
            delta_y: 3.0,
        };
        mock.dispatch(&mut root, &wheel);
        assert!(list.with(|l| l.selected_index().is_none()));
        assert_eq!(view.with(ScrollView::offset), 0, "the list took the wheel");

        // A rebuilt child that grows scrolls as far as its new size.
        let rows = shared(2);
        let view = ScrollView::vertical(Rebuild::new(
            {
                let rows = rows.clone();
                move || rows.get()
            },
            |n: &usize| form_of(*n).0,
        ))
        .shared();
        let mut root = Column::new().add_fill(view.clone());
        let mock = MockBackend::new(200, 100);
        mock.render(&mut root);
        rows.set(30);
        mock.dispatch(&mut root, &Event::Tick);
        view.update(|v| v.set_offset(10_000));
        assert!(
            view.with(ScrollView::offset) > 500,
            "it scrolls the new form's length"
        );
    }
}
