//! Standard dialog frame with content, optional validation error line, and
//! an aligned button bar (OK / Cancel, Close, or custom left/right buttons).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::decorator::Decorator;
use crate::event::{CloseRequest, Event, EventCtx, Ime, Key, NamedKey};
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

enum Submit<T> {
    /// No validation closure; only constructible for `T = ()`.
    Default(fn() -> T),
    /// Validation + value-producing closure; reserves the inline error line.
    Custom(SubmitHandler<T>),
}

enum LeftItem {
    Button(String, ClickAction),
    Action(String, ValidateAction),
    Widget(Box<dyn Widget>),
}

/// A dialog's error line: the label, and whether it changed since the frame
/// last laid it out.
#[derive(Clone)]
struct ErrorLine {
    label: Shared<Label>,
    dirty: Rc<Cell<bool>>,
}

impl ErrorLine {
    fn new() -> Self {
        Self {
            label: Label::new(Rect::sized(0, ERROR_LINE_H), "")
                .with_color(ERROR_COLOR)
                .shared(),
            dirty: Rc::new(Cell::new(false)),
        }
    }

    fn set(&self, msg: String) {
        self.label.update(move |l| l.set_text(msg));
        self.dirty.set(true);
    }

    fn is_empty(&self) -> bool {
        self.label.with(|l| l.text().is_empty())
    }
}

/// A standard dialog body: the content you give it, above an inline error line
/// and a bar of buttons — OK and Cancel, or Close, at the right, and buttons
/// of your own at the left.
///
/// `T` is what the dialog produces when it is accepted — nothing, `()`, by
/// default. [`DialogFrame::submit`] makes one that validates its content and
/// produces a `T`, which [`EventCtx::show_dialog`] hands to
/// [`ModalHandle::on_accept`](crate::ModalHandle::on_accept):
///
/// ```
/// # use saudade::*;
/// #[derive(Clone, Default)]
/// struct Contact { name: String, email: String }
///
/// let draft = shared(Contact::default());
/// let form = Form::new()
///     .row("&Name:", TextInput::fit(24).bind(&draft, |c| &mut c.name))
///     .row("&E-mail:", TextInput::fit(24).bind(&draft, |c| &mut c.email));
/// let frame = DialogFrame::submit(form, clone!(draft, move |_| {
///     let contact = draft.get();
///     if contact.name.trim().is_empty() {
///         return Err("Please enter a name.".into());
///     }
///     Ok(contact)
/// }));
/// dialogs::show_dialog("New Contact", frame).on_accept(|_, contact| {
///     let _ = contact;
/// });
/// ```
///
/// The constructors hand back a [`DialogFrameBuilder`] for the labels and the
/// buttons at the left; [`show_dialog`](crate::dialogs::show_dialog) takes it
/// as it is.
pub struct DialogFrame<T = ()> {
    inner: Column,
    bar: Shared<Row>,
    right_buttons: Option<(Shared<Button>, Shared<Button>)>,
    error: ErrorLine,
    error_mounted: bool,
    padding: i32,
    result: Rc<RefCell<Option<T>>>,
    /// Takes back what the dialog previewed, once it is cancelled — if it
    /// applied anything: see [`DialogFrameBuilder::with_preview`].
    revert: Option<Revert>,
}

impl DialogFrame<()> {
    /// Frame `content` with OK (the default button) and Cancel. OK closes the
    /// dialog as accepted — after [`on_ok`](DialogFrameBuilder::on_ok) has
    /// checked the content, if it has a check — and Cancel as cancelled.
    pub fn ok_cancel(content: impl Widget + 'static) -> DialogFrameBuilder<()> {
        DialogFrameBuilder::new(content, Submit::Default(|| ()))
    }

    /// Frame `content` with a single Close button (the default), which closes
    /// the dialog as dismissed: for a dialog whose controls act as they are
    /// used, such as Preferences.
    pub fn close(content: impl Widget + 'static) -> DialogFrameBuilder<()> {
        let mut builder = Self::ok_cancel(content)
            .with_ok_label("Close")
            .without_cancel();
        builder.dismiss_on_ok = true;
        builder
    }

    /// Frame `content` with OK and Cancel, OK running `submit`: `Ok(value)`
    /// closes the dialog as accepted and hands `value` to
    /// [`ModalHandle::on_accept`](crate::ModalHandle::on_accept); `Err(msg)`
    /// shows `msg` in the error line and keeps the dialog open.
    pub fn submit<T: 'static>(
        content: impl Widget + 'static,
        submit: impl FnMut(&mut EventCtx) -> Result<T, String> + 'static,
    ) -> DialogFrameBuilder<T> {
        DialogFrameBuilder::new(content, Submit::Custom(Box::new(submit)))
    }
}

impl<T> DialogFrame<T> {
    /// Show `msg` in the error line, or clear it with an empty one. Long
    /// messages wrap to the frame's width.
    pub fn set_error(&mut self, msg: impl Into<String>) {
        self.error.set(msg.into());
        self.apply_error();
    }

    /// Clear the error line.
    pub fn clear_error(&mut self) {
        self.set_error("");
    }

    /// Bring the error line up to date with its text: mount it, the first
    /// time there is an error, and size it to the text.
    fn apply_error(&mut self) {
        if !self.error.dirty.replace(false) {
            return;
        }
        if !self.error_mounted && !self.error.is_empty() {
            self.error_mounted = true;
            // Between the content (0) and the button bar (1).
            self.inner.insert(1, self.error.label.clone());
            if self.inner.is_laid_out() {
                let bounds = self.inner.bounds();
                self.inner.layout(bounds);
            }
        }
        self.sync_error_layout();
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
        let target_h = self.error.label.with(|l| {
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
        if self.error.label.with(|l| l.bounds().h != h) {
            self.error.label.update(move |l| {
                let r = l.bounds();
                l.set_rect(Rect::new(r.x, r.y, r.w.max(width), h));
            });
            self.inner.set_child_natural_height(1, h);
        }
    }

    pub(crate) fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        self.result.clone()
    }

    /// Take back what the dialog previewed, if it previewed anything.
    fn revert_preview(&mut self) {
        if let Some((revert, applied)) = self.revert.take()
            && applied.get()
        {
            revert();
        }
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

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        let had_error = self.error_mounted && !self.error.is_empty();
        let content_bounds = self.inner.child(0).map(Widget::bounds);
        self.inner.event(event, ctx);
        if matches!(ctx.close_request, Some(CloseRequest::Cancel)) {
            self.revert_preview();
        }
        // What the content's handlers asked of the dialog through the context.
        if let Some(value) = ctx.accept_value.take() {
            match value.downcast::<T>() {
                Ok(value) => *self.result.borrow_mut() = Some(*value),
                Err(other) => {
                    debug_assert!(
                        false,
                        "request_accept_with: the dialog produces a {}, not this",
                        std::any::type_name::<T>()
                    );
                    ctx.accept_value = Some(other);
                }
            }
        }
        if let Some(msg) = ctx.dialog_error.take() {
            self.error.set(msg);
        }
        if self.error.dirty.get() {
            self.apply_error();
            ctx.request_paint();
        } else if had_error && is_content_edit(event, content_bounds) {
            self.clear_error();
            ctx.request_paint();
        }
    }

    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        self.inner.on_cancel(ctx);
        self.revert_preview();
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

/// Configures a [`DialogFrame`]: the buttons' labels, the buttons at the
/// left of the bar, and when OK is enabled. Made by
/// [`DialogFrame::ok_cancel`], [`DialogFrame::close`] and
/// [`DialogFrame::submit`]; [`show_dialog`](crate::dialogs::show_dialog)
/// takes it as it is, and [`build`](Self::build) makes the frame for anything
/// else.
pub struct DialogFrameBuilder<T = ()> {
    content: Box<dyn Widget>,
    ok_label: String,
    cancel_label: Option<String>,
    dismiss_on_ok: bool,
    padding: i32,
    spacing: i32,
    submit: Submit<T>,
    ok_enabled: Option<EnabledPredicate>,
    left_items: Vec<LeftItem>,
    reserve_error: bool,
    error: ErrorLine,
    result: Rc<RefCell<Option<T>>>,
    preview: Option<Preview>,
}

impl DialogFrameBuilder<()> {
    /// Check the content when OK is pressed: `Ok(())` closes the dialog as
    /// accepted, `Err(msg)` shows `msg` in the error line and keeps it open.
    /// For a dialog that produces a value, see [`DialogFrame::submit`].
    pub fn on_ok(
        mut self,
        validate: impl FnMut(&mut EventCtx) -> Result<(), String> + 'static,
    ) -> Self {
        self.submit = Submit::Custom(Box::new(validate));
        self
    }
}

impl<T: 'static> DialogFrameBuilder<T> {
    fn new(content: impl Widget + 'static, submit: Submit<T>) -> Self {
        Self {
            content: Box::new(content),
            ok_label: "OK".to_string(),
            cancel_label: Some("Cancel".to_string()),
            dismiss_on_ok: false,
            padding: DEFAULT_PADDING,
            spacing: DEFAULT_SPACING,
            submit,
            ok_enabled: None,
            left_items: Vec::new(),
            reserve_error: false,
            error: ErrorLine::new(),
            result: Rc::new(RefCell::new(None)),
            preview: None,
        }
    }

    /// The label of the default button: `"OK"`, or `"Close"`.
    pub fn with_ok_label(mut self, label: impl Into<String>) -> Self {
        self.ok_label = label.into();
        self
    }

    /// The label of the cancel button (`"Cancel"`), shown even where
    /// [`without_cancel`](Self::without_cancel) took it away.
    pub fn with_cancel_label(mut self, label: impl Into<String>) -> Self {
        self.cancel_label = Some(label.into());
        self
    }

    /// No cancel button: Escape and the window's close button still cancel.
    pub fn without_cancel(mut self) -> Self {
        self.cancel_label = None;
        self
    }

    /// The room around the content and the bar (14 logical pixels).
    pub fn with_padding(mut self, padding: i32) -> Self {
        self.padding = padding;
        self
    }

    /// The room between the content, the error line and the bar (8 logical
    /// pixels).
    pub fn with_spacing(mut self, spacing: i32) -> Self {
        self.spacing = spacing;
        self
    }

    /// A button at the left of the bar running `on_click` — `"Reset"`,
    /// `"Attach…"` — which leaves the dialog open unless `on_click` closes it.
    pub fn with_left_button(
        mut self,
        label: impl Into<String>,
        on_click: impl FnMut(&mut EventCtx) + 'static,
    ) -> Self {
        self.left_items
            .push(LeftItem::Button(label.into(), Box::new(on_click)));
        self
    }

    /// A button at the left of the bar that does something and closes the
    /// dialog — `"Delete"` in an editor: `Ok(())` closes it as dismissed,
    /// `Err(msg)` shows `msg` in the error line and keeps it open.
    pub fn with_left_action(
        mut self,
        label: impl Into<String>,
        action: impl FnMut(&mut EventCtx) -> Result<(), String> + 'static,
    ) -> Self {
        self.left_items
            .push(LeftItem::Action(label.into(), Box::new(action)));
        self
    }

    /// Any widget at the left of the bar, after the buttons before it: a
    /// status [`Label`], or a button that is enabled only sometimes
    /// (`Button::fit(..).enabled_when(..)`).
    pub fn with_left_widget(mut self, widget: impl Widget + 'static) -> Self {
        self.left_items.push(LeftItem::Widget(Box::new(widget)));
        self
    }

    /// Enable the default button only while `predicate` says so, asked again
    /// after every event.
    pub fn with_ok_enabled(mut self, predicate: impl FnMut() -> bool + 'static) -> Self {
        self.ok_enabled = Some(Box::new(predicate));
        self
    }

    /// Keep room for the error line from the start, so that an error shown
    /// later doesn't take it from the content. A frame that checks its
    /// content on OK keeps it anyway.
    pub fn with_error_line(mut self) -> Self {
        self.reserve_error = true;
        self
    }

    /// Preview what the dialog edits while it is open: `apply` shows
    /// `model` — on the page, the slide, the document — each time the
    /// dialog's controls change it; and if the dialog is cancelled (Cancel,
    /// Escape or the window's close box), `revert` takes back what was
    /// shown. Accepted, it stays as it was last applied. As the dialog
    /// opens, the model is what is shown already, so nothing is applied —
    /// and a dialog cancelled before anything was applied has nothing to
    /// take back, so `revert` doesn't run.
    ///
    /// ```
    /// # use saudade::*;
    /// # use std::rc::Rc;
    /// # #[derive(Clone, PartialEq)] struct Shadow { blur: f64 }
    /// # struct Slide; impl Slide {
    /// #     fn set_shadow(&self, _: &Shadow) {}
    /// #     fn undo_shadow_change(&self) {}
    /// # }
    /// # let slide = Rc::new(Slide);
    /// let shadow = shared(Shadow { blur: 4.0 });
    /// let form = Form::new().row("&Blur:", NumberInput::fit(5).bind(&shadow, |s| &mut s.blur));
    /// let frame = DialogFrame::ok_cancel(form).with_preview(
    ///     &shadow,
    ///     clone!(slide, move |s| slide.set_shadow(s)),
    ///     clone!(slide, move || slide.undo_shadow_change()),
    /// );
    /// dialogs::show_dialog("Shadow", frame);
    /// ```
    pub fn with_preview<M: 'static>(
        mut self,
        model: &Shared<M>,
        mut apply: impl FnMut(&M) + 'static,
        revert: impl FnOnce() + 'static,
    ) -> Self {
        let (read, version) = (model.clone(), model.clone());
        self.preview = Some(Preview {
            apply: Box::new(move || read.with(|m| apply(m))),
            version: Box::new(move || version.version()),
            revert: Box::new(revert),
        });
        self
    }

    pub(crate) fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        self.result.clone()
    }

    /// Make the [`DialogFrame`].
    pub fn build(self) -> DialogFrame<T> {
        let error = self.error;
        let has_left_action = self
            .left_items
            .iter()
            .any(|item| matches!(item, LeftItem::Action(..)));
        let has_validate =
            self.reserve_error || matches!(self.submit, Submit::Custom(_)) || has_left_action;
        let result = self.result;

        let mut bar = Row::new()
            .with_spacing(self.spacing)
            .with_align(Align::Center);
        for item in self.left_items {
            match item {
                LeftItem::Button(label, mut handler) => {
                    bar.push(Button::fit(label).on_click(move |_, cx| handler(cx)));
                }
                LeftItem::Action(label, mut action) => {
                    let error = error.clone();
                    bar.push(Button::fit(label).on_click(move |_, cx| match action(cx) {
                        Ok(()) => {
                            error.set(String::new());
                            cx.request_dismiss();
                        }
                        Err(msg) => error.set(msg),
                    }));
                }
                LeftItem::Widget(widget) => {
                    bar.push_boxed(widget);
                }
            }
        }
        bar.push_fill(Container::new(0, 0));

        let ok_error = error.clone();
        let ok_result = result.clone();
        let mut submit = self.submit;
        let dismiss_on_ok = self.dismiss_on_ok;
        let mut ok_enabled = self.ok_enabled;
        let initial_enabled = ok_enabled.as_mut().is_none_or(|p| p());
        let ok = Button::fit(self.ok_label)
            .with_default(true)
            .with_enabled(initial_enabled)
            .on_click(move |_, cx| {
                let value = match &mut submit {
                    Submit::Default(make) => make(),
                    Submit::Custom(f) => match f(cx) {
                        Ok(value) => value,
                        Err(msg) => return ok_error.set(msg),
                    },
                };
                if !ok_error.is_empty() {
                    ok_error.set(String::new());
                }
                *ok_result.borrow_mut() = Some(value);
                if dismiss_on_ok {
                    cx.request_dismiss();
                } else {
                    cx.request_accept();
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
        let mut revert = None;
        let content = match self.preview {
            Some(preview) => {
                let applied = Rc::new(std::cell::Cell::new(false));
                revert = Some((preview.revert, applied.clone()));
                let mut inner = Column::new();
                inner.push_fill_boxed(self.content);
                // As it opens, the model is what is shown already.
                let shown = (preview.version)();
                Box::new(Previewing {
                    content: inner,
                    apply: preview.apply,
                    version: preview.version,
                    shown,
                    applied,
                    redraw: Redraw::polling(),
                }) as Box<dyn Widget>
            }
            None => self.content,
        };
        col.push_fill_boxed(content);
        if has_validate {
            col.push(error.label.clone());
        }
        col.push(bar.clone());

        DialogFrame {
            inner: col,
            bar,
            right_buttons,
            error,
            error_mounted: has_validate,
            padding: self.padding,
            result,
            revert,
        }
    }
}

/// What takes back a preview, and whether there is anything to take back.
type Revert = (Box<dyn FnOnce()>, Rc<std::cell::Cell<bool>>);

/// What [`DialogFrameBuilder::with_preview`] was handed.
struct Preview {
    apply: Box<dyn FnMut()>,
    version: Box<dyn Fn() -> u64>,
    revert: Box<dyn FnOnce()>,
}

/// A dialog's content, applying the model it edits as it changes.
struct Previewing {
    content: Column,
    apply: Box<dyn FnMut()>,
    version: Box<dyn Fn() -> u64>,
    /// The model's version as it was last applied, or as it was when the
    /// dialog opened.
    shown: u64,
    /// Whether anything was applied, for Cancel to take back.
    applied: Rc<std::cell::Cell<bool>>,
    redraw: Redraw,
}

impl Decorator for Previewing {
    type Inner = Column;
    fn inner(&self) -> &Column {
        &self.content
    }
    fn inner_mut(&mut self) -> &mut Column {
        &mut self.content
    }
    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }
    fn on_update(&mut self, _ctx: &mut EventCtx) {
        let version = (self.version)();
        if self.shown != version {
            self.shown = version;
            self.applied.set(true);
            (self.apply)();
        }
    }
}

impl<T: 'static> From<DialogFrameBuilder<T>> for DialogFrame<T> {
    fn from(builder: DialogFrameBuilder<T>) -> Self {
        builder.build()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bindings::ValueWidget;
    use crate::event::{Event, Key, NamedKey};
    use crate::mock::MockBackend;
    use crate::widgets::{NumberInput, TextInput};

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
        let frame = DialogFrame::ok_cancel(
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

        let err_label = frame.error.label.clone();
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
        let frame = DialogFrame::ok_cancel(Label::fit("Are you sure?"))
            .build()
            .shared();
        let err_label = frame.with(|f| f.error.label.clone());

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
        crate::dialogs::show_dialog("About", DialogFrame::close(Label::fit("Hello")))
            .on_close(move |_, o| seen.borrow_mut().push(o));
        backend.render(&mut root);

        assert!(backend.click_dialog_button(&mut root, "Close"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(*outcomes.borrow(), [crate::CloseOutcome::Dismissed]);
    }

    #[test]
    fn ok_and_cancel_buttons_match_widths_after_fit() {
        let frame = DialogFrame::ok_cancel(Label::fit("Save changes?"))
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
    fn a_preview_applies_the_model_and_cancel_takes_it_back() {
        use crate::shared::shared;

        let blur = shared(4.0);
        let shown = Rc::new(RefCell::new(Vec::new()));
        let reverted = Rc::new(std::cell::Cell::new(0));
        let open = |blur: &Shared<f64>| {
            let (s, r) = (shown.clone(), reverted.clone());
            let form = NumberInput::fit(5).bind(blur, |b| b);
            let frame = DialogFrame::ok_cancel(form).with_preview(
                blur,
                move |b| s.borrow_mut().push(*b),
                move || r.set(r.get() + 1),
            );
            crate::dialogs::show_dialog("Shadow", frame);
        };
        let backend = MockBackend::new(320, 200);
        let mut root = Container::new(320, 200);

        // Shown as the model changes; as it opens, it is shown already.
        open(&blur);
        backend.render(&mut root);
        assert!(shown.borrow().is_empty());
        blur.set(6.0);
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(*shown.borrow(), [6.0]);

        // Cancel takes it back.
        assert!(backend.click_dialog_button(&mut root, "Cancel"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(reverted.get(), 1);

        // So does Escape…
        open(&blur);
        backend.render(&mut root);
        blur.set(7.0);
        backend.dispatch(&mut root, &Event::Tick);
        backend.cancel_dialog(&mut root);
        assert_eq!(reverted.get(), 2);

        // …but with nothing applied, there is nothing to take back…
        open(&blur);
        backend.render(&mut root);
        backend.cancel_dialog(&mut root);
        assert_eq!(reverted.get(), 2);

        // …and OK keeps it.
        open(&blur);
        backend.render(&mut root);
        blur.set(8.0);
        backend.dispatch(&mut root, &Event::Tick);
        assert!(backend.click_dialog_button(&mut root, "OK"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(reverted.get(), 2);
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
        let frame2 = DialogFrame::submit(Label::fit("Pick"), |_| Ok(Picked("nope".into())));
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

        let frame = DialogFrame::ok_cancel(Label::fit("Item"))
            .with_left_action("Delete", move |_| {
                if allow_check.get() {
                    Ok(())
                } else {
                    Err("Cannot delete right now.".into())
                }
            })
            .build();
        let err_label = frame.error.label.clone();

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

        let frame = DialogFrame::ok_cancel(TextInput::new(Rect::sized(180, 22)))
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
    fn close_frame_takes_a_left_button_enabled_from_a_model_and_dismisses() {
        let can_send = crate::shared(false);
        let sent = crate::shared(0_usize);
        let can_send_pred = can_send.clone();
        let sent_inc = sent.clone();
        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let seen = outcomes.clone();

        let frame = DialogFrame::close(Label::fit("Unsent"))
            .with_left_widget(
                Button::fit("Send Again")
                    .on_click(move |_, _| sent_inc.update(|n| *n += 1))
                    .enabled_when(move || can_send_pred.get()),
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
        let frame = DialogFrame::ok_cancel(Label::fit("Account"))
            .on_ok(move |_| Err(long_msg.into()))
            .build();
        let err_label = frame.error.label.clone();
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

        let reserved = DialogFrame::ok_cancel(Label::fit("Body"))
            .with_error_line()
            .build();
        let reserved_err = reserved.error.label.clone();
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
        let frame = DialogFrame::ok_cancel(input.clone())
            .on_ok(move |_| {
                if input_check.with(TextInput::text).trim().len() < 4 {
                    Err("Too short.".into())
                } else {
                    Ok(())
                }
            })
            .build();
        let err_label = frame.error.label.clone();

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
    fn a_watcher_on_the_content_fires_only_when_the_model_changes() {
        let draft = crate::shared(10_i32);
        let previewed = Rc::new(RefCell::new(Vec::new()));
        let seen = previewed.clone();
        let body = crate::widgets::Slider::fit(0, 100)
            .bind(&draft, |v| v)
            .watch(&draft, move |val, cx| {
                seen.borrow_mut().push(*val);
                cx.request_paint();
            });
        let frame = DialogFrame::submit(body, crate::clone!(draft, move |_| Ok(draft.get())));

        let backend = MockBackend::new(320, 160);
        let mut root = Container::new(320, 160);
        crate::dialogs::show_dialog("Shadow", frame);
        backend.render(&mut root);

        // Does not fire spuriously on open or idle ticks.
        backend.dispatch(&mut root, &Event::Tick);
        assert!(previewed.borrow().is_empty());

        // Updating the model fires it once.
        draft.set(42);
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(*previewed.borrow(), [42]);

        // Subsequent idle ticks do not re-fire.
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(*previewed.borrow(), [42]);
    }

    /// A handler of the content's own accepts the dialog with a value, or
    /// shows an error, through its context — here a list's activation.
    #[test]
    fn a_content_handler_accepts_with_a_value_or_shows_an_error() {
        let received = Rc::new(RefCell::new(None::<usize>));
        let slot = received.clone();
        let list = crate::widgets::List::new(Rect::sized(120, 80))
            .with_items(vec!["one".into(), "bad".into(), "three".into()])
            .on_activate(|list, cx, row| {
                if list.items()[row].label == "bad" {
                    cx.set_dialog_error("Not that one.");
                } else {
                    cx.request_accept_with(row);
                }
            })
            .shared();
        let frame = DialogFrame::submit(list.clone(), |_| Err("Pick a row.".into()));
        let err_label = frame.error.label.clone();
        let backend = MockBackend::new(320, 200);
        let mut root = Container::new(320, 200);
        crate::dialogs::show_dialog("Pick", frame)
            .on_accept(move |_, row| *slot.borrow_mut() = Some(row));
        backend.render(&mut root);

        // Double-click a row of the list: where the dialog lays it out.
        let row_at = |row: i32| {
            let b = list.bounds();
            crate::geometry::Point::new(b.x + 20, b.y + 6 + row * 16 + 8)
        };
        let double_click = |root: &mut Container, row: i32| {
            for _ in 0..2 {
                let (pos, button) = (row_at(row), crate::MouseButton::Left);
                let modifiers = Default::default();
                backend.dispatch(
                    root,
                    &Event::PointerDown {
                        pos,
                        button,
                        modifiers,
                    },
                );
                backend.dispatch(
                    root,
                    &Event::PointerUp {
                        pos,
                        button,
                        modifiers,
                    },
                );
            }
        };
        double_click(&mut root, 1);
        assert_eq!(err_label.with(|l| l.text().to_string()), "Not that one.");
        assert_eq!(backend.dialogs().len(), 1);

        double_click(&mut root, 2);
        assert!(backend.dialogs().is_empty());
        assert_eq!(*received.borrow(), Some(2));
    }
}
