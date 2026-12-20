//! Standard dialog frame with content, optional validation error line, and
//! an aligned button bar (OK / Cancel, Close, or custom left/right buttons).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::decorator::Decorator;
use crate::event::{Event, EventCtx, Ime, Key, NamedKey};
use crate::geometry::{Color, Rect};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::shared::Shared;
use crate::theme::Theme;
use crate::widget::Widget;
use crate::widget_ext::WidgetExt;
use crate::widgets::{Align, Button, Column, Container, Label, Row};

const DEFAULT_PADDING: i32 = 14;
const DEFAULT_SPACING: i32 = 8;
const ERROR_LINE_H: i32 = 18;
const ERROR_COLOR: Color = Color::rgb(192, 0, 0);

fn is_content_edit(event: &Event, content_bounds: Option<Rect>) -> bool {
    match event {
        Event::Char { ch, .. } => !matches!(*ch, '\r' | '\n' | '\t'),
        Event::Ime(Ime::Commit(s)) => !s.is_empty(),
        Event::KeyDown {
            key: Key::Named(NamedKey::Backspace | NamedKey::Delete),
            ..
        } => true,
        Event::PointerDown { pos, .. } => content_bounds.is_some_and(|b| b.contains(*pos)),
        _ => false,
    }
}

type SubmitHandler<T> = Box<dyn FnMut(&mut EventCtx) -> Result<T, String>>;
type ValidateAction = Box<dyn FnMut(&mut EventCtx) -> Result<(), String>>;
type ClickAction = Box<dyn FnMut(&mut EventCtx)>;
type EnabledPredicate = Box<dyn FnMut() -> bool>;
type ModelWatcher = Box<dyn FnMut(&mut EventCtx)>;

enum Submit<T> {
    /// No validation closure; only constructible for `T = ()`.
    Default(fn() -> T),
    /// Validation + value-producing closure; reserves the inline error line.
    Custom(SubmitHandler<T>),
    /// Delegates OK clicks to a custom callback without auto-closing (e.g.
    /// emitting an action to a [`DrivenDialog`](crate::DrivenDialog)); reserves
    /// the inline error line.
    Action(ClickAction),
}

enum LeftItem<T> {
    Button(String, Option<EnabledPredicate>, ClickAction),
    Action(String, ValidateAction),
    Submit(String, SubmitHandler<T>),
    Widget(Box<dyn Widget>),
}

/// A standard modal body: caller-provided content stacked above an optional
/// inline validation error line and a bottom button bar.
///
/// The type parameter `T` is the value produced on accept (defaulting to `()`).
/// Use [`DialogFrame::submit`] or [`DialogFrameBuilder::on_submit`] together
/// with [`EventCtx::show_dialog`] to validate input once and deliver the parsed
/// `T` straight to [`ModalHandle::on_accept`](crate::ModalHandle::on_accept):
///
/// ```
/// # use saudade::*;
/// let name = TextInput::new(Rect::sized(180, 22)).shared();
/// let name_check = name.clone();
/// let frame = DialogFrame::submit(
///     Column::new()
///         .with_spacing(6)
///         .add(Label::fit("Name:"))
///         .add(name),
///     move |_| {
///         let s = name_check.with(TextInput::text).trim().to_string();
///         if s.is_empty() {
///             Err("Please enter a name.".into())
///         } else {
///             Ok(s)
///         }
///     },
/// );
/// dialogs::show_dialog("Rename", frame).on_accept(|_, new_name| {
///     let _ = new_name;
/// });
/// ```
pub struct DialogFrame<T = ()> {
    inner: Column,
    bar: Shared<Row>,
    right_buttons: Option<(Shared<Button>, Shared<Button>)>,
    error: Shared<Label>,
    error_mounted: bool,
    error_dirty: Rc<Cell<bool>>,
    padding: i32,
    watchers: Vec<ModelWatcher>,
    redraw: Option<Redraw>,
    result: Rc<RefCell<Option<T>>>,
}

impl DialogFrame<()> {
    /// Wrap `content` with a right-aligned OK (default) / Cancel button bar.
    ///
    /// Clicking OK validates via [`on_ok`](Self::on_ok) (if set) and calls
    /// [`EventCtx::request_accept`] on `Ok(())`, or shows the returned message
    /// inline and keeps the dialog open on `Err(msg)`. Cancel calls
    /// [`EventCtx::request_cancel`].
    pub fn ok_cancel(content: impl Widget + 'static) -> Self {
        Self::builder(content)
            .with_ok_label("OK")
            .with_cancel_label("Cancel")
            .build()
    }

    /// Wrap `content` with a single right-aligned Close (default) button that
    /// dismisses the dialog via [`EventCtx::request_dismiss`].
    pub fn close(content: impl Widget + 'static) -> Self {
        Self::close_builder(content).build()
    }

    /// Start configuring a Close-only [`DialogFrame`] around `content` (e.g.
    /// to add left-side action buttons or status widgets alongside a right-side
    /// Close button that reports [`CloseOutcome::Dismissed`](crate::CloseOutcome::Dismissed)).
    pub fn close_builder(content: impl Widget + 'static) -> DialogFrameBuilder<()> {
        Self::builder(content)
            .with_ok_label("Close")
            .without_cancel()
            .dismiss_on_ok()
    }

    /// Start configuring a [`DialogFrame`] around `content`.
    pub fn builder(content: impl Widget + 'static) -> DialogFrameBuilder<()> {
        DialogFrameBuilder {
            content: Box::new(content),
            ok_label: "OK".to_string(),
            cancel_label: Some("Cancel".to_string()),
            dismiss_on_ok: false,
            padding: DEFAULT_PADDING,
            spacing: DEFAULT_SPACING,
            submit: Submit::Default(|| ()),
            ok_enabled: None,
            left_items: Vec::new(),
            reserve_error: false,
            watchers: Vec::new(),
        }
    }

    /// Wrap `content` with an OK (default) / Cancel button bar and an inline
    /// validation hook on OK. Clicking OK runs `validate`; `Ok(())` accepts and
    /// closes the dialog, while `Err(msg)` displays `msg` inline and keeps it
    /// open. For full button-bar customization, use [`DialogFrame::builder`].
    pub fn on_ok(
        content: impl Widget + 'static,
        validate: impl FnMut(&mut EventCtx) -> Result<(), String> + 'static,
    ) -> Self {
        Self::builder(content).on_ok(validate).build()
    }

    /// Wrap `content` with an OK (default) / Cancel button bar and a typed
    /// submit hook on OK. Clicking OK runs `submit`; `Ok(value)` accepts, closes
    /// the dialog, and delivers `value` to
    /// [`ModalHandle::on_accept`](crate::ModalHandle::on_accept) when shown
    /// with [`EventCtx::show_dialog`] / [`dialogs::show_dialog`](crate::dialogs::show_dialog).
    /// `Err(msg)` displays `msg` inline and keeps the dialog open.
    pub fn submit<T: 'static>(
        content: impl Widget + 'static,
        submit: impl FnMut(&mut EventCtx) -> Result<T, String> + 'static,
    ) -> DialogFrame<T> {
        Self::builder(content).on_submit(submit).build()
    }
}

impl<T> DialogFrame<T> {
    /// Show or clear the inline error message directly.
    ///
    /// Long messages wrap to the frame's width. If the frame was constructed
    /// without `on_ok` / `on_submit` / `with_left_action` /
    /// [`DialogFrameBuilder::with_error_line`], the error label is mounted on
    /// demand inside the existing bounds; call
    /// [`DialogFrameBuilder::with_error_line`] upfront on auto-sized dialogs
    /// so showing an error later doesn't shrink the content area.
    pub fn set_error(&mut self, msg: impl Into<String>) {
        let msg = msg.into();
        let non_empty = !msg.is_empty();
        self.error.update(move |l| l.set_text(msg));
        if non_empty && !self.error_mounted {
            self.error_mounted = true;
            // Insert between content (0) and the button bar (1).
            self.inner.insert(1, self.error.clone());
            if self.inner.is_laid_out() {
                let bounds = self.inner.bounds();
                self.inner.layout(bounds);
            }
        }
        self.sync_error_layout();
    }

    /// Clear the inline error message.
    pub fn clear_error(&mut self) {
        self.set_error("");
    }

    fn sync_error_layout(&mut self) {
        if !self.error_mounted {
            return;
        }
        let inner_bounds = self.inner.bounds();
        let width = if self.inner.is_laid_out() {
            (inner_bounds.w - 2 * self.padding).max(1)
        } else {
            self.bar.bounds().w.max(240)
        };
        let target_h = self.error.with(|l| {
            if l.text().is_empty() {
                ERROR_LINE_H
            } else {
                crate::widget::with_fit_painter(|painter, theme| {
                    l.text_height(painter, theme, width)
                })
                .max(ERROR_LINE_H)
            }
        });
        let max_h = if self.inner.is_laid_out() {
            (inner_bounds.h / 2).max(ERROR_LINE_H)
        } else {
            target_h
        };
        let h = target_h.min(max_h);
        if self.error.with(|l| l.bounds().h != h) {
            self.error.update(move |l| {
                let r = l.bounds();
                l.set_rect(Rect::new(r.x, r.y, r.w.max(width), h));
            });
            self.inner.set_child_natural_height(1, h);
        }
    }

    pub(crate) fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        self.result.clone()
    }
}

impl<T: 'static> Decorator for DialogFrame<T> {
    type Inner = Column;

    fn inner(&self) -> &Column {
        &self.inner
    }

    fn inner_mut(&mut self) -> &mut Column {
        &mut self.inner
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        self.redraw.as_ref()
    }

    fn on_update(&mut self, ctx: &mut EventCtx) {
        for watcher in &mut self.watchers {
            watcher(ctx);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        let had_error = self.error_mounted && self.error.with(|l| !l.text().is_empty());
        let content_bounds = self.inner.child(0).map(Widget::bounds);
        self.inner.event(event, ctx);
        if self.error_dirty.replace(false) {
            self.sync_error_layout();
            ctx.request_paint();
        } else if had_error && is_content_edit(event, content_bounds) {
            self.clear_error();
            ctx.request_paint();
        }
    }

    fn fit(&mut self, painter: &Painter, theme: &Theme) {
        if let Some((ok, cancel)) = &self.right_buttons {
            let w = ok.bounds().w.max(cancel.bounds().w);
            for button in [ok, cancel] {
                button.update(move |b| {
                    let r = b.bounds();
                    b.set_rect(Rect::new(r.x, r.y, w, r.h));
                });
            }
            self.bar.for_each_child(&mut |bar| bar.fit(painter, theme));
            self.inner.fit(painter, theme);
        }
    }
}

/// Builder for [`DialogFrame`], allowing custom button labels, optional
/// left-side buttons/actions/widgets, reactive primary-button enablement, and
/// an [`on_ok`](Self::on_ok) / [`on_submit`](Self::on_submit) validation hook.
pub struct DialogFrameBuilder<T = ()> {
    content: Box<dyn Widget>,
    ok_label: String,
    cancel_label: Option<String>,
    dismiss_on_ok: bool,
    padding: i32,
    spacing: i32,
    submit: Submit<T>,
    ok_enabled: Option<EnabledPredicate>,
    left_items: Vec<LeftItem<T>>,
    reserve_error: bool,
    watchers: Vec<ModelWatcher>,
}

impl DialogFrameBuilder<()> {
    /// Run `validate` when the primary button is clicked. On `Ok(())`, the
    /// dialog requests accept ([`EventCtx::request_accept`]); on `Err(msg)`,
    /// `msg` is shown in the inline error line and the dialog stays open.
    pub fn on_ok(
        self,
        validate: impl FnMut(&mut EventCtx) -> Result<(), String> + 'static,
    ) -> Self {
        self.on_submit(validate)
    }

    /// Make the primary button close via [`EventCtx::request_dismiss`]
    /// (`CloseOutcome::Dismissed`) instead of [`EventCtx::request_accept`] —
    /// for Close-style dialogs built with custom left-side buttons or labels.
    pub fn dismiss_on_ok(mut self) -> Self {
        self.dismiss_on_ok = true;
        self
    }

    /// Delegate primary-button clicks to `handler` without automatically
    /// closing the dialog — e.g. `tx.emit_ctx(Action::Submit)` so a
    /// [`DrivenDialog`](crate::DrivenDialog) can validate against its owned
    /// state and call [`DialogOutput::accept`](crate::DialogOutput::accept) or
    /// [`DialogFrame::set_error`](crate::DialogFrame::set_error). Reserves the
    /// inline error line.
    pub fn on_ok_click(mut self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        self.submit = Submit::Action(Box::new(handler));
        self
    }
}

impl<T: 'static> DialogFrameBuilder<T> {
    /// Set the primary (default) button's label.
    pub fn with_ok_label(mut self, label: impl Into<String>) -> Self {
        self.ok_label = label.into();
        self
    }

    /// Set the cancel button's label (and ensure it is shown).
    pub fn with_cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel_label = Some(label.into());
        self
    }

    /// Omit the cancel button (for Close-only dialogs).
    pub fn without_cancel(mut self) -> Self {
        self.cancel_label = None;
        self
    }

    /// Set the outer padding around the dialog frame.
    pub fn with_padding(mut self, padding: i32) -> Self {
        self.padding = padding;
        self
    }

    /// Set the vertical spacing between content, error line, and button bar.
    pub fn with_spacing(mut self, spacing: i32) -> Self {
        self.spacing = spacing;
        self
    }

    /// Add a secondary button on the left side of the button bar (e.g.
    /// `"Reset"` or `"Attach…"`). Does not close the dialog unless `on_click`
    /// requests it.
    pub fn with_left_button(
        mut self,
        label: impl Into<String>,
        on_click: impl FnMut(&mut EventCtx) + 'static,
    ) -> Self {
        self.left_items
            .push(LeftItem::Button(label.into(), None, Box::new(on_click)));
        self
    }

    /// Add a secondary button on the left side of the button bar whose enabled
    /// state stays in sync with `enabled` (evaluated initially and after every
    /// event via [`WidgetExt::update_with`]).
    pub fn with_left_button_enabled(
        mut self,
        label: impl Into<String>,
        enabled: impl FnMut() -> bool + 'static,
        on_click: impl FnMut(&mut EventCtx) + 'static,
    ) -> Self {
        self.left_items.push(LeftItem::Button(
            label.into(),
            Some(Box::new(enabled)),
            Box::new(on_click),
        ));
        self
    }

    /// Add a fallible action button on the left side of the button bar (e.g.
    /// `"Delete"`). On `Ok(())`, any inline error is cleared and the dialog
    /// closes via [`EventCtx::request_dismiss`]; on `Err(msg)`, `msg` is shown
    /// in the inline error line and the dialog stays open.
    pub fn with_left_action(
        mut self,
        label: impl Into<String>,
        action: impl FnMut(&mut EventCtx) -> Result<(), String> + 'static,
    ) -> Self {
        self.left_items
            .push(LeftItem::Action(label.into(), Box::new(action)));
        self
    }

    /// Add a fallible action button on the left side of the button bar (e.g.
    /// `"Delete"`) that produces the same typed result `T` as [`on_submit`](Self::on_submit).
    ///
    /// On `Ok(value)`, any inline error is cleared, `value` is delivered to
    /// [`ModalHandle::on_accept`](crate::ModalHandle::on_accept), and the
    /// dialog accepts; on `Err(msg)`, `msg` is shown in the inline error line
    /// and the dialog stays open.
    pub fn with_left_submit(
        mut self,
        label: impl Into<String>,
        submit: impl FnMut(&mut EventCtx) -> Result<T, String> + 'static,
    ) -> Self {
        self.left_items
            .push(LeftItem::Submit(label.into(), Box::new(submit)));
        self
    }

    /// Place an arbitrary widget (such as a status [`Label`]) on the left side
    /// of the button bar, opposite the primary and cancel buttons.
    pub fn with_left_widget(mut self, widget: impl Widget + 'static) -> Self {
        self.left_items.push(LeftItem::Widget(Box::new(widget)));
        self
    }

    /// Keep the primary button's enabled state in sync with `predicate`
    /// (evaluated initially and after every event via
    /// [`WidgetExt::update_with`]).
    pub fn with_ok_enabled(mut self, predicate: impl FnMut() -> bool + 'static) -> Self {
        self.ok_enabled = Some(Box::new(predicate));
        self
    }

    /// Reserve space for the inline error line upfront even without `on_ok`,
    /// `on_submit`, or `with_left_action` — for frames whose errors are shown
    /// externally via [`DialogFrame::set_error`].
    pub fn with_error_line(mut self) -> Self {
        self.reserve_error = true;
        self
    }

    /// Run `on_change` whenever `model` changes while this dialog is open — for
    /// live-preview dialogs (such as a color or shadow editor updating the main
    /// canvas) without duplicating the side effect in every control's callback.
    ///
    /// Does not fire initially; runs once per event in which `model` changed,
    /// including updates made from nested dialogs.
    pub fn on_model_change<M: 'static>(
        mut self,
        model: &Shared<M>,
        mut on_change: impl FnMut(&M, &mut EventCtx) + 'static,
    ) -> Self {
        let model = model.clone();
        let mut last_version = model.version();
        self.watchers.push(Box::new(move |ctx| {
            let version = model.version();
            if version != last_version {
                last_version = version;
                model.with(|m| on_change(m, ctx));
            }
        }));
        self
    }

    /// Validate and produce a typed value `U` when the primary button is
    /// clicked. On `Ok(value)`, `value` is passed to
    /// [`ModalHandle::on_accept`](crate::ModalHandle::on_accept) when shown
    /// with [`EventCtx::show_dialog`] / [`dialogs::show_dialog`](crate::dialogs::show_dialog)
    /// and the dialog accepts; on `Err(msg)`, `msg` is shown in the inline
    /// error line and the dialog stays open.
    pub fn on_submit<U: 'static>(
        self,
        submit: impl FnMut(&mut EventCtx) -> Result<U, String> + 'static,
    ) -> DialogFrameBuilder<U> {
        let left_items = self
            .left_items
            .into_iter()
            .filter_map(|item| match item {
                LeftItem::Button(l, e, f) => Some(LeftItem::Button(l, e, f)),
                LeftItem::Action(l, f) => Some(LeftItem::Action(l, f)),
                LeftItem::Widget(w) => Some(LeftItem::Widget(w)),
                LeftItem::Submit(_, _) => None,
            })
            .collect();
        DialogFrameBuilder {
            content: self.content,
            ok_label: self.ok_label,
            cancel_label: self.cancel_label,
            dismiss_on_ok: false,
            padding: self.padding,
            spacing: self.spacing,
            submit: Submit::Custom(Box::new(submit)),
            ok_enabled: self.ok_enabled,
            left_items,
            reserve_error: self.reserve_error,
            watchers: self.watchers,
        }
    }

    /// Finish building the [`DialogFrame`].
    pub fn build(self) -> DialogFrame<T> {
        let error = Label::new(Rect::sized(0, ERROR_LINE_H), "")
            .with_color(ERROR_COLOR)
            .shared();
        let error_dirty = Rc::new(Cell::new(false));
        let has_left_validate = self
            .left_items
            .iter()
            .any(|item| matches!(item, LeftItem::Action(_, _) | LeftItem::Submit(_, _)));
        let has_validate = self.reserve_error
            || matches!(self.submit, Submit::Custom(_) | Submit::Action(_))
            || has_left_validate;
        let result: Rc<RefCell<Option<T>>> = Rc::new(RefCell::new(None));

        let mut bar = Row::new()
            .with_spacing(self.spacing)
            .with_align(Align::Center);
        for item in self.left_items {
            match item {
                LeftItem::Button(label, mut enabled, mut handler) => {
                    let initial = enabled.as_mut().is_none_or(|p| p());
                    let button = Button::fit(label)
                        .with_enabled(initial)
                        .on_click(move |_, cx| handler(cx));
                    if let Some(mut pred) = enabled {
                        bar.push(button.update_with(move |b, _| b.set_enabled(pred())));
                    } else {
                        bar.push(button);
                    }
                }
                LeftItem::Action(label, mut action) => {
                    let act_err = error.clone();
                    let act_dirty = error_dirty.clone();
                    bar.push(Button::fit(label).on_click(move |_, cx| match action(cx) {
                        Ok(()) => {
                            act_err.update(|l| l.set_text(""));
                            act_dirty.set(true);
                            cx.request_dismiss();
                        }
                        Err(msg) => {
                            act_err.update(move |l| l.set_text(msg));
                            act_dirty.set(true);
                        }
                    }));
                }
                LeftItem::Submit(label, mut submit) => {
                    let sub_err = error.clone();
                    let sub_dirty = error_dirty.clone();
                    let sub_result = result.clone();
                    bar.push(Button::fit(label).on_click(move |_, cx| match submit(cx) {
                        Ok(value) => {
                            sub_err.update(|l| l.set_text(""));
                            sub_dirty.set(true);
                            *sub_result.borrow_mut() = Some(value);
                            cx.request_accept();
                        }
                        Err(msg) => {
                            sub_err.update(move |l| l.set_text(msg));
                            sub_dirty.set(true);
                        }
                    }));
                }
                LeftItem::Widget(widget) => {
                    bar.push_boxed(widget);
                }
            }
        }
        bar.push_fill(Container::new(0, 0));

        let ok_err = error.clone();
        let ok_dirty = error_dirty.clone();
        let ok_result = result.clone();
        let mut submit = self.submit;
        let dismiss_on_ok = self.dismiss_on_ok;
        let mut ok_enabled = self.ok_enabled;
        let initial_enabled = ok_enabled.as_mut().is_none_or(|p| p());
        let ok = Button::fit(self.ok_label)
            .with_default(true)
            .with_enabled(initial_enabled)
            .on_click(move |_, cx| {
                let close = |cx: &mut EventCtx| {
                    if dismiss_on_ok {
                        cx.request_dismiss();
                    } else {
                        cx.request_accept();
                    }
                };
                match &mut submit {
                    Submit::Default(make) => {
                        *ok_result.borrow_mut() = Some(make());
                        close(cx);
                    }
                    Submit::Custom(f) => match f(cx) {
                        Ok(value) => {
                            ok_err.update(|l| l.set_text(""));
                            ok_dirty.set(true);
                            *ok_result.borrow_mut() = Some(value);
                            close(cx);
                        }
                        Err(msg) => {
                            ok_err.update(move |l| l.set_text(msg));
                            ok_dirty.set(true);
                        }
                    },
                    Submit::Action(f) => f(cx),
                }
            })
            .shared();
        if let Some(mut pred) = ok_enabled {
            bar.push(ok.clone().update_with(move |b, _| {
                let enabled = pred();
                b.update(move |b| b.set_enabled(enabled));
            }));
        } else {
            bar.push(ok.clone());
        }

        let right_buttons = self.cancel_label.map(|cancel_label| {
            let cancel = Button::fit(cancel_label)
                .on_click(|_, cx| cx.request_cancel())
                .shared();
            bar.push(cancel.clone());
            (ok, cancel)
        });
        let bar = bar.shared();

        let mut col = Column::new()
            .with_padding(self.padding)
            .with_spacing(self.spacing);
        col.push_fill_boxed(self.content);
        if has_validate {
            col.push(error.clone());
        }
        col.push(bar.clone());

        let redraw = (!self.watchers.is_empty()).then(Redraw::polling);

        DialogFrame {
            inner: col,
            bar,
            right_buttons,
            error,
            error_mounted: has_validate,
            error_dirty,
            padding: self.padding,
            watchers: self.watchers,
            redraw,
            result,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::ValueWidget;
    use crate::event::{Event, Key, NamedKey};
    use crate::mock::MockBackend;
    use crate::widgets::TextInput;

    fn press_enter(backend: &MockBackend, root: &mut dyn Widget) {
        let modifiers = Default::default();
        backend.dispatch(
            root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::Enter),
                modifiers,
            },
        );
        backend.dispatch(
            root,
            &Event::KeyUp {
                key: Key::Named(NamedKey::Enter),
                modifiers,
            },
        );
    }

    #[test]
    fn ok_validation_vetoes_close_and_shows_error_until_valid() {
        let input = TextInput::new(Rect::sized(180, 22)).shared();
        let input_check = input.clone();
        let frame = DialogFrame::builder(
            Column::new()
                .with_spacing(6)
                .add(Label::fit("Name:"))
                .add(input.clone()),
        )
        .on_ok(move |_| {
            if input_check.with(TextInput::text).trim().is_empty() {
                Err("Name is required.".into())
            } else {
                Ok(())
            }
        })
        .build();

        let err_label = frame.error.clone();
        let backend = MockBackend::new(320, 200);
        let mut root = Container::new(320, 200);
        crate::dialogs::show_modal("Rename", frame).with_size(300, 160);
        backend.render(&mut root);
        assert_eq!(backend.dialogs().len(), 1);

        // Empty input: validation fails, error is shown, dialog stays open.
        press_enter(&backend, &mut root);
        assert_eq!(backend.dialogs().len(), 1);
        assert_eq!(
            err_label.with(|l| l.text().to_string()),
            "Name is required."
        );

        // Non-empty input: validation passes, dialog accepts and closes.
        input.update(|t| t.set_text("Alice"));
        press_enter(&backend, &mut root);
        assert!(backend.dialogs().is_empty());
        assert_eq!(err_label.with(|l| l.text().to_string()), "");
    }

    #[test]
    fn set_error_mounts_error_line_on_frame_without_on_ok() {
        let frame = DialogFrame::ok_cancel(Label::fit("Are you sure?")).shared();
        let err_label = frame.with(|f| f.error.clone());

        let backend = MockBackend::new(320, 200);
        let mut root = Container::new(320, 200);
        crate::dialogs::show_modal("Confirm", frame.clone()).with_size(300, 140);
        backend.render(&mut root);
        assert_eq!(
            err_label.bounds().w,
            0,
            "not mounted before an error is set"
        );

        frame.update(|f| f.set_error("Something went wrong."));
        backend.render(&mut root);
        assert_eq!(
            err_label.with(|l| l.text().to_string()),
            "Something went wrong."
        );
        assert!(
            err_label.bounds().w > 0 && err_label.bounds().h > 0,
            "error label is mounted and laid out inside the frame"
        );
    }

    #[test]
    fn close_frame_reports_dismissed_outcome() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let seen = outcomes.clone();
        let backend = MockBackend::new(320, 200);
        let mut root = Container::new(320, 200);
        crate::dialogs::show_modal("About", DialogFrame::close(Label::fit("Hello")))
            .on_close(move |_, o| seen.borrow_mut().push(o));
        backend.render(&mut root);

        assert!(backend.click_dialog_button(&mut root, "Close"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(*outcomes.borrow(), [crate::CloseOutcome::Dismissed]);
    }

    #[test]
    fn ok_and_cancel_buttons_match_widths_after_fit() {
        let frame = DialogFrame::builder(Label::fit("Save changes?"))
            .with_ok_label("Save Changes Now")
            .with_cancel_label("Cancel")
            .build();
        let (ok, cancel) = frame.right_buttons.clone().unwrap();

        let font = include_bytes!("../../tests/fonts/DejaVuSans.ttf").to_vec();
        let backend = MockBackend::new(360, 200)
            .with_sans_font(crate::Font::from_sans_bytes(font).expect("bundled DejaVuSans.ttf"));
        let mut root = Container::new(360, 200);
        crate::dialogs::show_modal("Save", frame);
        backend.render(&mut root);

        assert_eq!(ok.bounds().w, cancel.bounds().w);
        assert!(ok.bounds().w > 72, "widened to fit longer label");
    }

    #[test]
    fn show_dialog_delivers_typed_result_on_accept_and_skips_on_cancel() {
        // Non-Clone, non-Debug, non-PartialEq payload proves ModalHandle<T>
        // imposes no unnecessary bounds on T.
        struct Picked(String);

        let input = TextInput::new(Rect::sized(180, 22)).shared();
        let input_check = input.clone();
        let frame = DialogFrame::submit(
            Column::new()
                .with_spacing(6)
                .add(Label::fit("Name:"))
                .add(input.clone()),
            move |_| {
                let s = input_check.with(TextInput::text).trim().to_string();
                if s.is_empty() {
                    Err("Required.".into())
                } else {
                    Ok(Picked(s))
                }
            },
        );

        let received = Rc::new(RefCell::new(None));
        let slot = received.clone();
        let backend = MockBackend::new(320, 200);
        let mut root = Container::new(320, 200);
        crate::dialogs::show_dialog("Rename", frame)
            .with_size(300, 160)
            .on_accept(move |_, picked| *slot.borrow_mut() = Some(picked.0));
        backend.render(&mut root);

        // Empty input vetoes close and does not invoke on_accept.
        press_enter(&backend, &mut root);
        assert_eq!(backend.dialogs().len(), 1);
        assert!(received.borrow().is_none());

        // Valid input delivers the typed value and closes.
        input.update(|t| t.set_text("  Bob  "));
        press_enter(&backend, &mut root);
        assert!(backend.dialogs().is_empty());
        assert_eq!(received.borrow().as_deref(), Some("Bob"));

        // Cancelling a typed dialog never invokes on_accept.
        let accepted = Rc::new(std::cell::Cell::new(false));
        let cancelled = Rc::new(std::cell::Cell::new(false));
        let (a, c) = (accepted.clone(), cancelled.clone());
        let frame2 = DialogFrame::builder(Label::fit("Pick"))
            .on_submit(|_| Ok(Picked("nope".into())))
            .build();
        crate::dialogs::show_dialog("Pick", frame2)
            .on_accept(move |_, _| a.set(true))
            .on_cancel(move |_| c.set(true));
        backend.render(&mut root);
        backend.cancel_dialog(&mut root);
        assert!(!accepted.get());
        assert!(cancelled.get());
    }

    #[test]
    fn show_dialog_with_unit_ok_cancel_invokes_on_accept() {
        let accepted = Rc::new(std::cell::Cell::new(false));
        let seen = accepted.clone();
        let backend = MockBackend::new(320, 200);
        let mut root = Container::new(320, 200);
        crate::dialogs::show_dialog("Confirm", DialogFrame::ok_cancel(Label::fit("Go?")))
            .on_accept(move |_, ()| seen.set(true));
        backend.render(&mut root);
        assert!(backend.click_dialog_button(&mut root, "OK"));
        assert!(accepted.get());
    }

    #[test]
    fn left_action_shows_error_on_err_and_dismisses_on_ok() {
        let allow = crate::shared(false);
        let allow_check = allow.clone();
        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let seen = outcomes.clone();

        let frame = DialogFrame::builder(Label::fit("Item"))
            .with_left_action("Delete", move |_| {
                if allow_check.get() {
                    Ok(())
                } else {
                    Err("Cannot delete right now.".into())
                }
            })
            .build();
        let err_label = frame.error.clone();

        let backend = MockBackend::new(360, 200);
        let mut root = Container::new(360, 200);
        crate::dialogs::show_dialog("Edit", frame)
            .with_size(320, 160)
            .on_close(move |_, o| seen.borrow_mut().push(o));
        backend.render(&mut root);

        assert!(backend.click_dialog_button(&mut root, "Delete"));
        assert_eq!(backend.dialogs().len(), 1);
        assert_eq!(
            err_label.with(|l| l.text().to_string()),
            "Cannot delete right now."
        );

        allow.set(true);
        assert!(backend.click_dialog_button(&mut root, "Delete"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(err_label.with(|l| l.text().to_string()), "");
        assert_eq!(*outcomes.borrow(), [crate::CloseOutcome::Dismissed]);
    }

    #[test]
    fn left_widget_and_ok_enabled_work_together() {
        let ready = crate::shared(false);
        let status = Label::new(Rect::sized(120, 18), "0 found").shared();
        let ready_pred = ready.clone();

        let frame = DialogFrame::builder(TextInput::new(Rect::sized(180, 22)))
            .with_ok_label("Go To")
            .with_left_widget(status.clone())
            .with_ok_enabled(move || ready_pred.get())
            .build();

        let accepted = Rc::new(std::cell::Cell::new(false));
        let seen = accepted.clone();
        let backend = MockBackend::new(360, 200);
        let mut root = Container::new(360, 200);
        crate::dialogs::show_dialog("Find", frame)
            .with_size(320, 140)
            .on_accept(move |_, ()| seen.set(true));
        backend.render(&mut root);

        assert!(
            status.bounds().w > 0 && status.bounds().h > 0,
            "left status widget is laid out in the button bar"
        );

        // Disabled initially: Enter from the focused TextInput and clicking Go To do not accept.
        press_enter(&backend, &mut root);
        assert!(backend.click_dialog_button(&mut root, "Go To"));
        assert_eq!(backend.dialogs().len(), 1);
        assert!(!accepted.get());

        // Flip tracked Shared state; next event updates OK's enabled flag.
        ready.set(true);
        backend.dispatch(&mut root, &Event::Tick);
        assert!(backend.click_dialog_button(&mut root, "Go To"));
        assert!(backend.dialogs().is_empty());
        assert!(accepted.get());
    }

    #[test]
    fn close_builder_supports_left_buttons_with_enabled_predicate_and_dismisses() {
        let can_send = crate::shared(false);
        let sent = crate::shared(0_usize);
        let can_send_pred = can_send.clone();
        let sent_inc = sent.clone();
        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let seen = outcomes.clone();

        let frame = DialogFrame::close_builder(Label::fit("Unsent"))
            .with_left_button_enabled(
                "Send Again",
                move || can_send_pred.get(),
                move |_| sent_inc.update(|n| *n += 1),
            )
            .build();

        let backend = MockBackend::new(360, 200);
        let mut root = Container::new(360, 200);
        crate::dialogs::show_dialog("Unsent Changes", frame)
            .with_size(320, 140)
            .on_close(move |_, o| seen.borrow_mut().push(o));
        backend.render(&mut root);

        // Disabled initially: clicking Send Again does nothing.
        assert!(backend.click_dialog_button(&mut root, "Send Again"));
        assert_eq!(sent.get(), 0);

        // Enable via tracked Shared state and click again.
        can_send.set(true);
        backend.dispatch(&mut root, &Event::Tick);
        assert!(backend.click_dialog_button(&mut root, "Send Again"));
        assert_eq!(sent.get(), 1);
        assert_eq!(backend.dialogs().len(), 1);

        // Close dismisses rather than accepting.
        assert!(backend.click_dialog_button(&mut root, "Close"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(*outcomes.borrow(), [crate::CloseOutcome::Dismissed]);
    }

    #[test]
    fn long_validation_errors_wrap_and_with_error_line_reserves_slot() {
        let font = include_bytes!("../../tests/fonts/DejaVuSans.ttf").to_vec();
        let backend = MockBackend::new(360, 240)
            .with_sans_font(crate::Font::from_sans_bytes(font).expect("bundled DejaVuSans.ttf"));
        let mut root = Container::new(360, 240);

        let long_msg = "The CalDAV server rejected the credentials: please verify the server address, username, and app-specific password before trying again.";
        let frame = DialogFrame::builder(Label::fit("Account"))
            .on_ok(move |_| Err(long_msg.into()))
            .build();
        let err_label = frame.error.clone();
        crate::dialogs::show_dialog("Account", frame).with_size(280, 180);
        backend.render(&mut root);

        assert_eq!(err_label.bounds().h, ERROR_LINE_H);
        assert!(backend.click_dialog_button(&mut root, "OK"));
        assert!(
            err_label.bounds().h > ERROR_LINE_H,
            "wrapped error should expand beyond one line (got {} px)",
            err_label.bounds().h
        );
        assert!(backend.close_dialog());

        let reserved = DialogFrame::builder(Label::fit("Body"))
            .with_error_line()
            .build();
        let reserved_err = reserved.error.clone();
        crate::dialogs::show_dialog("Reserved", reserved).with_size(280, 160);
        backend.render(&mut root);
        assert!(
            reserved_err.bounds().w > 0 && reserved_err.bounds().h == ERROR_LINE_H,
            "with_error_line mounts the error slot upfront"
        );
    }

    #[test]
    fn typing_in_content_clears_inline_error() {
        let input = TextInput::new(Rect::sized(180, 22))
            .with_text("old")
            .with_select_all(true)
            .shared();
        let input_check = input.clone();
        let frame = DialogFrame::builder(input.clone())
            .on_ok(move |_| {
                if input_check.with(TextInput::text).trim().len() < 4 {
                    Err("Too short.".into())
                } else {
                    Ok(())
                }
            })
            .build();
        let err_label = frame.error.clone();

        let backend = MockBackend::new(320, 160);
        let mut root = Container::new(320, 160);
        crate::dialogs::show_dialog("Rename", frame).with_size(280, 140);
        backend.render(&mut root);

        press_enter(&backend, &mut root);
        assert_eq!(err_label.with(|l| l.text().to_string()), "Too short.");

        // Typing into the pre-selected input replaces "old" and auto-clears the error.
        backend.dispatch(
            &mut root,
            &Event::Char {
                ch: 'A',
                modifiers: Default::default(),
            },
        );
        assert_eq!(input.with(TextInput::text), "A");
        assert_eq!(err_label.with(|l| l.text().to_string()), "");
    }

    #[test]
    fn on_model_change_and_watch_fire_only_when_shared_model_changes() {
        let draft = crate::shared(10_i32);
        let previewed = Rc::new(RefCell::new(Vec::new()));
        let seen = previewed.clone();

        let watched_hits = Rc::new(Cell::new(0_usize));
        let hits = watched_hits.clone();
        let body = crate::widgets::Slider::fit(0, 100)
            .bind(&draft, |v| v)
            .watch(&draft, move |_, _| hits.set(hits.get() + 1));

        let frame = DialogFrame::builder(body)
            .on_model_change(&draft, move |val, cx| {
                seen.borrow_mut().push(*val);
                cx.request_paint();
            })
            .on_submit(crate::clone!(draft, move |_| Ok(draft.get())))
            .build();

        let backend = MockBackend::new(320, 160);
        let mut root = Container::new(320, 160);
        crate::dialogs::show_dialog("Shadow", frame);
        backend.render(&mut root);

        // Does not fire spuriously on open or idle ticks.
        backend.dispatch(&mut root, &Event::Tick);
        assert!(previewed.borrow().is_empty());
        assert_eq!(watched_hits.get(), 0);

        // Updating the model triggers both watchers once.
        draft.set(42);
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(*previewed.borrow(), [42]);
        assert_eq!(watched_hits.get(), 1);

        // Subsequent idle ticks do not re-fire.
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(*previewed.borrow(), [42]);
        assert_eq!(watched_hits.get(), 1);
    }

    #[test]
    fn with_left_submit_delivers_typed_outcome_to_on_accept() {
        #[derive(Debug, PartialEq, Eq)]
        enum EditOutcome {
            Save(&'static str),
            Delete,
        }

        let received = Rc::new(RefCell::new(None::<EditOutcome>));
        let slot = received.clone();
        let frame = DialogFrame::builder(Label::fit("Task"))
            .on_submit(|_| Ok(EditOutcome::Save("saved")))
            .with_left_submit("Delete", |_| Ok(EditOutcome::Delete))
            .build();

        let backend = MockBackend::new(360, 180);
        let mut root = Container::new(360, 180);
        crate::dialogs::show_dialog("Edit Task", frame)
            .with_size(320, 140)
            .on_accept(move |_, outcome| *slot.borrow_mut() = Some(outcome));
        backend.render(&mut root);

        assert!(backend.click_dialog_button(&mut root, "Delete"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(*received.borrow(), Some(EditOutcome::Delete));
    }
}
