//! The Color dialog, after the Windows 3.1 common dialog of that name, and
//! [`ColorButton`], the swatch that opens it.

use std::cell::RefCell;
use std::rc::Rc;

use crate::bindings::ValueWidget;
use crate::dialogs::DialogContent;
use crate::event::{Event, EventCtx, Key, MouseButton, NamedKey};
use crate::geometry::{Color, Rect};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::shared::shared;
use crate::theme::Theme;
use crate::widget::Widget;
use crate::widget_ext::WidgetExt;
use crate::widgets::{
    Align, Canvas, Column, DialogFrame, FocusLabel, Form, NumberInput, Row, Slider, TextInput,
};

/// The basic colors of the Windows 3.1 Color dialog, row by row.
const BASIC: [u32; 48] = [
    0xFF8080, 0xFFFF80, 0x80FF80, 0x00FF80, 0x80FFFF, 0x0080FF, 0xFF80C0, 0xFF80FF, //
    0xFF0000, 0xFFFF00, 0x80FF00, 0x00FF40, 0x00FFFF, 0x0080C0, 0x8080C0, 0xFF00FF, //
    0x804040, 0xFF8040, 0x00FF00, 0x008080, 0x004080, 0x8080FF, 0x800040, 0xFF0080, //
    0x800000, 0xFF8000, 0x008000, 0x008040, 0x0000FF, 0x0000A0, 0x800080, 0x8000FF, //
    0x400000, 0x804000, 0x004000, 0x004040, 0x000080, 0x000040, 0x400040, 0x400080, //
    0x000000, 0x808000, 0x808040, 0x808080, 0x408080, 0xC0C0C0, 0x404040, 0xFFFFFF,
];

/// The swatches across a row of a grid.
const COLUMNS: usize = 8;
const CELL_W: i32 = 22;
const CELL_H: i32 = 16;
const CELL_GAP: i32 = 4;
/// Room around a grid for the ring around the picked color.
const MARGIN: i32 = 3;

fn opaque(rgb: u32) -> Color {
    Color::rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

/// `c` without its alpha.
fn solid(c: Color) -> Color {
    Color::rgb(c.red(), c.green(), c.blue())
}

/// `c` as `#rrggbb`, its alpha left out.
fn hex(c: Color) -> String {
    format!("#{:02x}{:02x}{:02x}", c.red(), c.green(), c.blue())
}

/// The color `#rrggbb` (or `rrggbb`, or `#rgb`) says, with `alpha`.
fn parse_hex(text: &str, alpha: u8) -> Option<Color> {
    let digits = text.trim().trim_start_matches('#');
    let digits: String = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.to_string(),
        _ => return None,
    };
    let v = u32::from_str_radix(&digits, 16).ok()?;
    Some(Color::argb(alpha, (v >> 16) as u8, (v >> 8) as u8, v as u8))
}

fn channel(c: Color, i: usize) -> u8 {
    [c.red(), c.green(), c.blue()][i]
}

/// `c` with its red, green or blue — `i` 0, 1 or 2 — set to `v`.
fn with_channel(c: Color, i: usize, v: u8) -> Color {
    let mut rgb = [c.red(), c.green(), c.blue()];
    rgb[i] = v;
    Color::argb(c.alpha(), rgb[0], rgb[1], rgb[2])
}

/// The Color dialog: a grid of the basic colors — and one of the app's own,
/// given [`with_custom_colors`](Self::with_custom_colors) — a sample of the
/// color picked, and its red, green and blue as sliders, numbers and a hex
/// code. OK hands back the color picked, its alpha as it came in.
///
/// [`EventCtx::show_color`] opens one; [`EventCtx::show_dialog`] takes one
/// to open it with colors of the app's own:
///
/// ```
/// # use saudade::*;
/// let theme = [Color::rgb(0x13, 0x7C, 0xBD), Color::rgb(0xFF, 0xE3, 0x9F)];
/// let fill = Button::fit("&Fill…").on_click(move |_, cx| {
///     let picker = ColorDialog::new(Color::WHITE).with_custom_colors(theme);
///     cx.show_dialog("Fill Color", picker)
///         .on_accept(|_, color| println!("picked {color:?}"));
/// });
/// # let _ = fill;
/// ```
///
/// [`EventCtx::show_color`]: crate::EventCtx::show_color
/// [`EventCtx::show_dialog`]: crate::EventCtx::show_dialog
pub struct ColorDialog {
    initial: Color,
    custom: Vec<Color>,
    /// Where OK puts the color picked.
    result: Rc<RefCell<Option<Color>>>,
}

impl ColorDialog {
    /// A Color dialog starting out at `initial`.
    pub fn new(initial: Color) -> Self {
        Self {
            initial,
            custom: Vec::new(),
            result: Rc::new(RefCell::new(None)),
        }
    }

    /// Offer `colors` too, in a grid of their own under the basic colors: the
    /// colors of a document's theme, or those picked lately.
    pub fn with_custom_colors(mut self, colors: impl IntoIterator<Item = Color>) -> Self {
        self.custom = colors.into_iter().collect();
        self
    }

    /// The grids and the sample side by side, then the channels and the hex
    /// code: one form, so that each caption's mnemonic reaches its control
    /// from anywhere in the dialog.
    fn frame(self) -> DialogFrame {
        let color = shared(self.initial);
        let grid = |caption: &str, colors: Vec<Color>| {
            Column::new()
                .with_spacing(4)
                .add(FocusLabel::fit(caption))
                .add(Swatches::new(colors).bind(&color, |c| c))
        };
        let mut grids = Column::new()
            .with_spacing(10)
            .add(grid("Basic &colors:", BASIC.map(opaque).to_vec()));
        if !self.custom.is_empty() {
            grids.push(grid("&Custom colors:", self.custom));
        }
        let sample = Column::new()
            .with_spacing(4)
            .add(FocusLabel::fit("Color:"))
            .add(
                Canvas::new(crate::clone!(
                    color,
                    move |p: &mut Painter, _: &Theme, area: Rect| p
                        .fill_rect(area, solid(color.get()))
                ))
                .with_size(80, 64)
                .with_sunken_frame(true)
                .repaint_on_change(),
            );
        let mut form = Form::new().full_width(
            Row::new()
                .with_spacing(14)
                .with_align(Align::Start)
                .add(grids)
                .add(sample),
        );
        for (i, caption) in ["&Red:", "&Green:", "&Blue:"].into_iter().enumerate() {
            let slider = Slider::fit(0, 255).with_step(1).bind_with(
                &color,
                move |c| channel(*c, i).into(),
                move |c, v| *c = with_channel(*c, i, v.clamp(0, 255) as u8),
            );
            let number = NumberInput::fit(3)
                .with_range(0.0, 255.0)
                .with_step(1.0)
                .with_precision(0)
                .bind_with(
                    &color,
                    move |c| channel(*c, i).into(),
                    move |c, v| *c = with_channel(*c, i, v.round().clamp(0.0, 255.0) as u8),
                );
            form.push_row_with(caption, slider, number);
        }
        form.push_row_natural(
            "&Hex:",
            TextInput::fit(7).with_select_all(true).bind_with(
                &color,
                |c| hex(*c),
                |c, text| {
                    if let Some(parsed) = parse_hex(&text, c.alpha()) {
                        *c = parsed;
                    }
                },
            ),
        );
        // What the dialog hands back as it is accepted is the color as it is
        // then: the slot follows it, and is read only on OK.
        let result = self.result;
        *result.borrow_mut() = Some(self.initial);
        let form = form.watch(&color, move |c, _| *result.borrow_mut() = Some(*c));
        DialogFrame::ok_cancel(form).build()
    }
}

impl DialogContent<Color> for ColorDialog {
    fn result_slot(&self) -> Rc<RefCell<Option<Color>>> {
        self.result.clone()
    }

    fn into_widget(self) -> Box<dyn Widget> {
        Box::new(self.frame())
    }
}

type PickHandler = Box<dyn FnMut(&mut EventCtx, &Color)>;

/// A grid of colors to pick one from: a click or the arrow keys pick, and the
/// one picked has a ring around it. Bound to the color the dialog edits.
struct Swatches {
    colors: Vec<Color>,
    /// The color shown as picked — none of the grid's, maybe.
    picked: Color,
    /// The cell the keyboard is on.
    cursor: usize,
    focused: bool,
    enabled: bool,
    rect: Rect,
    on_pick: Vec<PickHandler>,
    redraw: Redraw,
}

impl Swatches {
    fn new(colors: Vec<Color>) -> Self {
        let rows = colors.len().div_ceil(COLUMNS) as i32;
        let w = COLUMNS as i32 * (CELL_W + CELL_GAP) - CELL_GAP + 2 * MARGIN;
        let h = rows * (CELL_H + CELL_GAP) - CELL_GAP + 2 * MARGIN;
        Self {
            colors,
            picked: Color::TRANSPARENT,
            cursor: 0,
            focused: false,
            enabled: true,
            rect: Rect::sized(w, h),
            on_pick: Vec::new(),
            redraw: Redraw::new(),
        }
    }

    fn cell(&self, i: usize) -> Rect {
        let (col, row) = ((i % COLUMNS) as i32, (i / COLUMNS) as i32);
        Rect::new(
            self.rect.x + MARGIN + col * (CELL_W + CELL_GAP),
            self.rect.y + MARGIN + row * (CELL_H + CELL_GAP),
            CELL_W,
            CELL_H,
        )
    }

    fn repaint(&self) {
        self.redraw.request_rect(self.rect);
    }

    /// The user picked cell `i`.
    fn pick(&mut self, i: usize, ctx: &mut EventCtx) {
        let Some(&color) = self.colors.get(i) else {
            return;
        };
        self.cursor = i;
        // The alpha stays as it was: the grid picks the hue.
        let color = Color::argb(
            self.picked.alpha(),
            color.red(),
            color.green(),
            color.blue(),
        );
        self.set_value(color);
        self.repaint();
        for handler in &mut self.on_pick {
            handler(ctx, &color);
        }
        ctx.note_handler_ran();
    }
}

impl ValueWidget for Swatches {
    type Value = Color;

    fn value(&self) -> Color {
        self.picked
    }

    fn set_value(&mut self, color: Color) {
        if color != self.picked {
            self.picked = color;
            if let Some(i) = self.colors.iter().position(|c| solid(*c) == solid(color)) {
                self.cursor = i;
            }
            self.repaint();
        }
    }

    fn on_edit(mut self, handler: impl FnMut(&mut EventCtx, &Color) + 'static) -> Self {
        self.on_pick.push(Box::new(handler));
        self
    }
}

impl Widget for Swatches {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn layout(&mut self, bounds: Rect) {
        self.rect = Rect::new(bounds.x, bounds.y, self.rect.w, self.rect.h);
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        for (i, color) in self.colors.iter().enumerate() {
            let r = self.cell(i);
            let fill = if self.enabled {
                solid(*color)
            } else {
                theme.disabled_text
            };
            painter.fill_rect(r, fill);
            painter.stroke_rect(r, theme.border);
            if solid(*color) == solid(self.picked) {
                painter.stroke_rect(r.inset(-2), theme.text);
            }
        }
        if self.focused && !self.colors.is_empty() {
            painter.focus_rect(self.cell(self.cursor).inset(-3), theme.text);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if !self.enabled {
            return;
        }
        match event {
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            } if self.rect.contains(*pos) => {
                ctx.request_focus();
                if let Some(i) = (0..self.colors.len()).find(|&i| self.cell(i).contains(*pos)) {
                    self.pick(i, ctx);
                }
            }
            Event::KeyDown {
                key: Key::Named(key),
                modifiers,
            } if self.focused && !modifiers.has_command() => {
                let n = self.colors.len();
                let i = self.cursor;
                let to = match key {
                    NamedKey::Left => i.checked_sub(1),
                    NamedKey::Right => Some(i + 1).filter(|&j| j < n),
                    NamedKey::Up => i.checked_sub(COLUMNS),
                    NamedKey::Down => Some(i + COLUMNS).filter(|&j| j < n),
                    NamedKey::Home => Some(0),
                    NamedKey::End => n.checked_sub(1),
                    _ => return,
                };
                if let Some(to) = to {
                    self.pick(to, ctx);
                }
                ctx.consume_event();
            }
            _ => {}
        }
    }

    fn focusable(&self) -> bool {
        self.enabled && !self.colors.is_empty()
    }

    fn set_focused(&mut self, focused: bool) {
        if focused != self.focused {
            self.focused = focused;
            self.repaint();
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        if enabled != self.enabled {
            self.enabled = enabled;
            self.repaint();
        }
    }
}

/// A button whose face is a color: pressing it opens the [`ColorDialog`],
/// and the color picked there is the button's. It binds to a model's color
/// like any other control (see [`ValueWidget`]):
///
/// ```
/// # use saudade::*;
/// #[derive(Clone)]
/// struct Style { fill: Color }
///
/// let style = shared(Style { fill: Color::WHITE });
/// let form = Form::new().row_natural(
///     "&Fill:",
///     ColorButton::new("Fill Color").bind(&style, |s| &mut s.fill),
/// );
/// # let _ = form;
/// ```
pub struct ColorButton {
    /// The color, and who hears of it changing: shared with the Color
    /// dialog's accept handler, which sets it as the dialog closes.
    state: Rc<ButtonState>,
    /// The Color dialog's title.
    title: String,
    custom: Vec<Color>,
    rect: Rect,
    /// A press is held down, inside the button (`true`) or dragged off it.
    pressed: Option<bool>,
    focused: bool,
    enabled: bool,
    redraw: Redraw,
}

struct ButtonState {
    color: std::cell::Cell<Color>,
    on_pick: RefCell<Vec<PickHandler>>,
}

/// The size of a [`ColorButton`].
const BUTTON_W: i32 = 40;
const BUTTON_H: i32 = 22;

impl ColorButton {
    /// A color button whose Color dialog is titled `title`; white until set
    /// otherwise.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            state: Rc::new(ButtonState {
                color: std::cell::Cell::new(Color::WHITE),
                on_pick: RefCell::new(Vec::new()),
            }),
            title: title.into(),
            custom: Vec::new(),
            rect: Rect::sized(BUTTON_W, BUTTON_H),
            pressed: None,
            focused: false,
            enabled: true,
            redraw: Redraw::new(),
        }
    }

    /// Start out showing `color`.
    pub fn with_color(self, color: Color) -> Self {
        self.state.color.set(color);
        self
    }

    /// The colors the Color dialog offers besides the basic ones — see
    /// [`ColorDialog::with_custom_colors`].
    pub fn with_custom_colors(mut self, colors: impl IntoIterator<Item = Color>) -> Self {
        self.custom = colors.into_iter().collect();
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    /// The color the button shows.
    pub fn color(&self) -> Color {
        self.state.color.get()
    }

    /// Show `color`, without telling the [`on_edit`](ValueWidget::on_edit)
    /// handlers.
    pub fn set_color(&mut self, color: Color) {
        if color != self.state.color.replace(color) {
            self.redraw.request();
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        if enabled != self.enabled {
            self.enabled = enabled;
            self.redraw.request();
        }
    }

    /// Open the Color dialog, over whatever is handling the event: the color
    /// picked there is the button's, and its handlers hear of it, as the
    /// dialog closes.
    fn open(&self, ctx: &mut EventCtx) {
        let picker = ColorDialog::new(self.color()).with_custom_colors(self.custom.clone());
        let (state, redraw) = (self.state.clone(), self.redraw.clone());
        ctx.show_dialog(self.title.clone(), picker)
            .on_accept(move |ctx, color| {
                if color != state.color.replace(color) {
                    redraw.request();
                }
                for handler in state.on_pick.borrow_mut().iter_mut() {
                    handler(ctx, &color);
                }
                ctx.note_handler_ran();
            });
    }
}

impl ValueWidget for ColorButton {
    type Value = Color;

    fn value(&self) -> Color {
        self.color()
    }

    fn set_value(&mut self, color: Color) {
        self.set_color(color);
    }

    fn on_edit(self, handler: impl FnMut(&mut EventCtx, &Color) + 'static) -> Self {
        self.state.on_pick.borrow_mut().push(Box::new(handler));
        self
    }
}

impl Widget for ColorButton {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn layout(&mut self, bounds: Rect) {
        if bounds != self.rect {
            self.redraw.request_moved();
        }
        self.rect = bounds;
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        let sunk = self.pressed == Some(true);
        painter.button(self.rect, theme, sunk, false);
        let mut face = self.rect.inset(5);
        if sunk {
            face.x += 1;
            face.y += 1;
        }
        let fill = if self.enabled {
            solid(self.color())
        } else {
            theme.disabled_text
        };
        painter.fill_rect(face, fill);
        painter.stroke_rect(face, theme.border);
        if self.focused && self.enabled {
            painter.focus_rect(self.rect.inset(3), theme.text);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if !self.enabled {
            return;
        }
        match event {
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            } if self.rect.contains(*pos) => {
                self.pressed = Some(true);
                ctx.request_focus();
                ctx.request_paint_rect(self.rect);
            }
            Event::PointerMove { pos } if self.pressed.is_some() => {
                let inside = self.rect.contains(*pos);
                if self.pressed != Some(inside) {
                    self.pressed = Some(inside);
                    ctx.request_paint_rect(self.rect);
                }
            }
            Event::PointerUp {
                button: MouseButton::Left,
                ..
            } if self.pressed.is_some() => {
                let inside = self.pressed == Some(true);
                self.pressed = None;
                ctx.request_paint_rect(self.rect);
                if inside {
                    self.open(ctx);
                }
            }
            Event::KeyUp {
                key: Key::Named(NamedKey::Space | NamedKey::Enter),
                modifiers,
            } if self.focused && !modifiers.has_command() => {
                self.open(ctx);
                ctx.consume_event();
            }
            _ => {}
        }
    }

    fn captures_pointer(&self) -> bool {
        self.pressed.is_some()
    }

    fn focusable(&self) -> bool {
        self.enabled
    }

    fn set_focused(&mut self, focused: bool) {
        if focused != self.focused {
            self.focused = focused;
            self.redraw.request();
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        ColorButton::set_enabled(self, enabled);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Modifiers;
    use crate::mock::MockBackend;
    use crate::widgets::Container;

    fn key(backend: &MockBackend, root: &mut Container, key: NamedKey) {
        let (key, modifiers) = (Key::Named(key), Modifiers::default());
        backend.dispatch(root, &Event::KeyDown { key, modifiers });
        backend.dispatch(root, &Event::KeyUp { key, modifiers });
    }

    fn alt(backend: &MockBackend, root: &mut Container, ch: char) {
        let modifiers = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        backend.dispatch(
            root,
            &Event::KeyDown {
                key: Key::Char(ch),
                modifiers,
            },
        );
    }

    #[test]
    fn hex_codes_read_and_write_with_the_alpha_kept() {
        let c = Color::argb(0x80, 0x12, 0x34, 0x56);
        assert_eq!(hex(c), "#123456");
        assert_eq!(
            parse_hex("#abcdef", 0x80),
            Some(Color::argb(0x80, 0xAB, 0xCD, 0xEF))
        );
        assert_eq!(parse_hex("f00", 0xFF), Some(Color::rgb(0xFF, 0, 0)));
        assert_eq!(parse_hex("#12345", 0xFF), None);
    }

    /// The grid picks with the keyboard, the channels follow, and OK hands
    /// the color back with the alpha it came in with.
    #[test]
    fn the_grid_and_the_channels_pick_one_color() {
        let mut root = Container::new(500, 420);
        let backend = MockBackend::new(500, 420);
        backend.render(&mut root);
        let got = Rc::new(RefCell::new(None));
        let slot = got.clone();
        crate::dialogs::show_dialog(
            "Color",
            ColorDialog::new(Color::argb(0x80, 0xFF, 0x80, 0x80)),
        )
        .on_accept(move |_, c| *slot.borrow_mut() = Some(c));
        backend.render(&mut root);
        assert_eq!(backend.dialogs()[0].title, "Color");

        // To the basic colors, and one right: the yellowish second swatch.
        alt(&backend, &mut root, 'c');
        key(&backend, &mut root, NamedKey::Right);
        // Then the blue channel all the way up.
        alt(&backend, &mut root, 'b');
        key(&backend, &mut root, NamedKey::End);
        assert!(backend.click_dialog_button(&mut root, "OK"));
        assert_eq!(*got.borrow(), Some(Color::argb(0x80, 0xFF, 0xFF, 0xFF)));
    }

    /// A color button opens the dialog, and takes and reports the color
    /// picked there; Cancel leaves it be.
    #[test]
    fn a_color_button_takes_the_color_picked() {
        let fill = crate::shared(Color::rgb(0, 0, 0x80));
        let button = ColorButton::new("Fill Color").bind(&fill, |c| c).shared();
        let mut root = Container::new(500, 420).add(button.clone());
        let backend = MockBackend::new(500, 420);
        backend.render(&mut root);
        root.focus_first();

        key(&backend, &mut root, NamedKey::Space);
        assert_eq!(backend.dialogs()[0].title, "Fill Color");
        backend.cancel_dialog(&mut root);
        assert_eq!(fill.get(), Color::rgb(0, 0, 0x80), "Cancel changes nothing");

        key(&backend, &mut root, NamedKey::Space);
        alt(&backend, &mut root, 'h');
        let select_all = Modifiers {
            control: !cfg!(target_os = "macos"),
            logo: cfg!(target_os = "macos"),
            ..Modifiers::default()
        };
        backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Char('a'),
                modifiers: select_all,
            },
        );
        for ch in "#ff8000".chars() {
            let modifiers = Modifiers::default();
            backend.dispatch(&mut root, &Event::Char { ch, modifiers });
        }
        key(&backend, &mut root, NamedKey::Enter);
        assert!(backend.dialogs().is_empty());
        assert_eq!(fill.get(), Color::rgb(0xFF, 0x80, 0));
        assert_eq!(
            button.with(|b| b.widget().color()),
            Color::rgb(0xFF, 0x80, 0)
        );
    }
}
