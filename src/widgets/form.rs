//! Two-column form layout: aligned mnemonic captions on the left, controls on
//! the right.

use std::rc::Rc;

use crate::decorator::Decorator;
use crate::geometry::Rect;
use crate::painter::Painter;
use crate::shared::Shared;
use crate::theme::Theme;
use crate::widget::Widget;
use crate::widget_ext::{Enableable, Updating, WidgetExt};
use crate::widgets::{Align, Column, FocusLabel, Label, Row};

const DEFAULT_ROW_SPACING: i32 = 8;
const DEFAULT_COLUMN_GAP: i32 = 10;
const TRAILING_GAP: i32 = 6;
const DEFAULT_NOTE_WIDTH: i32 = 260;

struct FormRow {
    row: Shared<Row>,
    label: Option<Shared<FocusLabel>>,
    is_note: bool,
}

struct Spacer(Rect);

impl Widget for Spacer {
    fn bounds(&self) -> Rect {
        self.0
    }
    fn paint(&mut self, _painter: &mut Painter, _theme: &Theme) {}
    fn layout(&mut self, bounds: Rect) {
        self.0 = bounds;
    }
}

/// A two-column form layout that pairs `&`-marked mnemonic labels on the left
/// with arbitrary control widgets on the right.
///
/// During [`Widget::fit`], `Form` measures the widest label across all rows and
/// aligns every control column (including [`unlabeled`](Self::unlabeled) and
/// [`note`](Self::note) rows) to the same x-offset — like Qt's `QFormLayout`,
/// with typed local widget handles instead of positional field indices.
///
/// ```
/// # use saudade::*;
/// let link = TextInput::fit(28).shared();
/// let name = TextInput::fit(28).shared();
/// let form = Form::new()
///     .row("&Link:", link.clone())
///     .row("&Name:", name.clone())
///     .note("Leave blank to use the link address.");
/// let frame = DialogFrame::submit(form, clone!(link, name, move |_| {
///     let url = link.with(TextInput::text);
///     if url.trim().is_empty() {
///         Err("Please enter a link.".into())
///     } else {
///         Ok((url, name.with(TextInput::text)))
///     }
/// }));
/// # let _ = frame;
/// ```
pub struct Form {
    inner: Column,
    column_gap: i32,
    field_width: Option<i32>,
    rows: Vec<FormRow>,
    labels: Vec<Shared<FocusLabel>>,
    spacers: Vec<Shared<Spacer>>,
    notes: Vec<Shared<Label>>,
}

impl Form {
    /// Start an empty two-column form with default row spacing (8 px) and
    /// column gap (10 px).
    pub fn new() -> Self {
        Self {
            inner: Column::new().with_spacing(DEFAULT_ROW_SPACING),
            column_gap: DEFAULT_COLUMN_GAP,
            field_width: None,
            rows: Vec::new(),
            labels: Vec::new(),
            spacers: Vec::new(),
            notes: Vec::new(),
        }
    }

    /// Set the vertical spacing between rows in logical pixels.
    pub fn with_spacing(mut self, spacing: i32) -> Self {
        self.inner.set_spacing(spacing);
        self
    }

    /// Set the horizontal gap between the label column and the control column.
    pub fn with_column_gap(mut self, gap: i32) -> Self {
        self.column_gap = gap;
        for entry in &self.rows {
            entry.row.update(move |r| r.set_spacing(gap));
        }
        self
    }

    /// Set the maximum wrapping width for [`note`](Self::note) rows in logical
    /// pixels. When unset, notes wrap to the widest control in the form (at
    /// least 260 px).
    pub fn with_field_width(mut self, width: i32) -> Self {
        self.field_width = Some(width.max(1));
        self
    }

    /// Set outer padding around the form. Defaults to `0` so a `Form` placed
    /// inside a [`DialogFrame`](crate::DialogFrame) doesn't double up padding.
    pub fn with_padding(mut self, padding: i32) -> Self {
        self.inner.set_padding(padding);
        self
    }

    /// Add a labeled row: a [`FocusLabel`] on the left (supporting `&`
    /// mnemonics) and `control` filling the right column.
    pub fn row(mut self, label: impl AsRef<str>, control: impl Widget + 'static) -> Self {
        self.push_row(label, control);
        self
    }

    /// Append a labeled row — convenient when adding rows conditionally.
    pub fn push_row(&mut self, label: impl AsRef<str>, control: impl Widget + 'static) {
        self.push_row_aligned(label, control, Align::Center);
    }

    /// Add a labeled row whose caption is top-aligned beside a tall `control`
    /// (such as a multi-line [`TextEditor`](crate::TextEditor), [`List`](crate::List),
    /// or custom picker grid).
    pub fn row_top(mut self, label: impl AsRef<str>, control: impl Widget + 'static) -> Self {
        self.push_row_top(label, control);
        self
    }

    /// Append a top-aligned labeled row.
    pub fn push_row_top(&mut self, label: impl AsRef<str>, control: impl Widget + 'static) {
        self.push_row_aligned(label, control, Align::Start);
    }

    fn push_row_aligned(
        &mut self,
        label: impl AsRef<str>,
        control: impl Widget + 'static,
        align: Align,
    ) {
        let caption = FocusLabel::fit(label).shared();
        let row = Row::new()
            .with_spacing(self.column_gap)
            .with_align(align)
            .add(caption.clone())
            .add_fill(control)
            .shared();
        self.labels.push(caption.clone());
        self.rows.push(FormRow {
            row: row.clone(),
            label: Some(caption),
            is_note: false,
        });
        self.inner.push(row);
    }

    /// Add a labeled row whose `control` keeps its natural width instead of
    /// stretching across the right column — e.g. a date, time, or numeric
    /// input or a short dropdown.
    pub fn row_natural(mut self, label: impl AsRef<str>, control: impl Widget + 'static) -> Self {
        self.push_row_natural(label, control);
        self
    }

    /// Append a labeled row whose `control` keeps its natural width.
    pub fn push_row_natural(&mut self, label: impl AsRef<str>, control: impl Widget + 'static) {
        let natural = Row::new()
            .with_align(Align::Center)
            .add(control)
            .add_fill(Spacer(Rect::sized(0, 0)));
        self.push_row(label, natural);
    }

    /// Add a labeled row whose right column holds `control` (filling) beside a
    /// natural-sized `trailing` widget (such as a `"…"` button or unit label).
    pub fn row_with(
        mut self,
        label: impl AsRef<str>,
        control: impl Widget + 'static,
        trailing: impl Widget + 'static,
    ) -> Self {
        self.push_row_with(label, control, trailing);
        self
    }

    /// Append a labeled row with a trailing widget beside `control`.
    pub fn push_row_with(
        &mut self,
        label: impl AsRef<str>,
        control: impl Widget + 'static,
        trailing: impl Widget + 'static,
    ) {
        let pair = Row::new()
            .with_spacing(TRAILING_GAP)
            .with_align(Align::Center)
            .add_fill(control)
            .add(trailing);
        self.push_row(label, pair);
    }

    /// Add a control indented into the right column (e.g. a [`Checkbox`](crate::Checkbox)
    /// or a row of checkboxes).
    pub fn unlabeled(mut self, control: impl Widget + 'static) -> Self {
        self.push_unlabeled(control);
        self
    }

    /// Append an indented control in the right column.
    pub fn push_unlabeled(&mut self, control: impl Widget + 'static) {
        self.push_unlabeled_inner(control, false);
    }

    fn push_unlabeled_inner(&mut self, control: impl Widget + 'static, is_note: bool) {
        let spacer = Spacer(Rect::sized(0, 0)).shared();
        let row = Row::new()
            .with_spacing(self.column_gap)
            .with_align(Align::Center)
            .add(spacer.clone())
            .add_fill(control)
            .shared();
        self.spacers.push(spacer);
        self.rows.push(FormRow {
            row: row.clone(),
            label: None,
            is_note,
        });
        self.inner.push(row);
    }

    /// Add muted helper text indented into the right column, wrapped to the
    /// control column's width.
    pub fn note(mut self, text: impl Into<String>) -> Self {
        self.push_note(text);
        self
    }

    /// Append muted helper text indented into the right column, wrapped to the
    /// control column's width.
    pub fn push_note(&mut self, text: impl Into<String>) {
        let label = Label::fit(text).shared();
        self.notes.push(label.clone());
        self.push_unlabeled_inner(label, true);
    }

    /// Add a widget spanning both columns (such as a [`Bevel`](crate::Bevel)
    /// divider or banner).
    pub fn full_width(mut self, widget: impl Widget + 'static) -> Self {
        self.push_full_width(widget);
        self
    }

    /// Append a widget spanning both columns.
    pub fn push_full_width(&mut self, widget: impl Widget + 'static) {
        self.inner.push(widget);
    }

    /// Add a group of rows whose controls share a reactive `predicate` for
    /// their enabled state (via [`Enableable::enabled_when`]).
    ///
    /// ```
    /// # use saudade::*;
    /// let outside = shared(true);
    /// let form = Form::new().enabled_group(clone!(outside, move || outside.get()), |g| {
    ///     g.row_natural("&Scale:", NumberInput::fit(5).with_unit("%"))
    ///         .unlabeled(Checkbox::fit("Turn with the shape"));
    /// });
    /// # let _ = form;
    /// ```
    pub fn enabled_group(
        mut self,
        predicate: impl Fn() -> bool + 'static,
        build: impl FnOnce(&mut EnabledFormGroup<'_>),
    ) -> Self {
        self.push_enabled_group(predicate, build);
        self
    }

    /// Append a group of rows whose controls share a reactive `predicate` for
    /// their enabled state.
    pub fn push_enabled_group(
        &mut self,
        predicate: impl Fn() -> bool + 'static,
        build: impl FnOnce(&mut EnabledFormGroup<'_>),
    ) {
        let mut group = EnabledFormGroup {
            form: self,
            predicate: Rc::new(predicate),
        };
        build(&mut group);
    }
}

/// Scoped builder passed to [`Form::enabled_group`] / [`Form::push_enabled_group`]
/// that wraps each added [`Enableable`] control with the group's shared
/// predicate.
pub struct EnabledFormGroup<'a> {
    form: &'a mut Form,
    predicate: Rc<dyn Fn() -> bool>,
}

impl EnabledFormGroup<'_> {
    fn wrap<W: Enableable>(&self, control: W) -> Updating<W> {
        let pred = self.predicate.clone();
        control.enabled_when(move || pred())
    }

    /// Add a labeled row with `control` enabled according to the group's predicate.
    pub fn row(&mut self, label: impl AsRef<str>, control: impl Enableable) -> &mut Self {
        let wrapped = self.wrap(control);
        self.form.push_row(label, wrapped);
        self
    }

    /// Add a natural-width labeled row with `control` enabled according to the group's predicate.
    pub fn row_natural(&mut self, label: impl AsRef<str>, control: impl Enableable) -> &mut Self {
        let wrapped = self.wrap(control);
        self.form.push_row_natural(label, wrapped);
        self
    }

    /// Add a top-aligned labeled row with `control` enabled according to the group's predicate.
    pub fn row_top(&mut self, label: impl AsRef<str>, control: impl Enableable) -> &mut Self {
        let wrapped = self.wrap(control);
        self.form.push_row_top(label, wrapped);
        self
    }

    /// Add a labeled row with a trailing widget, both enabled according to the group's predicate.
    pub fn row_with(
        &mut self,
        label: impl AsRef<str>,
        control: impl Enableable,
        trailing: impl Enableable,
    ) -> &mut Self {
        let control = self.wrap(control);
        let trailing = self.wrap(trailing);
        self.form.push_row_with(label, control, trailing);
        self
    }

    /// Add an unlabeled control indented into the right column, enabled according to the group's predicate.
    pub fn unlabeled(&mut self, control: impl Enableable) -> &mut Self {
        let wrapped = self.wrap(control);
        self.form.push_unlabeled(wrapped);
        self
    }

    /// Add a muted helper note indented into the right column.
    pub fn note(&mut self, text: impl Into<String>) -> &mut Self {
        self.form.push_note(text);
        self
    }

    /// Add a widget spanning both columns.
    pub fn full_width(&mut self, widget: impl Widget + 'static) -> &mut Self {
        self.form.push_full_width(widget);
        self
    }
}

impl Default for Form {
    fn default() -> Self {
        Self::new()
    }
}

impl Decorator for Form {
    type Inner = Column;

    fn inner(&self) -> &Column {
        &self.inner
    }

    fn inner_mut(&mut self) -> &mut Column {
        &mut self.inner
    }

    fn fit(&mut self, painter: &Painter, theme: &Theme) {
        let max_w = self.labels.iter().map(|l| l.bounds().w).max().unwrap_or(0);
        let max_control_w = self
            .rows
            .iter()
            .filter(|entry| !entry.is_note)
            .map(|entry| {
                let left_w = entry.label.as_ref().map_or(0, |l| l.bounds().w);
                (entry.row.bounds().w - left_w - self.column_gap).max(0)
            })
            .max()
            .unwrap_or(0);
        let wrap_w = self
            .field_width
            .unwrap_or_else(|| max_control_w.max(DEFAULT_NOTE_WIDTH));

        for label in &self.labels {
            label.update(move |l| {
                let b = l.bounds();
                l.rect = Rect::new(b.x, b.y, max_w, b.h);
            });
        }
        for spacer in &self.spacers {
            spacer.update(move |s| s.0 = Rect::sized(max_w, 0));
        }
        let muted = theme.disabled_text;
        for note in &self.notes {
            let rect = note.with(|l| {
                let b = l.bounds();
                let w = b.w.min(wrap_w).max(1);
                let h = l.text_height(painter, theme, w);
                Rect::new(b.x, b.y, w, h)
            });
            note.update(move |l| {
                l.set_color(Some(muted));
                l.set_rect(rect);
            });
        }
        for entry in &mut self.rows {
            entry.row.for_each_child(&mut |r| r.fit(painter, theme));
        }
        self.inner.fit(painter, theme);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Event, Key, Modifiers};
    use crate::mock::MockBackend;
    use crate::widgets::{Button, Checkbox, Container, DialogFrame, TextInput};

    #[test]
    fn form_aligns_controls_and_unlabeled_rows_to_widest_label() {
        let font = include_bytes!("../../tests/fonts/DejaVuSans.ttf").to_vec();
        let backend = MockBackend::new(420, 260)
            .with_sans_font(crate::Font::from_sans_bytes(font).expect("bundled DejaVuSans.ttf"));

        let short = TextInput::fit(16).shared();
        let long = TextInput::fit(16).shared();
        let extra = Button::fit("…").shared();
        let check = Checkbox::fit("Private").shared();

        let mut form = Form::new()
            .row("&ID:", short.clone())
            .row_with("&Description:", long.clone(), extra.clone())
            .unlabeled(check.clone())
            .note("Shown in tooltips.");

        backend.render(&mut form);

        assert_eq!(short.bounds().x, long.bounds().x);
        assert_eq!(short.bounds().x, check.bounds().x);
        assert!(short.bounds().x > 40, "indented past widest label");
        assert!(
            extra.bounds().x > long.bounds().x,
            "trailing widget sits to the right of its control"
        );
    }

    #[test]
    fn form_mnemonics_move_focus_between_rows_inside_dialog_frame() {
        let font = include_bytes!("../../tests/fonts/DejaVuSans.ttf").to_vec();
        let backend = MockBackend::new(420, 260)
            .with_sans_font(crate::Font::from_sans_bytes(font).expect("bundled DejaVuSans.ttf"));

        let first = TextInput::fit(16).shared();
        let second = TextInput::fit(16).shared();
        let form = Form::new()
            .row("&First:", first.clone())
            .row("&Second:", second.clone());
        let frame = DialogFrame::ok_cancel(form);

        let mut root = Container::new(420, 260);
        crate::dialogs::show_dialog("Test", frame);
        backend.render(&mut root);

        assert!(first.with(TextInput::is_focused));
        assert!(!second.with(TextInput::is_focused));

        // Alt+S jumps focus straight to the second row's input.
        backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Char('s'),
                modifiers: Modifiers {
                    alt: true,
                    ..Modifiers::default()
                },
            },
        );
        assert!(!first.with(TextInput::is_focused));
        assert!(second.with(TextInput::is_focused));
    }

    #[test]
    fn form_note_wraps_long_text_and_row_natural_keeps_control_width() {
        let font = include_bytes!("../../tests/fonts/DejaVuSans.ttf").to_vec();
        let backend = MockBackend::new(600, 300)
            .with_sans_font(crate::Font::from_sans_bytes(font).expect("bundled DejaVuSans.ttf"));

        let wide = TextInput::fit(28).shared();
        let narrow = TextInput::fit(8).shared();
        let paragraph = "Your web browser opens to sign in and grant read and write access. \
                         Enter the OAuth client details created in the cloud console below.";

        let mut form = Form::new()
            .row("&Client ID:", wide.clone())
            .row_natural("&Port:", narrow.clone())
            .note(paragraph);

        let note = form.notes[0].clone();
        crate::widget::fit_with_system_fonts(&mut form);
        let natural = Widget::bounds(&form);
        assert!(
            natural.w < 460,
            "long note must wrap rather than blowing out dialog width (got {} px)",
            natural.w
        );
        assert!(
            note.bounds().h >= 30,
            "wrapped paragraph should span multiple lines (got {} px)",
            note.bounds().h
        );

        backend.render(&mut form);
        assert!(
            narrow.bounds().w < wide.bounds().w,
            "row_natural keeps narrow control ({}) smaller than filling row ({})",
            narrow.bounds().w,
            wide.bounds().w
        );
    }

    #[test]
    fn form_hosts_fitted_checkbox_number_input_button_group_and_bevel() {
        use crate::widgets::{Bevel, ButtonGroup, NumberInput};

        let font = include_bytes!("../../tests/fonts/DejaVuSans.ttf").to_vec();
        let backend = MockBackend::new(440, 260)
            .with_sans_font(crate::Font::from_sans_bytes(font).expect("bundled DejaVuSans.ttf"));

        let num = NumberInput::fit(5).with_unit("px").shared();
        let group = ButtonGroup::fit_horizontal()
            .with_buttons(["Outer", "Inner"])
            .shared();
        let check = Checkbox::fit("Turn with the shape").shared();
        let divider = Bevel::horizontal().shared();

        let mut form = Form::new()
            .row_natural("&Blur:", num.clone())
            .row_natural("&Kind:", group.clone())
            .full_width(divider.clone())
            .unlabeled(check.clone());

        backend.render(&mut form);

        assert!(num.bounds().w > 40 && num.bounds().h >= 22);
        assert!(group.bounds().w > 60 && group.bounds().h >= 24);
        assert!(check.bounds().w > 80 && check.bounds().h >= 17);
        assert_eq!(divider.bounds().h, 2);
        assert!(divider.bounds().w > 100);
    }

    #[test]
    fn row_top_aligns_caption_to_top_of_tall_control() {
        let font = include_bytes!("../../tests/fonts/DejaVuSans.ttf").to_vec();
        let backend = MockBackend::new(400, 260)
            .with_sans_font(crate::Font::from_sans_bytes(font).expect("bundled DejaVuSans.ttf"));

        let tall = Container::new(180, 96).shared();
        let mut form = Form::new().row_top("&Notes:", tall.clone());
        let caption = form.labels[0].clone();

        backend.render(&mut form);

        assert_eq!(
            caption.bounds().y,
            tall.bounds().y,
            "top-aligned label starts flush with the top of a tall control"
        );
    }

    #[test]
    fn enabled_when_and_enabled_group_compose_with_bind() {
        use crate::shared::shared;
        use crate::widgets::{Dropdown, NumberInput};

        #[derive(Clone)]
        struct ShadowDraft {
            inner: bool,
            scale: f64,
            anchor: usize,
            turn: bool,
        }

        let draft = shared(ShadowDraft {
            inner: true,
            scale: 100.0,
            anchor: 1,
            turn: true,
        });

        let scale = NumberInput::fit(5)
            .bind(&draft, |s| s.scale, |s, v| s.scale = v)
            .enabled_when(crate::clone!(draft, move || !draft.with(|s| s.inner)))
            .shared();
        let anchor = Dropdown::fit()
            .with_items(["Top", "Center", "Bottom"])
            .bind(&draft, |s| s.anchor, |s, i| s.anchor = i)
            .shared();
        let turn = Checkbox::fit("Turn with the shape")
            .bind(&draft, |s| s.turn, |s, v| s.turn = v)
            .shared();

        let mut form = Form::new()
            .row_natural("&Scale:", scale.clone())
            .enabled_group(
                crate::clone!(draft, move || !draft.with(|s| s.inner)),
                |g| {
                    g.row_natural("A&nchor:", anchor.clone())
                        .unlabeled(turn.clone());
                },
            );

        let backend = MockBackend::new(400, 240);
        backend.render(&mut form);

        // Initially inner == true: all three controls start disabled.
        assert!(!scale.with(|s| s.widget().widget().is_enabled()));
        assert!(!anchor.with(|a| a.widget().is_enabled()));
        assert!(!turn.with(|t| t.widget().is_enabled()));

        // Switching to outside shadow re-enables all three reactively.
        draft.update(|s| s.inner = false);
        backend.dispatch(&mut form, &Event::Tick);
        assert!(scale.with(|s| s.widget().widget().is_enabled()));
        assert!(anchor.with(|a| a.widget().is_enabled()));
        assert!(turn.with(|t| t.widget().is_enabled()));
    }
}
