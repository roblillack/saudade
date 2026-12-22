use crate::event::{Event, EventCtx, Key, MouseButton, NamedKey};
use crate::geometry::Rect;
use crate::include_svg;
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::svg::SvgImage;
use crate::theme::Theme;
use crate::widget::Widget;
use crate::widgets::mnemonic::{ParsedLabel, draw_label_with_mnemonic, parse_label};

type ToggleHandler = Box<dyn FnMut(&mut Checkbox, &mut EventCtx, bool)>;

const BOX_SIZE: i32 = 13;
const LABEL_GAP: i32 = 4;
const FOCUS_PAD_X: i32 = 2;
const FOCUS_PAD_Y: i32 = 1;
/// Lift the label a hair above the box's geometric center so it reads as
/// aligned with the check glyph rather than sitting a touch low.
const LABEL_NUDGE_Y: i32 = 1;

/// The check glyph, baked from SVG at compile time. Its 13-unit viewBox maps
/// 1:1 onto the 13×13 box, and `SvgImage::draw_tinted` re-snaps it crisply at
/// every scale while tinting the placeholder black with the theme's (possibly
/// disabled) text color.
const CHECK: SvgImage = include_svg!("assets/checkbox/check.svg");

/// Win 3.1 checkbox: a 13×13 sunken white box with a check glyph when set,
/// followed by a text label. Click or Space toggles the state; the optional
/// `on_toggle` handler fires with the new value.
pub struct Checkbox {
    rect: Rect,
    label: ParsedLabel,
    checked: bool,
    pressed: bool,
    armed: bool,
    focused: bool,
    enabled: bool,
    fit: bool,
    on_toggle: Option<ToggleHandler>,
    redraw: Redraw,
}

impl Checkbox {
    /// A checkbox at `rect` labeled `label`. An `&` in the label marks the
    /// letter that, with Alt, toggles the box, shown underlined:
    /// `"&Completed"`. `&&` is a literal ampersand.
    pub fn new(rect: Rect, label: impl AsRef<str>) -> Self {
        Self {
            rect,
            label: parse_label(label.as_ref()),
            checked: false,
            pressed: false,
            armed: false,
            focused: false,
            enabled: true,
            fit: false,
            on_toggle: None,
            redraw: Redraw::new(),
        }
    }

    /// A checkbox sized to fit its check box and label when the window or
    /// dialog opens (see [`Widget::fit`]).
    pub fn fit(label: impl AsRef<str>) -> Self {
        Self {
            fit: true,
            ..Self::new(Rect::sized(0, 0), label)
        }
    }

    pub fn with_checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.set_enabled(enabled);
        self
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Enable or disable the checkbox. A disabled checkbox paints greyed, can't
    /// take focus, and ignores clicks and Space.
    pub fn set_enabled(&mut self, enabled: bool) {
        if self.enabled != enabled {
            self.redraw.request();
        }
        self.enabled = enabled;
        if !enabled {
            self.pressed = false;
            self.armed = false;
        }
    }

    /// Call `handler` with the new value whenever the user toggles the box.
    ///
    /// The handler gets the checkbox itself first, to change it with: a clone of
    /// the `Rc` the tree holds it in can't be borrowed while its own handler
    /// runs.
    pub fn on_toggle<F>(mut self, handler: F) -> Self
    where
        F: FnMut(&mut Checkbox, &mut EventCtx, bool) + 'static,
    {
        self.on_toggle = Some(Box::new(handler));
        self
    }

    /// Install or replace the toggle handler after construction — see
    /// [`on_toggle`](Self::on_toggle).
    pub fn set_on_toggle(
        &mut self,
        handler: impl FnMut(&mut Checkbox, &mut EventCtx, bool) + 'static,
    ) {
        self.on_toggle = Some(Box::new(handler));
    }

    /// The label as shown, without its `&` mnemonic marker.
    pub fn label(&self) -> &str {
        &self.label.display
    }

    pub(crate) fn take_on_toggle(&mut self) -> Option<ToggleHandler> {
        self.on_toggle.take()
    }

    pub fn is_checked(&self) -> bool {
        self.checked
    }

    pub fn set_checked(&mut self, checked: bool) {
        if self.checked != checked {
            self.redraw.request();
        }
        self.checked = checked;
    }

    /// Move the checkbox to `rect` — for a layout that reflows, e.g. a control
    /// anchored to the bottom of a resizable window.
    pub fn set_rect(&mut self, rect: Rect) {
        if self.rect != rect {
            self.redraw.request_moved();
        }
        self.rect = rect;
    }

    fn toggle(&mut self, ctx: &mut EventCtx) {
        self.checked = !self.checked;
        ctx.request_paint_rect(self.box_rect());
        if let Some(mut handler) = self.on_toggle.take() {
            handler(self, ctx, self.checked);
            // A handler that set another one in its place keeps that.
            self.on_toggle.get_or_insert(handler);
            ctx.note_handler_ran();
        }
    }

    fn box_rect(&self) -> Rect {
        let y = self.rect.y + (self.rect.h - BOX_SIZE).max(0) / 2;
        Rect::new(self.rect.x, y, BOX_SIZE, BOX_SIZE)
    }
}

impl Widget for Checkbox {
    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    fn set_enabled(&mut self, enabled: bool) {
        Checkbox::set_enabled(self, enabled);
    }

    fn button_label(&self) -> Option<&str> {
        Some(self.label())
    }

    fn bounds(&self) -> Rect {
        self.rect
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    /// The focus rectangle around the label, lifted with it, reaches a little
    /// past the bounds.
    fn paint_bounds(&self) -> Rect {
        self.rect
            .inset(-FOCUS_PAD_X.max(FOCUS_PAD_Y + LABEL_NUDGE_Y))
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        let box_rect = self.box_rect();
        let pressed_visual = self.pressed && self.armed;

        let fg = if self.enabled {
            theme.text
        } else {
            theme.disabled_text
        };
        let box_fill = if pressed_visual {
            theme.face
        } else {
            theme.background
        };

        // 1px black outline around a flat field — enough to stay visible on a
        // white window background without leaning on a sunken bevel. The fill
        // and the outline go in one crisp pass: the outline wants the uniform
        // weight every frame gets, and the inset fill has to be measured off
        // the *same* physical box, so it can't be pulled out to a plain logical
        // call without shifting an edge pixel.
        painter.crisp(box_rect, |p, f| {
            p.fill_rect(f.inside(1), box_fill);
            p.fill_ring(f.ring(0), theme.border, theme.border);
        });
        // The check glyph rides on top as a baked SVG; `draw_tinted` runs its
        // own crisp physical-pixel pass, so it stays out of the box's.
        if self.checked {
            CHECK.draw_tinted(painter, box_rect, fg);
        }

        // Label sits to the right of the box, vertically centered with the
        // widget's bounds and lifted a hair (see `LABEL_NUDGE_Y`).
        let text_size = theme.font_size;
        let measured = painter.measure_text(&self.label.display, text_size);
        let text_x = box_rect.right() + LABEL_GAP;
        let text_y = self.rect.y + ((self.rect.h - measured.h).max(0)) / 2 - LABEL_NUDGE_Y;
        draw_label_with_mnemonic(painter, text_x, text_y, 0, &self.label, text_size, fg);

        if self.focused && self.enabled {
            let focus_rect = Rect::new(
                text_x - FOCUS_PAD_X,
                text_y - FOCUS_PAD_Y,
                measured.w + 2 * FOCUS_PAD_X,
                measured.h + 2 * FOCUS_PAD_Y,
            );
            painter.focus_rect(focus_rect, theme.text);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if !self.enabled {
            return;
        }
        // Everything shows only in the box — its fill sinking and rising, the
        // check coming and going — and repaints just that. A press that takes
        // the focus repaints the rest when the focus moves.
        match event {
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            } if self.rect.contains(*pos) => {
                self.pressed = true;
                self.armed = true;
                ctx.request_focus();
                ctx.request_paint_rect(self.box_rect());
            }
            Event::PointerMove { pos } if self.pressed => {
                let armed_now = self.rect.contains(*pos);
                if armed_now != self.armed {
                    self.armed = armed_now;
                    ctx.request_paint_rect(self.box_rect());
                }
            }
            Event::PointerUp {
                pos,
                button: MouseButton::Left,
                ..
            } if self.pressed => {
                let fire = self.armed && self.rect.contains(*pos);
                self.pressed = false;
                self.armed = false;
                ctx.request_paint_rect(self.box_rect());
                if fire {
                    self.toggle(ctx);
                }
            }
            Event::PointerLeave if self.armed => {
                self.armed = false;
                ctx.request_paint_rect(self.box_rect());
            }
            // Alt with the `&`-marked letter focuses and toggles the box,
            // wherever the focus is. Most backends send it as a `KeyDown`
            // carrying the letter, some as a `Char`.
            Event::KeyDown {
                key: Key::Char(ch),
                modifiers,
            }
            | Event::Char { ch, modifiers }
                if modifiers.mnemonic_alt()
                    && self.label.mnemonic_char == Some(ch.to_ascii_lowercase()) =>
            {
                ctx.request_focus();
                ctx.request_paint_rect(self.paint_bounds());
                self.toggle(ctx);
                // The rest of the keystroke — its text, where a backend types
                // it, and its release — reaches nothing, as for a caption.
                ctx.swallow_key_until_release();
                ctx.consume_event();
            }
            Event::KeyDown { key, modifiers }
                if self.focused
                    && !modifiers.has_command()
                    && matches!(key, Key::Named(NamedKey::Space)) =>
            {
                self.toggle(ctx);
                ctx.consume_event();
            }
            _ => {}
        }
    }

    fn captures_pointer(&self) -> bool {
        self.pressed
    }

    fn focusable(&self) -> bool {
        self.enabled
    }

    /// A checkbox with an `&` mnemonic hears its Alt+letter wherever the
    /// focus is.
    fn accepts_accelerators(&self) -> bool {
        self.enabled && self.label.mnemonic_char.is_some()
    }

    fn set_focused(&mut self, focused: bool) {
        if self.focused != focused {
            self.redraw.request();
        }
        self.focused = focused;
    }

    fn fit(&mut self, painter: &Painter, theme: &Theme) {
        if !self.fit {
            return;
        }
        let measured = painter.measure_text(&self.label.display, theme.font_size);
        let w = BOX_SIZE + LABEL_GAP + measured.w + FOCUS_PAD_X;
        let h = measured.h.max(BOX_SIZE) + 4;
        self.rect = Rect::new(self.rect.x, self.rect.y, w, h);
    }

    fn layout(&mut self, bounds: Rect) {
        self.fit = false;
        if self.rect != bounds {
            self.redraw.request_moved();
        }
        self.rect = bounds;
    }
}
