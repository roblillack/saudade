//! Standard dialog frame with content, optional validation error line, and
//! an aligned button bar (OK / Cancel, Close, or custom left/right buttons).

use crate::decorator::Decorator;
use crate::event::EventCtx;
use crate::geometry::{Color, Rect};
use crate::shared::Shared;
use crate::widget::Widget;
use crate::widget_ext::WidgetExt;
use crate::widgets::{Align, Button, Column, Container, Label, Row};

const DEFAULT_PADDING: i32 = 14;
const DEFAULT_SPACING: i32 = 8;
const ERROR_COLOR: Color = Color::rgb(192, 0, 0);

type ValidateHandler = Box<dyn FnMut(&mut EventCtx) -> Result<(), String>>;
type ClickAction = Box<dyn FnMut(&mut EventCtx)>;

/// A standard modal body: caller-provided content stacked above an optional
/// inline validation error line and a bottom button bar.
///
/// ```
/// # use saudade::*;
/// let name = TextInput::new(Rect::sized(180, 22)).shared();
/// let name_check = name.clone();
/// let body = DialogFrame::on_ok(
///     Column::new()
///         .with_spacing(6)
///         .add(Label::fit("Name:"))
///         .add(name),
///     move |_| {
///         if name_check.with(TextInput::text).trim().is_empty() {
///             Err("Please enter a name.".into())
///         } else {
///             Ok(())
///         }
///     },
/// );
/// ```
pub struct DialogFrame {
    inner: Column,
    error: Shared<Label>,
    error_mounted: bool,
}

impl DialogFrame {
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

    /// Wrap `content` with a single right-aligned Close (default) button.
    pub fn close(content: impl Widget + 'static) -> Self {
        Self::builder(content)
            .with_ok_label("Close")
            .without_cancel()
            .build()
    }

    /// Start configuring a [`DialogFrame`] around `content`.
    pub fn builder(content: impl Widget + 'static) -> DialogFrameBuilder {
        DialogFrameBuilder {
            content: Box::new(content),
            ok_label: "OK".to_string(),
            cancel_label: Some("Cancel".to_string()),
            padding: DEFAULT_PADDING,
            spacing: DEFAULT_SPACING,
            on_ok: None,
            left_buttons: Vec::new(),
        }
    }

    /// Attach a validation hook to the OK/primary button (re-builds the frame
    /// with the hook wired in). For full button-bar customization, use
    /// [`DialogFrame::builder`].
    pub fn on_ok(
        content: impl Widget + 'static,
        validate: impl FnMut(&mut EventCtx) -> Result<(), String> + 'static,
    ) -> Self {
        Self::builder(content).on_ok(validate).build()
    }

    /// Show or clear the inline error message directly.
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
    }

    /// Clear the inline error message.
    pub fn clear_error(&mut self) {
        self.set_error("");
    }
}

impl Decorator for DialogFrame {
    type Inner = Column;

    fn inner(&self) -> &Column {
        &self.inner
    }

    fn inner_mut(&mut self) -> &mut Column {
        &mut self.inner
    }
}

/// Builder for [`DialogFrame`], allowing custom button labels, an optional
/// left-side action button (such as `"Delete"`), and an [`on_ok`](Self::on_ok)
/// validation hook.
pub struct DialogFrameBuilder {
    content: Box<dyn Widget>,
    ok_label: String,
    cancel_label: Option<String>,
    padding: i32,
    spacing: i32,
    on_ok: Option<ValidateHandler>,
    left_buttons: Vec<(String, ClickAction)>,
}

impl DialogFrameBuilder {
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
    /// `"Delete"` or `"Reset"`).
    pub fn with_left_button(
        mut self,
        label: impl Into<String>,
        on_click: impl FnMut(&mut EventCtx) + 'static,
    ) -> Self {
        self.left_buttons.push((label.into(), Box::new(on_click)));
        self
    }

    /// Run `validate` when the primary button is clicked. On `Ok(())`, the
    /// dialog requests accept ([`EventCtx::request_accept`]); on `Err(msg)`,
    /// `msg` is shown in the inline error line and the dialog stays open.
    pub fn on_ok(
        mut self,
        validate: impl FnMut(&mut EventCtx) -> Result<(), String> + 'static,
    ) -> Self {
        self.on_ok = Some(Box::new(validate));
        self
    }

    /// Finish building the [`DialogFrame`].
    pub fn build(self) -> DialogFrame {
        let error = Label::new(Rect::sized(0, 18), "")
            .with_color(ERROR_COLOR)
            .shared();
        let has_validate = self.on_ok.is_some();

        let mut bar = Row::new()
            .with_spacing(self.spacing)
            .with_align(Align::Center);
        for (label, mut handler) in self.left_buttons {
            bar.push(Button::fit(label).on_click(move |_, cx| handler(cx)));
        }
        bar.push_fill(Container::new(0, 0));

        let ok_err = error.clone();
        let mut validate = self.on_ok;
        let ok = Button::fit(self.ok_label)
            .with_default(true)
            .on_click(move |_, cx| {
                if let Some(f) = validate.as_mut() {
                    match f(cx) {
                        Ok(()) => {
                            ok_err.update(|l| l.set_text(""));
                            cx.request_accept();
                        }
                        Err(msg) => {
                            ok_err.update(move |l| l.set_text(msg));
                        }
                    }
                } else {
                    cx.request_accept();
                }
            });
        bar.push(ok);

        if let Some(cancel_label) = self.cancel_label {
            bar.push(Button::fit(cancel_label).on_click(|_, cx| cx.request_cancel()));
        }

        let mut col = Column::new()
            .with_padding(self.padding)
            .with_spacing(self.spacing);
        col.push_fill_boxed(self.content);
        if has_validate {
            col.push(error.clone());
        }
        col.push(bar);

        DialogFrame {
            inner: col,
            error,
            error_mounted: has_validate,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        assert_eq!(err_label.with(|l| l.text().to_string()), "Name is required.");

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
        assert_eq!(err_label.bounds().w, 0, "not mounted before an error is set");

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
}
