use crate::event::EventCtx;
use crate::geometry::{Color, Rect};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::shared::{Reads, track};
use crate::theme::Theme;
use crate::widget::Widget;

type TextSource = Box<dyn FnMut() -> String>;

/// A box of text.
///
/// A `Label` occupies a fixed rectangle. Text is laid out from the box's
/// top-left corner and word-wrapped to the box width: explicit `\n`
/// characters start a new line, and any line too wide for the box breaks
/// between words — a single word wider than the box is broken too, rather
/// than cut off (see [`Painter::wrap_text`]). Anything that still extends
/// past the box — horizontally or vertically — is clipped to its bounds, so a
/// label never paints outside the rectangle it was given. Color and size are
/// inherited from the active [`Theme`] unless overridden.
///
/// [`Label::fit`] makes a label as big as its text, for a
/// [`Row`](crate::Row) or [`Column`](crate::Column) to place, and
/// [`with_sunken_frame`](Label::with_sunken_frame) sets it in a sunken frame, the way a read-only
/// field shows a value. A label made [from a closure](Label::from)
/// shows what the closure returns, and keeps showing it as what the closure
/// reads changes.
///
/// A label is transparent by default — handy now that windows can carry a
/// background pattern — but [`with_background`](Label::with_background) fills
/// its rectangle first, giving the text a clean opaque slab to sit on.
///
/// Its setters repaint it, from wherever they are called — another widget's
/// handler, say.
pub struct Label {
    rect: Rect,
    text: String,
    size: Option<f32>,
    color: Option<Color>,
    /// Optional fill painted across `rect` before the text. `None` leaves the
    /// label transparent, so whatever is behind it (a sibling, the window
    /// background pattern) shows through.
    background: Option<Color>,
    /// Set in a sunken frame — see [`with_sunken_frame`](Label::with_sunken_frame).
    sunken: bool,
    /// Sized to its text when [fit](Widget::fit), until it is first laid out.
    fit: bool,
    /// The width a [fit](Widget::fit) label wraps at — see
    /// [`with_wrap_width`](Label::with_wrap_width).
    wrap_width: Option<i32>,
    /// At least this many characters wide and lines tall when fit — see
    /// [`with_chars`](Label::with_chars) and [`with_lines`](Label::with_lines).
    min_chars: usize,
    min_lines: usize,
    /// Where the text comes from, for a label made from a closure, and what
    /// the closure read the last time it ran: `None` before it has.
    source: Option<(TextSource, Option<Reads>)>,
    /// Greyed while disabled, as the text beside a disabled control is.
    enabled: bool,
    redraw: Redraw,
}

/// Room between a [sunken](Label::with_sunken_frame) label's frame and its text, left
/// and right.
const SUNKEN_PAD_X: i32 = 6;
/// Room between a sunken label's frame and its text, above and below.
const SUNKEN_PAD_Y: i32 = 5;

impl Label {
    pub fn new(rect: Rect, text: impl Into<String>) -> Self {
        Self {
            rect,
            text: text.into(),
            size: None,
            color: None,
            background: None,
            sunken: false,
            fit: false,
            wrap_width: None,
            min_chars: 0,
            min_lines: 0,
            source: None,
            enabled: true,
            redraw: Redraw::new(),
        }
    }

    /// A label as big as its text, measured with the fonts and the theme it
    /// is painted with as the window opens (see [`Widget::fit`]): the widest
    /// of its lines across, and as many lines down. A row or column places it;
    /// put in a [`Container`](crate::Container) it sits at the top left.
    ///
    /// ```
    /// # use saudade::*;
    /// let row = Row::new()
    ///     .with_spacing(4)
    ///     .with_align(Align::Center)
    ///     .add(Label::fit("Name:"))
    ///     .add(TextInput::new(Rect::sized(120, 22)));
    /// ```
    ///
    /// The size is measured once. Text set later is wrapped and clipped to it
    /// as in any other label, so a label whose text changes is better built
    /// as big as its longest text with [`new`](Self::new).
    pub fn fit(text: impl Into<String>) -> Self {
        Self {
            fit: true,
            ..Self::new(Rect::sized(0, 0), text)
        }
    }

    /// Wrap the text at `width` logical pixels when the label is
    /// [fit](Self::fit): as wide as its longest wrapped line, and as tall as
    /// the lines — for a paragraph, such as notes, in a [`Form`](crate::Form)
    /// or a message box's [details](crate::dialogs::DialogHandle::with_details).
    /// Without it, a fit label breaks lines only at `\n`.
    ///
    /// ```
    /// # use saudade::*;
    /// let notes = Label::fit("Prefers to be called Countess of Lovelace in letters, \
    ///                         and Ada everywhere else.").with_wrap_width(240);
    /// # let _ = notes;
    /// ```
    pub fn with_wrap_width(mut self, width: i32) -> Self {
        self.wrap_width = Some(width);
        self
    }

    /// Fit at least `chars` characters wide, whatever the text: for a label
    /// whose text changes ([`Label::from`]), which is measured from its
    /// first.
    ///
    /// ```
    /// # use saudade::*;
    /// let status = shared(String::new());
    /// let line = Label::from(status.map(String::clone)).with_chars(40).with_lines(2);
    /// # let _ = line;
    /// ```
    pub fn with_chars(mut self, chars: usize) -> Self {
        self.min_chars = chars;
        self
    }

    /// Fit at least `lines` lines tall, whatever the text: see
    /// [`with_chars`](Self::with_chars).
    pub fn with_lines(mut self, lines: usize) -> Self {
        self.min_lines = lines;
        self
    }

    /// Set the label in a sunken frame, inside its rectangle, the way a
    /// read-only field shows a value: the text a little in from the frame,
    /// and centered up and down.
    pub fn with_sunken_frame(mut self, sunken: bool) -> Self {
        self.sunken = sunken;
        self
    }

    pub fn with_color(mut self, color: Color) -> Self {
        self.color = Some(color);
        self
    }

    pub fn with_size(mut self, size: f32) -> Self {
        self.size = Some(size);
        self
    }

    /// Paint a solid fill across the label's rectangle before the text. Use
    /// this to keep a label legible over a busy background (e.g. a window
    /// background pattern) without wrapping it in a `Container`.
    pub fn with_background(mut self, color: Color) -> Self {
        self.background = Some(color);
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Show `text` instead, repainting the label if it differs.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        if text != self.text {
            self.text = text;
            self.redraw.request();
        }
    }

    /// The text size, or `None` for the theme's.
    pub fn size(&self) -> Option<f32> {
        self.size
    }

    pub fn set_size(&mut self, size: Option<f32>) {
        if size != self.size {
            self.size = size;
            self.redraw.request();
        }
    }

    /// The text color, or `None` for the theme's.
    pub fn color(&self) -> Option<Color> {
        self.color
    }

    pub fn set_color(&mut self, color: Option<Color>) {
        if color != self.color {
            self.color = color;
            self.redraw.request();
        }
    }

    /// Whether the label is enabled — see [`set_enabled`](Self::set_enabled).
    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enable or disable the label: a disabled one is drawn greyed, like the
    /// text beside a disabled control — in a row or a
    /// [`Form`](crate::Form) group that is disabled, say.
    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled != self.enabled {
            self.enabled = enabled;
            self.redraw.request();
        }
    }

    /// The fill behind the text, or `None` for none — see
    /// [`with_background`](Self::with_background).
    pub fn background(&self) -> Option<Color> {
        self.background
    }

    pub fn set_background(&mut self, background: Option<Color>) {
        if background != self.background {
            self.background = background;
            self.redraw.request();
        }
    }

    /// Move the label to `rect`, repainting where it was and where it is.
    pub fn set_rect(&mut self, rect: Rect) {
        if rect != self.rect {
            self.rect = rect;
            self.redraw.request_moved();
        }
    }

    /// How tall the text comes out wrapped to `width`: the height the label
    /// needs to show all of it. A dialog sizes itself around its message with
    /// this.
    pub(crate) fn text_height(&self, painter: &Painter, theme: &Theme, width: i32) -> i32 {
        let size = self.size.unwrap_or(theme.font_size);
        painter.wrap_text(&self.text, size, width).len() as i32 * line_height(painter, size)
    }
}

/// Em height with a little leading; identical for every line, so any sample
/// string gives the same value.
fn line_height(painter: &Painter, size: f32) -> i32 {
    painter.measure_text("", size).h.max(1)
}

/// A label that shows what `text` returns, as big as its first text (see
/// [`Label::fit`]), and that shows it anew once a [`Shared`](crate::Shared)
/// value `text` read has changed — by a handler anywhere in the tree, a timer,
/// a menu item:
///
/// ```
/// # use saudade::*;
/// let count = shared(0);
/// let shown = Label::from(clone!(count, move || format!("{} clicks", count.get())));
/// let button = Button::fit("Click").on_click(clone!(count, move |_, _| {
///     count.update(|c| *c += 1)
/// }));
/// ```
///
/// It is the short way to say
/// `Label::fit(…).update_with(move |label, _| label.set_text(…))` (see
/// [`update_with`](crate::WidgetExt::update_with)), and runs `text` as
/// seldom: only once something it read has changed, or after every event if
/// it reads no `Shared` value. Its size is measured once, from the first text;
/// a label whose text grows wants its room from the row or column that holds
/// it (`add_fixed`, `add_fill`).
impl<F, S> From<F> for Label
where
    F: FnMut() -> S + 'static,
    S: Into<String>,
{
    fn from(mut text: F) -> Self {
        let first = text().into();
        Self {
            source: Some((Box::new(move || text().into()), None)),
            redraw: Redraw::polling(),
            ..Self::fit(first)
        }
    }
}

impl Widget for Label {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn set_enabled(&mut self, enabled: bool) {
        Label::set_enabled(self, enabled);
    }

    fn bounds(&self) -> Rect {
        self.rect
    }

    /// A label made from a closure runs it again once what it read changed.
    fn on_update(&mut self, _ctx: &mut EventCtx) {
        let Some((source, reads)) = self.source.as_mut() else {
            return;
        };
        if reads.as_ref().is_some_and(|r| !r.changed()) {
            return;
        }
        let (text, read) = track(source);
        *reads = Some(read);
        self.set_text(text);
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    /// Adopt the slot a layout container (`Column`, `Row`) hands us, so the
    /// text wraps to and is clipped against that slot. Labels placed at
    /// absolute positions in a `Container` are never laid out and keep the
    /// rectangle they were constructed with.
    fn layout(&mut self, bounds: Rect) {
        self.fit = false;
        self.set_rect(bounds);
    }

    fn fit(&mut self, painter: &Painter, theme: &Theme) {
        if !self.fit {
            return;
        }
        let size = self.size.unwrap_or(theme.font_size);
        let lines: Vec<&str> = match self.wrap_width {
            Some(width) => painter.wrap_text(&self.text, size, width),
            None => self.text.split('\n').collect(),
        };
        let w = lines
            .iter()
            .map(|l| painter.measure_text(l, size).w)
            .max()
            .unwrap_or(0)
            .max(painter.measure_text(&"0".repeat(self.min_chars), size).w);
        let h = lines.len().max(self.min_lines) as i32 * line_height(painter, size);
        let (w, h) = if self.sunken {
            (w + 2 * SUNKEN_PAD_X, h + 2 * SUNKEN_PAD_Y)
        } else {
            (w, h)
        };
        self.rect = Rect::new(self.rect.x, self.rect.y, w, h);
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        if let Some(bg) = self.background {
            painter.fill_rect(self.rect, bg);
        }
        let size = self.size.unwrap_or(theme.font_size);
        let color = if self.enabled {
            self.color.unwrap_or(theme.text)
        } else {
            theme.disabled_text
        };
        let line_height = line_height(painter, size);

        let mut area = self.rect;
        if self.sunken {
            painter.sunken_bevel(self.rect, theme.highlight, theme.shadow);
            area = Rect::new(
                area.x + SUNKEN_PAD_X,
                area.y + 1,
                area.w - 2 * SUNKEN_PAD_X,
                area.h - 2,
            );
        }
        let lines = painter.wrap_text(&self.text, size, area.w);
        let saved = painter.push_clip(area);
        let mut y = area.y;
        if self.sunken {
            y += (area.h - lines.len() as i32 * line_height) / 2;
        }
        for line in lines {
            painter.text(area.x, y, line, size, color);
            y += line_height;
        }
        painter.restore_clip(saved);
    }
}

#[cfg(test)]
mod tests {
    /// A fit label with a wrap width is no wider than that, and as tall as
    /// its lines wrap to.
    #[test]
    fn a_wrap_width_wraps_the_fit() {
        let text = "one two three four five six seven eight nine ten";
        let (mut wrapped, mut single) = (Label::fit(text).with_wrap_width(60), Label::fit(text));
        crate::widget::with_fit_painter(|p, t| {
            wrapped.fit(p, t);
            single.fit(p, t);
        });
        let (w, one) = (wrapped.bounds(), single.bounds());
        assert!(w.w <= 60 && w.w > 0, "{w:?}");
        assert!(w.h >= 3 * one.h, "{w:?} vs {one:?}");
    }

    use crate::mock::MockBackend;
    use crate::*;

    fn click(mock: &MockBackend, root: &mut impl Widget, pos: Point) {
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
            mock.dispatch(root, &event);
        }
    }

    #[test]
    fn a_label_from_a_closure_shows_what_it_returns_once_what_it_read_changed() {
        let count = shared(0);
        let runs = std::rc::Rc::new(std::cell::Cell::new(0));
        let label = Label::from(clone!(count, runs, move || {
            runs.set(runs.get() + 1);
            format!("{} clicks", count.get())
        }))
        .shared();
        let add = Button::new(Rect::new(0, 0, 100, 24), "Add")
            .on_click(clone!(count, move |_, _| count.update(|c| *c += 1)));
        let idle = Button::new(Rect::new(0, 30, 100, 24), "Idle");
        let mut root = Container::new(100, 80)
            .add(add)
            .add(idle)
            .add(label.clone());
        let mock = MockBackend::new(100, 80);
        mock.render(&mut root);
        assert_eq!(label.with(|l| l.text().to_string()), "0 clicks");

        click(&mock, &mut root, Point::new(5, 5));
        assert_eq!(label.with(|l| l.text().to_string()), "1 clicks");

        // A click that changes nothing the closure read leaves it be.
        let before = runs.get();
        click(&mock, &mut root, Point::new(5, 35));
        assert_eq!(runs.get(), before);
        assert_eq!(label.with(|l| l.text().to_string()), "1 clicks");
    }
}
