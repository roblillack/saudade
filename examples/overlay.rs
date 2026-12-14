//! overlay — cards on the desktop.
//!
//! `WindowConfig::with_overlay` makes the main window a see-through layer over the
//! whole display: only what the widget tree paints shows, and a click anywhere
//! else goes to whatever is beneath. Here that is three cards, which can be
//! dragged about by holding the mouse down on them; Escape on one (or a right
//! click) ends the program.
//!
//! The layer stacks like a window: clicking a card raises all of them above
//! the other windows, clicking another window puts that one on top. Run with
//! `-- --below` to keep them on the desktop, under every window, or with
//! `-- --above` to keep them over every window.

use saudade::{
    App, Color, Event, EventCtx, Key, MouseButton, NamedKey, Painter, Point, Rect, Stacking, Theme,
    Widget, WindowConfig,
};

fn main() {
    let stacking = if std::env::args().any(|a| a == "--above") {
        Stacking::Above
    } else if std::env::args().any(|a| a == "--below") {
        Stacking::Below
    } else {
        Stacking::Normal
    };
    let root = Cards {
        bounds: Rect::new(0, 0, 1, 1),
        cards: vec![
            card(80, 80, Color::rgb(0xff, 0xf5, 0x9d), "Drag me"),
            card(
                320,
                140,
                Color::rgb(0xf8, 0xbb, 0xd0),
                "Click through the gaps",
            ),
            card(
                160,
                300,
                Color::rgb(0xb3, 0xe5, 0xfc),
                "Right click to quit",
            ),
        ],
        drag: None,
    };
    App::new(WindowConfig::new("Overlay").with_overlay(stacking), root).run();
}

fn card(x: i32, y: i32, color: Color, text: &'static str) -> Card {
    Card {
        rect: Rect::new(x, y, 200, 120),
        color,
        text,
    }
}

struct Card {
    rect: Rect,
    color: Color,
    text: &'static str,
}

struct Cards {
    bounds: Rect,
    cards: Vec<Card>,
    /// The card being dragged (always the last, being on top), and where in
    /// it the pointer took hold.
    drag: Option<Point>,
}

impl Widget for Cards {
    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn layout(&mut self, bounds: Rect) {
        self.bounds = bounds;
    }

    fn paint(&mut self, painter: &mut Painter, _theme: &Theme) {
        for card in &self.cards {
            let r = card.rect;
            // A faint shadow: see-through, but still part of the card for the
            // pointer.
            painter.fill_rect(
                Rect::new(r.x + 4, r.y + 4, r.w, r.h),
                Color::argb(0x40, 0, 0, 0),
            );
            painter.fill_rect(r, card.color);
            painter.stroke_rect(r, Color::BLACK);
            painter.text(r.x + 10, r.y + 12, card.text, 13.0, Color::BLACK);
        }
    }

    fn captures_pointer(&self) -> bool {
        self.drag.is_some()
    }

    fn focusable(&self) -> bool {
        true
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        match event {
            Event::PointerDown { pos, button, .. } => {
                let Some(i) = self.cards.iter().rposition(|c| c.rect.contains(*pos)) else {
                    return;
                };
                if *button == MouseButton::Right {
                    ctx.close();
                    return;
                }
                // Bring it to the front, and hold on to it.
                let card = self.cards.remove(i);
                self.drag = Some(Point::new(pos.x - card.rect.x, pos.y - card.rect.y));
                self.cards.push(card);
                ctx.request_focus();
                ctx.request_paint();
            }
            Event::PointerMove { pos } => {
                if let (Some(grip), Some(card)) = (self.drag, self.cards.last_mut()) {
                    card.rect.x = pos.x - grip.x;
                    card.rect.y = pos.y - grip.y;
                    ctx.request_paint();
                }
            }
            Event::PointerUp { .. } => self.drag = None,
            Event::KeyDown {
                key: Key::Named(NamedKey::Escape),
                ..
            } => ctx.close(),
            _ => {}
        }
    }
}
