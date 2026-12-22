//! Widgets that wrap one other widget: [`Decorator`].

use crate::event::{EditCommand, EditCommands, Event, EventCtx, Key, Modifiers};
use crate::geometry::Rect;
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::{Pane, PopupRequest, Widget};

/// A widget that wraps one other widget and changes a little of what it does,
/// passing everything else on.
///
/// Every hook of [`Widget`] is here too, passing the call on to
/// [`inner`](Self::inner) unless the decorator says otherwise, and every
/// `Decorator` is a [`Widget`]. So a decorator names its inner widget and
/// writes only the hooks it changes, which take the decorator as `this`
/// rather than `self`:
///
/// ```
/// use saudade::*;
///
/// /// A button that turns itself off while there is nothing to save.
/// struct SaveButton {
///     button: Button,
///     dirty: Shared<bool>,
///     redraw: Redraw,
/// }
///
/// impl Decorator for SaveButton {
///     type Inner = Button;
///     fn inner(&self) -> &Button {
///         &self.button
///     }
///     fn inner_mut(&mut self) -> &mut Button {
///         &mut self.button
///     }
///     fn redraw_handle(this: &Self) -> Option<&Redraw> {
///         Some(&this.redraw)
///     }
///     fn on_update(this: &mut Self, _ctx: &mut EventCtx) {
///         this.button.set_enabled(this.dirty.get());
///     }
/// }
///
/// let save = SaveButton {
///     button: Button::new(Rect::new(8, 8, 80, 24), "Save"),
///     dirty: shared(false),
///     redraw: Redraw::polling(),
/// };
/// let root = Container::new(96, 40).add(save);
/// ```
///
/// (A widget that only needs bringing up to date after every event, like this
/// one, is shorter with [`WidgetExt::update_with`](crate::WidgetExt::update_with).)
///
/// It is also the way to give a widget a type and methods of its own — a
/// date field built from a text field, say — without forwarding every hook
/// by hand and missing the ones added later:
///
/// ```
/// use saudade::*;
///
/// /// A field for an ISO date, built on a text field.
/// pub struct DateField(TextInput);
///
/// impl DateField {
///     pub fn new() -> Self {
///         Self(TextInput::fit(10))
///     }
///
///     /// The date typed, if it is one.
///     pub fn date(&self) -> Option<(i32, u32, u32)> {
///         let text = self.0.text();
///         let mut parts = text.split('-');
///         Some((
///             parts.next()?.parse().ok()?,
///             parts.next()?.parse().ok()?,
///             parts.next()?.parse().ok()?,
///         ))
///     }
/// }
///
/// // Every hook passes on to the text field: no paint, event, focus or
/// // layout to forward.
/// impl Decorator for DateField {
///     type Inner = TextInput;
///     fn inner(&self) -> &TextInput {
///         &self.0
///     }
///     fn inner_mut(&mut self) -> &mut TextInput {
///         &mut self.0
///     }
/// }
///
/// let form = Form::new().row("&Due:", DateField::new());
/// ```
///
/// Two things to mind there. The inner widget's type is named by
/// [`Inner`](Self::Inner), so a public decorator needs a public inner type.
/// And it is the [`Widget`] hooks that are passed on: a method of the inner
/// widget's own that has a hook's name — an inherent `set_enabled`, say —
/// isn't called by the decorator's hook of that name, so it belongs in the
/// inner widget's `impl Widget`.
///
/// The inner widget is the decorator's one child (see
/// [`Widget::for_each_child`]), so its setters repaint it, and the widget
/// lays out, paints, takes the focus and opens popups as it would on its own.
/// A decorator that also paints something of its own does it in
/// [`paint`](Self::paint) and passes the call on itself.
///
/// The hooks take `this` because the trait has them by the names [`Widget`]
/// does. As they aren't methods, a call like `save.bounds()` — or, in a hook,
/// `this.button.paint(painter, theme)`, on a widget that may be a decorator
/// itself, as a [bound](crate::ValueWidget::bind) control is — is plainly
/// `Widget`'s:
///
/// ```
/// use saudade::*;
///
/// /// A bound text field with a red bar at its left while it is empty.
/// struct Required(Updating<TextInput>);
///
/// impl Decorator for Required {
///     type Inner = Updating<TextInput>;
///     fn inner(&self) -> &Self::Inner {
///         &self.0
///     }
///     fn inner_mut(&mut self) -> &mut Self::Inner {
///         &mut self.0
///     }
///     fn paint(this: &mut Self, painter: &mut Painter, theme: &Theme) {
///         this.0.paint(painter, theme);
///         if this.0.text().is_empty() {
///             let r = this.0.bounds();
///             painter.fill_rect(Rect::new(r.x, r.y, 3, r.h), Color::RED);
///         }
///     }
/// }
///
/// let name = shared(String::new());
/// let form = Form::new().row("&Name:", Required(TextInput::fit(20).bind(&name, |n| n)));
/// ```
pub trait Decorator {
    /// The widget this one wraps.
    type Inner: Widget;

    fn inner(&self) -> &Self::Inner;
    fn inner_mut(&mut self) -> &mut Self::Inner;

    /// See [`Widget::bounds`].
    fn bounds(this: &Self) -> Rect {
        this.inner().bounds()
    }
    /// See [`Widget::paint`].
    fn paint(this: &mut Self, painter: &mut Painter, theme: &Theme) {
        this.inner_mut().paint(painter, theme);
    }
    /// See [`Widget::paint_overlay`].
    fn paint_overlay(this: &mut Self, painter: &mut Painter, theme: &Theme) {
        this.inner_mut().paint_overlay(painter, theme);
    }
    /// See [`Widget::event`].
    fn event(this: &mut Self, event: &Event, ctx: &mut EventCtx) {
        this.inner_mut().event(event, ctx);
    }
    /// See [`Widget::for_each_child`]. Hands over the inner widget.
    fn for_each_child(this: &mut Self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(this.inner_mut());
    }
    /// See [`Widget::redraw_handle`]. None: the inner widget has its own.
    fn redraw_handle(_this: &Self) -> Option<&Redraw> {
        None
    }
    /// See [`Widget::paint_bounds`].
    fn paint_bounds(this: &Self) -> Rect {
        this.inner().paint_bounds()
    }
    /// See [`Widget::on_update`]. Called on the decorator only when its own
    /// [`redraw_handle`](Self::redraw_handle) is [`Redraw::polling`]; the
    /// runtime reaches an inner widget that polls by itself.
    fn on_update(_this: &mut Self, _ctx: &mut EventCtx) {}
    #[doc(hidden)]
    fn after_update(_this: &mut Self, _ctx: &mut EventCtx) {}
    /// See [`Widget::on_cancel`].
    fn on_cancel(this: &mut Self, ctx: &mut EventCtx) {
        this.inner_mut().on_cancel(ctx);
    }
    /// See [`Widget::captures_pointer`].
    fn captures_pointer(this: &Self) -> bool {
        this.inner().captures_pointer()
    }
    /// See [`Widget::is_visible`].
    fn is_visible(this: &Self) -> bool {
        this.inner().is_visible()
    }
    #[doc(hidden)]
    fn focus_rect(this: &Self) -> Option<Rect> {
        this.inner().focus_rect()
    }
    #[doc(hidden)]
    fn natural_size(this: &Self) -> Option<crate::geometry::Size> {
        this.inner().natural_size()
    }
    /// See [`Widget::focusable`].
    fn focusable(this: &Self) -> bool {
        this.inner().focusable()
    }
    /// See [`Widget::set_focused`].
    fn set_focused(this: &mut Self, focused: bool) {
        this.inner_mut().set_focused(focused);
    }
    /// See [`Widget::accepts_accelerators`].
    fn accepts_accelerators(this: &Self) -> bool {
        this.inner().accepts_accelerators()
    }
    /// See [`Widget::takes_key`].
    fn takes_key(this: &Self, key: Key, modifiers: Modifiers) -> bool {
        this.inner().takes_key(key, modifiers)
    }
    /// See [`Widget::fit`]. Nothing: the runtime fits the inner widget as the
    /// decorator's child.
    fn fit(_this: &mut Self, _painter: &Painter, _theme: &Theme) {}
    /// See [`Widget::layout`].
    fn layout(this: &mut Self, bounds: Rect) {
        this.inner_mut().layout(bounds);
    }
    /// See [`Widget::popup_request`].
    fn popup_request(this: &Self) -> Option<PopupRequest> {
        this.inner().popup_request()
    }
    /// See [`Widget::collect_popups`].
    fn collect_popups(this: &Self, out: &mut Vec<PopupRequest>) {
        this.inner().collect_popups(out);
    }
    /// See [`Widget::focus_first`].
    fn focus_first(this: &mut Self) -> bool {
        this.inner_mut().focus_first()
    }
    /// See [`Widget::focus_last`].
    fn focus_last(this: &mut Self) -> bool {
        this.inner_mut().focus_last()
    }
    /// See [`Widget::focus_next`].
    fn focus_next(this: &mut Self, dir: i32, ctx: &mut EventCtx) -> bool {
        this.inner_mut().focus_next(dir, ctx)
    }
    /// See [`Widget::focus_count`].
    fn focus_count(this: &Self) -> usize {
        this.inner().focus_count()
    }
    /// See [`Widget::paints_own_background`].
    fn paints_own_background(this: &Self) -> bool {
        this.inner().paints_own_background()
    }
    /// See [`Widget::button_label`].
    fn button_label(this: &Self) -> Option<&str> {
        this.inner().button_label()
    }
    /// See [`Widget::set_enabled`].
    fn set_enabled(this: &mut Self, enabled: bool) {
        this.inner_mut().set_enabled(enabled);
    }
    /// See [`Widget::wants_ticks`].
    fn wants_ticks(this: &Self) -> bool {
        this.inner().wants_ticks()
    }
    /// See [`Widget::on_dialog_key`].
    fn on_dialog_key(this: &mut Self, key: Key, modifiers: Modifiers, ctx: &mut EventCtx) -> bool {
        this.inner_mut().on_dialog_key(key, modifiers, ctx)
    }
    /// See [`Widget::edit`].
    fn edit(this: &mut Self, command: EditCommand, ctx: &mut EventCtx) -> bool {
        this.inner_mut().edit(command, ctx)
    }
    /// See [`Widget::edit_commands`].
    fn edit_commands(this: &Self) -> EditCommands {
        this.inner().edit_commands()
    }
    /// See [`Widget::stretches`].
    fn stretches(this: &Self) -> bool {
        this.inner().stretches()
    }
    /// See [`Widget::collect_panes`].
    fn collect_panes(this: &Self, out: &mut Vec<Pane>) {
        this.inner().collect_panes(out);
    }
    /// See [`Widget::paint_pane`].
    fn paint_pane(this: &mut Self, id: u64, painter: &mut Painter, theme: &Theme) {
        this.inner_mut().paint_pane(id, painter, theme);
    }
}

impl<D: Decorator> Widget for D {
    fn bounds(&self) -> Rect {
        Decorator::bounds(self)
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        Decorator::paint(self, painter, theme);
    }
    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        Decorator::paint_overlay(self, painter, theme);
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        Decorator::event(self, event, ctx);
    }
    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        Decorator::for_each_child(self, f);
    }
    fn redraw_handle(&self) -> Option<&Redraw> {
        Decorator::redraw_handle(self)
    }
    fn paint_bounds(&self) -> Rect {
        Decorator::paint_bounds(self)
    }
    fn on_update(&mut self, ctx: &mut EventCtx) {
        Decorator::on_update(self, ctx);
    }
    fn after_update(&mut self, ctx: &mut EventCtx) {
        Decorator::after_update(self, ctx);
    }
    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        Decorator::on_cancel(self, ctx);
    }
    fn captures_pointer(&self) -> bool {
        Decorator::captures_pointer(self)
    }
    fn is_visible(&self) -> bool {
        Decorator::is_visible(self)
    }
    fn focus_rect(&self) -> Option<Rect> {
        Decorator::focus_rect(self)
    }
    fn natural_size(&self) -> Option<crate::geometry::Size> {
        Decorator::natural_size(self)
    }
    fn focusable(&self) -> bool {
        Decorator::focusable(self)
    }
    fn set_focused(&mut self, focused: bool) {
        Decorator::set_focused(self, focused);
    }
    fn accepts_accelerators(&self) -> bool {
        Decorator::accepts_accelerators(self)
    }
    fn takes_key(&self, key: Key, modifiers: Modifiers) -> bool {
        Decorator::takes_key(self, key, modifiers)
    }
    fn fit(&mut self, painter: &Painter, theme: &Theme) {
        Decorator::fit(self, painter, theme);
    }
    fn layout(&mut self, bounds: Rect) {
        Decorator::layout(self, bounds);
    }
    fn popup_request(&self) -> Option<PopupRequest> {
        Decorator::popup_request(self)
    }
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        Decorator::collect_popups(self, out);
    }
    fn focus_first(&mut self) -> bool {
        Decorator::focus_first(self)
    }
    fn focus_last(&mut self) -> bool {
        Decorator::focus_last(self)
    }
    fn focus_next(&mut self, dir: i32, ctx: &mut EventCtx) -> bool {
        Decorator::focus_next(self, dir, ctx)
    }
    fn focus_count(&self) -> usize {
        Decorator::focus_count(self)
    }
    fn paints_own_background(&self) -> bool {
        Decorator::paints_own_background(self)
    }
    fn button_label(&self) -> Option<&str> {
        Decorator::button_label(self)
    }
    fn set_enabled(&mut self, enabled: bool) {
        Decorator::set_enabled(self, enabled);
    }
    fn wants_ticks(&self) -> bool {
        Decorator::wants_ticks(self)
    }
    fn on_dialog_key(&mut self, key: Key, modifiers: Modifiers, ctx: &mut EventCtx) -> bool {
        Decorator::on_dialog_key(self, key, modifiers, ctx)
    }
    fn edit(&mut self, command: EditCommand, ctx: &mut EventCtx) -> bool {
        Decorator::edit(self, command, ctx)
    }
    fn edit_commands(&self) -> EditCommands {
        Decorator::edit_commands(self)
    }
    fn stretches(&self) -> bool {
        Decorator::stretches(self)
    }
    fn collect_panes(&self, out: &mut Vec<Pane>) {
        Decorator::collect_panes(self, out);
    }
    fn paint_pane(&mut self, id: u64, painter: &mut Painter, theme: &Theme) {
        Decorator::paint_pane(self, id, painter, theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Button, Container, Modifiers, MouseButton, Point, mock::MockBackend};

    /// A button that counts its clicks before passing them on.
    struct Counting {
        button: Button,
        presses: usize,
    }

    impl Decorator for Counting {
        type Inner = Button;
        fn inner(&self) -> &Button {
            &self.button
        }
        fn inner_mut(&mut self) -> &mut Button {
            &mut self.button
        }
        fn event(this: &mut Self, event: &Event, ctx: &mut EventCtx) {
            if matches!(event, Event::PointerDown { .. }) {
                this.presses += 1;
            }
            this.button.event(event, ctx);
        }
    }

    #[test]
    fn a_decorator_passes_on_what_it_does_not_change() {
        let rect = Rect::new(10, 10, 80, 24);
        let counting = Counting {
            button: Button::new(rect, "OK"),
            presses: 0,
        };
        assert_eq!(counting.bounds(), rect);
        assert!(counting.focusable());
        assert_eq!(counting.button_label(), Some("OK"));

        let counting = crate::shared(counting);
        let mut root = Container::new(100, 50).add(counting.clone());
        let press = Event::PointerDown {
            pos: Point::new(20, 20),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
        };
        MockBackend::new(100, 50).dispatch(&mut root, &press);
        assert_eq!(counting.with(|c| c.presses), 1);
        assert!(counting.with(|c| c.button.captures_pointer()));
    }
}
