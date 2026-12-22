//! Two-column form layout: aligned mnemonic captions on the left, controls on
//! the right.

use std::cell::RefCell;
use std::rc::Rc;

use crate::decorator::Decorator;
use crate::event::EventCtx;
use crate::geometry::Rect;
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::shared::Shared;
use crate::theme::Theme;
use crate::widget::Widget;
use crate::widget_ext::WidgetExt;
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
    /// The width of the caption column, if set rather than worked out.
    label_width: Option<i32>,
    rows: Vec<FormRow>,
    labels: Vec<Shared<FocusLabel>>,
    spacers: Vec<Shared<Spacer>>,
    notes: Vec<Shared<Label>>,
    groups: Vec<EnabledGroup>,
    /// Polls, so the groups' predicates run after every event: only once the
    /// form has a group.
    redraw: Option<Redraw>,
}

impl Form {
    /// Start an empty two-column form with default row spacing (8 px) and
    /// column gap (10 px).
    pub fn new() -> Self {
        Self {
            inner: Column::new().with_spacing(DEFAULT_ROW_SPACING),
            column_gap: DEFAULT_COLUMN_GAP,
            field_width: None,
            label_width: None,
            rows: Vec::new(),
            labels: Vec::new(),
            spacers: Vec::new(),
            notes: Vec::new(),
            groups: Vec::new(),
            redraw: None,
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

    /// Make the caption column `width` logical pixels wide, rather than as
    /// wide as the widest caption: so that forms one above another line up,
    /// as an inspector's sections do. Make it as wide as the widest
    /// caption among them.
    pub fn with_label_width(mut self, width: i32) -> Self {
        self.label_width = Some(width.max(0));
        self
    }

    /// Set outer padding around the form. Defaults to `0` so a `Form` placed
    /// inside a [`DialogFrame`](crate::DialogFrame) doesn't double up padding.
    pub fn with_padding(mut self, padding: i32) -> Self {
        self.inner.set_padding(padding);
        self
    }

    /// Add a labeled row: a [`FocusLabel`] on the left (supporting `&`
    /// mnemonics) and `control` in the right column — filling it if it has a
    /// use for the width, like a text field or a slider, and as wide as it is
    /// otherwise, like a dropdown or a number: see [`Widget::stretches`],
    /// which a control of the app's own answers for itself.
    /// [`row_parts`](Self::row_parts) says for each control how wide it is.
    ///
    /// ```
    /// # use saudade::*;
    /// let form = Form::new()
    ///     .row("&Name:", TextInput::fit(24))
    ///     .row("&Port:", NumberInput::fit(5));
    /// # let _ = form;
    /// ```
    pub fn row(mut self, label: impl AsRef<str>, control: impl Widget + 'static) -> Self {
        self.push_row(label, control);
        self
    }

    fn push_row(&mut self, label: impl AsRef<str>, control: impl Widget + 'static) {
        self.push_row_aligned(label, control, Align::Center);
    }

    /// Add a labeled row whose `control` — a notes field, a list — takes the
    /// height the other rows leave, its caption at the top: for a form that
    /// fills its window or panel.
    pub fn row_fill(mut self, label: impl AsRef<str>, control: impl Widget + 'static) -> Self {
        self.push_row_fill(label, control);
        self
    }

    fn push_row_fill(&mut self, label: impl AsRef<str>, control: impl Widget + 'static) {
        let caption = FocusLabel::fit(label).shared();
        // The control stretches down the row; the caption stays at its top.
        let row = Row::new()
            .with_spacing(self.column_gap)
            .add(Column::new().add(caption.clone()))
            .add_fill(control)
            .shared();
        self.labels.push(caption.clone());
        self.rows.push(FormRow {
            row: row.clone(),
            label: Some(caption),
            is_note: false,
        });
        self.inner.push_fill(row);
    }

    /// Add a labeled row whose caption is top-aligned beside a tall `control`
    /// (such as a multi-line [`TextEditor`](crate::TextEditor), [`List`](crate::List),
    /// or custom picker grid).
    pub fn row_top(mut self, label: impl AsRef<str>, control: impl Widget + 'static) -> Self {
        self.push_row_top(label, control);
        self
    }

    fn push_row_top(&mut self, label: impl AsRef<str>, control: impl Widget + 'static) {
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
            .add(caption.clone());
        let row = add_control(row, control).shared();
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

    fn push_row_natural(&mut self, label: impl AsRef<str>, control: impl Widget + 'static) {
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

    fn push_row_with(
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

    /// Add a labeled row whose right column holds several `parts` side by
    /// side — X and Y fields, a slider and the number beside it, a group of
    /// toggles and a field — each [filling](Part::fill) what the others
    /// leave, [as wide as it is](Part::natural), or a [fixed](Part::fixed)
    /// width:
    ///
    /// ```
    /// # use saudade::*;
    /// let form = Form::new()
    ///     .row_parts("&Position:", [
    ///         Part::natural(Label::fit("X")),
    ///         Part::fill(NumberInput::fit(5)),
    ///         Part::natural(Label::fit("Y")),
    ///         Part::fill(NumberInput::fit(5)),
    ///     ])
    ///     .row_parts("&Opacity:", [Part::fill(Slider::fit(0, 100)), Part::fixed(NumberInput::fit(3), 48)]);
    /// # let _ = form;
    /// ```
    pub fn row_parts(
        mut self,
        label: impl AsRef<str>,
        parts: impl IntoIterator<Item = Part>,
    ) -> Self {
        let mut row = Row::new()
            .with_spacing(TRAILING_GAP)
            .with_align(Align::Center);
        for part in parts {
            row = match part.size {
                PartSize::Fill => row.add_fill(part.widget),
                PartSize::Natural => row.add(part.widget),
                PartSize::Fixed(width) => row.add_fixed(part.widget, width),
            };
        }
        self.push_row(label, row);
        self
    }

    /// Add a control indented into the right column (e.g. a [`Checkbox`](crate::Checkbox)
    /// or a row of checkboxes), as wide as [`row`](Self::row) makes it.
    pub fn unlabeled(mut self, control: impl Widget + 'static) -> Self {
        self.push_unlabeled(control);
        self
    }

    fn push_unlabeled(&mut self, control: impl Widget + 'static) {
        self.push_unlabeled_inner(control, false);
    }

    fn push_unlabeled_inner(&mut self, control: impl Widget + 'static, is_note: bool) {
        let spacer = Spacer(Rect::sized(0, 0)).shared();
        let row = Row::new()
            .with_spacing(self.column_gap)
            .with_align(Align::Center)
            .add(spacer.clone());
        let row = add_control(row, control).shared();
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

    fn push_note(&mut self, text: impl Into<String>) {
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

    fn push_full_width(&mut self, widget: impl Widget + 'static) {
        self.inner.push(widget);
    }

    /// Add a heading across both columns — `title` beside an etched line —
    /// to start a section of the form's rows under.
    ///
    /// ```
    /// # use saudade::*;
    /// let form = Form::new()
    ///     .section("Start point")
    ///     .row("&X:", NumberInput::fit(5))
    ///     .section("End point")
    ///     .row("X&:", NumberInput::fit(5));
    /// # let _ = form;
    /// ```
    pub fn section(mut self, title: impl Into<String>) -> Self {
        self.push_section(title);
        self
    }

    fn push_section(&mut self, title: impl Into<String>) {
        self.push_full_width(
            Row::new()
                .with_spacing(6)
                .with_align(Align::Center)
                .add(Label::fit(title))
                .add_fill(crate::widgets::Bevel::horizontal()),
        );
    }

    /// Add the rows `build` adds as a group that is enabled while
    /// `predicate` says so, and disabled — captions greyed with their
    /// controls — otherwise. `build` gets the form and hands it back with
    /// the group's rows added; `predicate` runs again after every event.
    ///
    /// ```
    /// # use saudade::*;
    /// let outside = shared(true);
    /// let form = Form::new()
    ///     .row("&Blur:", Slider::fit(0, 40))
    ///     .enabled_group(outside.map(|o| *o), |form| {
    ///         form.row_natural(
    ///             "&Scale:",
    ///             Row::new()
    ///                 .with_spacing(6)
    ///                 .add(NumberInput::fit(5).with_unit("%"))
    ///                 .add(NumberInput::fit(5).with_unit("%")),
    ///         )
    ///         .unlabeled(Checkbox::fit("&Turn with the shape"))
    ///     });
    /// # let _ = form;
    /// ```
    pub fn enabled_group(
        mut self,
        mut predicate: impl FnMut() -> bool + 'static,
        build: impl FnOnce(Form) -> Form,
    ) -> Self {
        let start = self.inner.len();
        self = build(self);
        let rows = start..self.inner.len();
        let enabled = predicate();
        for i in rows.clone() {
            if let Some(row) = self.inner.child_mut(i) {
                row.set_enabled(enabled);
            }
        }
        self.groups.push(EnabledGroup {
            rows,
            predicate: Box::new(predicate),
            enabled,
        });
        self.redraw.get_or_insert_with(Redraw::polling);
        self
    }

    /// Add the rows `build` adds as a group that is shown while `predicate`
    /// says so, and hidden — captions and all, the rows below closing up —
    /// otherwise. `build` gets the form and hands it back with the group's
    /// rows added.
    ///
    /// ```
    /// # use saudade::*;
    /// #[derive(Clone, Copy, PartialEq)]
    /// enum Repeat { Never, Weekly }
    /// let repeat = shared(Repeat::Never);
    /// let form = Form::new()
    ///     .row_natural(
    ///         "&Repeat:",
    ///         Dropdown::fit()
    ///             .with_choices([(Repeat::Never, "Never"), (Repeat::Weekly, "Every week")])
    ///             .bind(&repeat, |r| r),
    ///     )
    ///     .visible_group(repeat.map(|r| *r == Repeat::Weekly), |form| {
    ///         form.row_natural("&Until:", TextInput::fit(10))
    ///     });
    /// # let _ = form;
    /// ```
    pub fn visible_group(
        mut self,
        predicate: impl FnMut() -> bool + 'static,
        build: impl FnOnce(Form) -> Form,
    ) -> Self {
        let start = self.inner.len();
        self = build(self);
        let predicate = Rc::new(RefCell::new(predicate));
        for i in start..self.inner.len() {
            let predicate = predicate.clone();
            self.inner.wrap_child(i, move |row| {
                Box::new(row.visible_when(move || (predicate.borrow_mut())()))
            });
        }
        self
    }
}

/// `row` with `control` added to it, filling what is left if it
/// [stretches](Widget::stretches).
fn add_control(row: Row, control: impl Widget + 'static) -> Row {
    if control.stretches() {
        row.add_fill(control)
    } else {
        row.add(control)
    }
}

/// A widget in a [`Form`] row of [several](Form::row_parts), and how wide
/// it is.
pub struct Part {
    widget: Box<dyn Widget>,
    size: PartSize,
}

enum PartSize {
    Fill,
    Natural,
    Fixed(i32),
}

impl Part {
    /// `widget`, filling what the row's other parts leave, shared alike
    /// with the others that fill.
    pub fn fill(widget: impl Widget + 'static) -> Self {
        Self {
            widget: Box::new(widget),
            size: PartSize::Fill,
        }
    }

    /// `widget`, as wide as it is.
    pub fn natural(widget: impl Widget + 'static) -> Self {
        Self {
            widget: Box::new(widget),
            size: PartSize::Natural,
        }
    }

    /// `widget`, `width` logical pixels wide.
    pub fn fixed(widget: impl Widget + 'static, width: i32) -> Self {
        Self {
            widget: Box::new(widget),
            size: PartSize::Fixed(width),
        }
    }
}

/// Rows of a [`Form`] enabled together: see [`Form::enabled_group`].
struct EnabledGroup {
    /// The rows, as indices of the form's column.
    rows: std::ops::Range<usize>,
    predicate: Box<dyn FnMut() -> bool>,
    /// What they were last set to.
    enabled: bool,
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

    /// A handle of its own only for its groups' sake: the column inside has
    /// one, which the runtime finds through `for_each_child`.
    fn redraw_handle(&self) -> Option<&Redraw> {
        self.redraw.as_ref()
    }

    fn on_update(&mut self, _ctx: &mut EventCtx) {
        for group in &mut self.groups {
            let enabled = (group.predicate)();
            if enabled != group.enabled {
                group.enabled = enabled;
                for i in group.rows.clone() {
                    if let Some(row) = self.inner.child_mut(i) {
                        row.set_enabled(enabled);
                    }
                }
            }
        }
    }

    fn fit(&mut self, painter: &Painter, theme: &Theme) {
        let max_w = self
            .label_width
            .unwrap_or_else(|| self.labels.iter().map(|l| l.bounds().w).max().unwrap_or(0));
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
    use crate::bindings::ValueWidget;
    use crate::event::{Event, Key, Modifiers};
    use crate::mock::MockBackend;
    use crate::widgets::{
        Button, ButtonGroup, Checkbox, Container, DialogFrame, Dropdown, NumberInput, Slider,
        TextInput,
    };

    #[test]
    fn a_fill_row_takes_what_the_others_leave_and_captions_can_be_set_wide() {
        use crate::mock::MockBackend;
        use crate::{Column, TextEditor, TextInput};
        let notes = TextEditor::new(Rect::sized(100, 40)).shared();
        let name = TextInput::new(Rect::sized(100, 20)).shared();
        let mut root = Column::new().add_fill(
            Form::new()
                .with_label_width(80)
                .row("&Name:", name.clone())
                .row_fill("N&otes:", notes.clone()),
        );
        let mock = MockBackend::new(300, 200);
        mock.render(&mut root);
        assert_eq!(notes.bounds().bottom(), 200);
        assert_eq!(name.bounds().x, 80 + DEFAULT_COLUMN_GAP);
    }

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

    /// A row's control says whether it has a use for the whole width, through
    /// whatever it is wrapped in.
    #[test]
    fn a_row_stretches_the_controls_that_have_a_use_for_it() {
        use crate::shared::shared;
        /// A control of the app's own, which stretches unless it says not to.
        struct Own(Rect, bool);
        impl Widget for Own {
            fn bounds(&self) -> Rect {
                self.0
            }
            fn paint(&mut self, _: &mut Painter, _: &Theme) {}
            fn layout(&mut self, bounds: Rect) {
                self.0 = bounds;
            }
            fn stretches(&self) -> bool {
                self.1
            }
        }
        let (text, number) = (shared(String::new()), shared(5u16));
        let name = TextInput::fit(8).bind(&text, |t| t).shared();
        let port = NumberInput::fit(5)
            .typed::<u16>()
            .bind(&number, |n| n)
            .enabled_when(|| true)
            .shared();
        let pick = Dropdown::fit().with_items(["A", "B"]).shared();
        let button = Button::fit("Browse…").shared();
        let wide = Own(Rect::sized(30, 20), true).shared();
        let narrow = Own(Rect::sized(30, 20), false).shared();
        let mut form = Form::new()
            .row("&Name:", name.clone())
            .row("&Port:", port.clone())
            .row("Pi&ck:", pick.clone())
            .unlabeled(button.clone())
            .row("&Wide:", wide.clone())
            .row_top("Na&rrow:", narrow.clone());
        MockBackend::new(400, 240).render(&mut form);
        let right = 400;
        assert_eq!(name.bounds().right(), right);
        assert_eq!(wide.bounds().right(), right);
        assert_eq!(narrow.bounds().w, 30);
        for b in [port.bounds(), pick.bounds(), button.bounds()] {
            assert_eq!(b.x, name.bounds().x);
            assert!(b.right() < right, "{b:?}");
        }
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
            .bind(&draft, |s| &mut s.scale)
            .enabled_when(crate::clone!(draft, move || !draft.with(|s| s.inner)))
            .shared();
        let anchor = Dropdown::fit()
            .with_items(["Top", "Center", "Bottom"])
            .bind(&draft, |s| &mut s.anchor)
            .shared();
        let turn = Checkbox::fit("Turn with the shape")
            .bind(&draft, |s| &mut s.turn)
            .shared();

        let mut form = Form::new()
            .row_natural("&Scale:", scale.clone())
            .enabled_group(
                crate::clone!(draft, move || !draft.with(|s| s.inner)),
                |g| {
                    g.row_natural("A&nchor:", anchor.clone())
                        .unlabeled(turn.clone())
                },
            );

        let backend = MockBackend::new(400, 240);
        backend.render(&mut form);

        // Initially inner == true: all three controls start disabled.
        assert!(!scale.with(|s| s.widget().is_enabled()));
        assert!(!anchor.with(|a| a.widget().is_enabled()));
        assert!(!turn.with(|t| t.widget().is_enabled()));

        // Switching to outside shadow re-enables all three reactively.
        draft.update(|s| s.inner = false);
        backend.dispatch(&mut form, &Event::Tick);
        assert!(scale.with(|s| s.widget().is_enabled()));
        assert!(anchor.with(|a| a.widget().is_enabled()));
        assert!(turn.with(|t| t.widget().is_enabled()));
    }

    /// A group disables whatever its rows hold — a row of two fields, too —
    /// and greys their captions, which then ignore their mnemonics.
    #[test]
    fn an_enabled_group_disables_rows_of_several_controls_and_their_captions() {
        let on = crate::shared::shared(false);
        let x = NumberInput::fit(4).shared();
        let y = NumberInput::fit(4).shared();
        let mut form = Form::new().enabled_group(crate::clone!(on, move || on.get()), |form| {
            form.row_natural("&Scale:", Row::new().add(x.clone()).add(y.clone()))
        });
        let backend = MockBackend::new(300, 100);
        backend.render(&mut form);
        assert!(!x.with(NumberInput::is_enabled) && !y.with(NumberInput::is_enabled));
        assert!(form.labels.iter().all(|l| !l.with(FocusLabel::is_enabled)));
        assert!(
            !Widget::accepts_accelerators(&form),
            "a greyed caption's mnemonic is off"
        );

        on.set(true);
        backend.dispatch(&mut form, &Event::Tick);
        assert!(x.with(NumberInput::is_enabled) && y.with(NumberInput::is_enabled));
        assert!(form.labels.iter().all(|l| l.with(FocusLabel::is_enabled)));
    }

    #[test]
    fn a_form_of_bound_controls_edits_and_submits_a_draft() {
        use crate::shared::shared;

        #[derive(Clone, Debug, PartialEq)]
        struct ContactDraft {
            title: String,
            first_name: String,
            password: String,
            priority: usize,
            kind: usize,
            rating: i32,
            weight: f64,
            favorite: bool,
        }

        let draft = shared(ContactDraft {
            title: "Dr.".into(),
            first_name: "Ada".into(),
            password: "secret".into(),
            priority: 1,
            kind: 0,
            rating: 5,
            weight: 12.5,
            favorite: false,
        });

        let d = &draft;
        let form = Form::new()
            .row("&Title:", TextInput::fit(24).bind(d, |c| &mut c.title))
            .row(
                "&First name:",
                TextInput::fit(24).bind(d, |c| &mut c.first_name),
            )
            .row(
                "&Password:",
                TextInput::fit(24)
                    .with_password(true)
                    .bind(d, |c| &mut c.password),
            )
            .row_natural(
                "&Priority:",
                Dropdown::fit()
                    .with_items(["None", "High", "Low"])
                    .bind(d, |c| &mut c.priority),
            )
            .row_natural(
                "&Kind:",
                ButtonGroup::fit_horizontal()
                    .with_buttons(["Personal", "Work"])
                    .bind(d, |c| &mut c.kind),
            )
            .row("&Rating:", Slider::fit(0, 10).bind(d, |c| &mut c.rating))
            .row_natural("&Weight:", NumberInput::fit(6).bind(d, |c| &mut c.weight))
            .unlabeled(Checkbox::fit("&Favorite").bind(d, |c| &mut c.favorite))
            .note("Saved locally.");

        let received = std::rc::Rc::new(std::cell::RefCell::new(None::<ContactDraft>));
        let slot = received.clone();
        let backend = MockBackend::new(460, 360);
        let mut root = Container::new(460, 360);
        crate::dialogs::show_dialog(
            "Edit Contact",
            DialogFrame::submit(form, crate::clone!(draft, move |_| Ok(draft.get()))),
        )
        .on_accept(move |_, contact| *slot.borrow_mut() = Some(contact));
        backend.render(&mut root);

        // First field ("&Title:") holds focus; type "!" to edit it in place.
        backend.dispatch(
            &mut root,
            &Event::Char {
                ch: '!',
                modifiers: Modifiers::default(),
            },
        );
        // Changes to the model from elsewhere show in the bound controls.
        draft.update(|c| {
            c.first_name = "Grace".into();
            c.favorite = true;
            c.priority = 2;
        });
        backend.dispatch(&mut root, &Event::Tick);

        assert!(backend.click_dialog_button(&mut root, "OK"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(
            *received.borrow(),
            Some(ContactDraft {
                title: "Dr.!".into(),
                first_name: "Grace".into(),
                password: "secret".into(),
                priority: 2,
                kind: 0,
                rating: 5,
                weight: 12.5,
                favorite: true,
            })
        );
    }

    #[test]
    fn a_row_of_parts_fills_around_a_fixed_width() {
        let slider = crate::Slider::fit(0, 100).shared();
        let number = NumberInput::fit(3).shared();
        let mut form = Form::new().with_field_width(200).row_parts(
            "&Opacity:",
            [Part::fill(slider.clone()), Part::fixed(number.clone(), 48)],
        );
        let backend = MockBackend::new(400, 100);
        backend.render(&mut form);
        Widget::layout(&mut form, Rect::new(0, 0, 400, 100));
        assert_eq!(number.bounds().w, 48);
        assert_eq!(slider.bounds().right() + TRAILING_GAP, number.bounds().x);
        // A test reads a control by its row's caption, wrapped or not.
        assert_eq!(
            backend.find(&mut form, "Opacity:", |n: &NumberInput| n.value()),
            Some(0.0)
        );
        assert_eq!(
            backend.find(&mut form, "Opacity:", |_: &crate::Slider| ()),
            Some(())
        );
        assert_eq!(
            backend.find(&mut form, "Nothing:", |_: &NumberInput| ()),
            None
        );
    }
}
