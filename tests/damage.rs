//! Repainting only what changed: after every event, a window repainted in
//! part — the damage the widgets reported, over the last frame — must look
//! exactly like one painted from scratch. A widget whose damage misses
//! something it changed leaves stale pixels behind and fails here.

#[allow(dead_code)] // Only the fonts are wanted here.
mod common;

use saudade::mock::{MockBackend, Snapshot};
use saudade::{
    Button, Color, Container, Damage, Event, EventCtx, Key, Label, Modifiers, MouseButton,
    NamedKey, Painter, Point, Rect, TextEditor, TextInput, Theme, Widget,
};

const W: i32 = 320;
const H: i32 = 220;
const FIELD: Rect = Rect::new(10, 10, 140, 22);
const EDITOR: Rect = Rect::new(10, 40, 200, 100);
const BUTTON: Rect = Rect::new(10, 150, 80, 24);
const LABEL: Rect = Rect::new(100, 154, 120, 16);

fn window() -> Container {
    Container::new(W, H)
        .add(TextInput::new(FIELD).with_text("hello"))
        .add(TextEditor::new(EDITOR).with_text("first line\nsecond line\nthird"))
        .add(Button::new(BUTTON, "OK"))
        .add(Label::new(LABEL, "A label"))
}

fn backend(scale: f32) -> MockBackend {
    MockBackend::new(W, H)
        .with_scale(scale)
        .with_sans_font(common::sans_font())
        .with_mono_font(common::mono_font())
}

fn at(rect: Rect) -> Point {
    Point::new(rect.x + rect.w / 2, rect.y + rect.h / 2)
}

fn mods() -> Modifiers {
    Modifiers::default()
}

fn down(pos: Point) -> Event {
    Event::PointerDown {
        pos,
        button: MouseButton::Left,
        modifiers: mods(),
    }
}

fn up(pos: Point) -> Event {
    Event::PointerUp {
        pos,
        button: MouseButton::Left,
        modifiers: mods(),
    }
}

fn key(k: NamedKey) -> Event {
    Event::KeyDown {
        key: Key::Named(k),
        modifiers: mods(),
    }
}

fn char(ch: char) -> Event {
    Event::Char {
        ch,
        modifiers: mods(),
    }
}

/// What a user does to the window: focus each widget, type, move about,
/// select, press and release the button, let the caret blink.
fn script() -> Vec<Event> {
    let mut events = vec![down(at(FIELD)), up(at(FIELD))];
    events.extend("abc".chars().map(char));
    events.extend([
        key(NamedKey::Left),
        key(NamedKey::Home),
        key(NamedKey::Backspace),
    ]);
    events.extend([key(NamedKey::Delete), key(NamedKey::End)]);
    events.extend([down(at(EDITOR)), up(at(EDITOR))]);
    events.extend("xyz".chars().map(char));
    events.extend([key(NamedKey::Enter), char('!'), key(NamedKey::Up)]);
    events.extend([key(NamedKey::Down), key(NamedKey::Backspace)]);
    // Enough lines to scroll the view.
    for _ in 0..8 {
        events.extend([key(NamedKey::Enter), char('-')]);
    }
    events.extend([key(NamedKey::PageUp), key(NamedKey::PageDown)]);
    // A drag selection in the editor.
    let from = Point::new(EDITOR.x + 8, EDITOR.y + 8);
    let to = Point::new(EDITOR.x + 60, EDITOR.y + 30);
    events.extend([down(from), Event::PointerMove { pos: to }, up(to)]);
    // The button pressed, dragged off and back, then released.
    events.extend([
        down(at(BUTTON)),
        Event::PointerMove {
            pos: Point::new(W - 5, H - 5),
        },
        Event::PointerMove { pos: at(BUTTON) },
        up(at(BUTTON)),
    ]);
    // Keyboard press of the focused button, and one cancelled by Escape.
    events.extend([key(NamedKey::Space)]);
    events.push(Event::KeyUp {
        key: Key::Named(NamedKey::Space),
        modifiers: mods(),
    });
    events.extend([key(NamedKey::Space), key(NamedKey::Escape)]);
    events
}

/// Play `events` into a window at `scale`, repainting in part whenever the
/// widgets allow it, and compare each frame with a fresh render. Returns how
/// many frames were partial.
fn replay(scale: f32, events: &[Event]) -> usize {
    let backend = backend(scale);
    let mut root = window();
    let mut frame: Snapshot = backend.render(&mut root);
    let mut partial = 0;
    for (i, event) in events.iter().enumerate() {
        let mut damage = backend.dispatch(&mut root, event).damage;
        // The caret blinks on a clock: after the first letter typed into
        // each widget, wait until it has, so the blink's damage is checked as
        // well.
        if matches!(event, Event::Char { ch: 'a' | 'x', .. }) {
            std::thread::sleep(std::time::Duration::from_millis(560));
            damage.merge(&backend.dispatch(&mut root, &Event::Tick).damage);
        }
        if damage.is_empty() {
            continue;
        }
        if !damage.is_full() {
            partial += 1;
        }
        backend.repaint(&mut root, &mut frame, &damage);
        let fresh = backend.render(&mut root);
        if let Some(px) = first_difference(&frame, &fresh) {
            panic!(
                "at {scale}x, after event {i} ({event:?}) with damage {damage:?}: \
                 pixel {px:?} differs from a full repaint"
            );
        }
        frame = fresh;
    }
    partial
}

fn first_difference(a: &Snapshot, b: &Snapshot) -> Option<(i32, i32)> {
    let w = a.width();
    a.pixels()
        .iter()
        .zip(b.pixels())
        .position(|(x, y)| x != y)
        .map(|i| (i as i32 % w, i as i32 / w))
}

#[test]
fn partial_repaints_match_full_ones() {
    let events = script();
    for scale in [1.0, 1.5, 2.0] {
        let partial = replay(scale, &events);
        assert!(
            partial > events.len() / 2,
            "most of these events only change one widget ({partial} of {} were partial)",
            events.len()
        );
    }
}

/// In the editor a blink repaints just the caret's line — found where the
/// view has scrolled to — and nothing goes stale.
#[test]
fn a_blinking_caret_in_the_editor_damages_only_its_line() {
    let text: String = (1..=30).map(|i| format!("line {i}\n")).collect();
    for scale in [1.0, 1.5, 2.0] {
        let backend = backend(scale);
        let mut root = Container::new(W, H).add(TextEditor::new(EDITOR).with_text(&text));
        let mut frame = backend.render(&mut root);
        backend.dispatch(&mut root, &down(at(EDITOR)));
        backend.dispatch(&mut root, &up(at(EDITOR)));
        // Down past the bottom of the view, so it scrolls, then back up a
        // few lines into the middle of it.
        for k in std::iter::repeat_n(NamedKey::Down, 12).chain(std::iter::repeat_n(NamedKey::Up, 3))
        {
            backend.dispatch(&mut root, &key(k));
        }
        backend.repaint(&mut root, &mut frame, &Damage::FULL);
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(560));
            let damage = backend.dispatch(&mut root, &Event::Tick).damage;
            let [line] = damage.rects() else {
                panic!("one line, not {damage:?}");
            };
            assert!(
                line.h <= 14 && line.x >= EDITOR.x && line.right() <= EDITOR.right(),
                "{line:?}"
            );
            assert!(
                line.y > EDITOR.y + 14,
                "the caret's line, not the first: {line:?}"
            );
            backend.repaint(&mut root, &mut frame, &damage);
            let fresh = backend.render(&mut root);
            assert_eq!(first_difference(&frame, &fresh), None, "at {scale}x");
        }
    }
}

#[test]
fn a_blinking_caret_damages_only_its_field() {
    let backend = backend(1.0);
    let mut root = window();
    backend.dispatch(&mut root, &down(at(FIELD)));
    backend.dispatch(&mut root, &up(at(FIELD)));
    std::thread::sleep(std::time::Duration::from_millis(560));
    let damage = backend.dispatch(&mut root, &Event::Tick).damage;
    assert_eq!(damage, Damage::rect(FIELD));
}

#[test]
fn a_full_repaint_absorbs_damage() {
    let mut damage = Damage::rect(FIELD);
    damage.merge(&Damage::FULL);
    assert!(damage.is_full());
}

/// A field with a marker beside it that comes on once something was typed —
/// like a list whose focus ring goes when typing moves the keyboard to a
/// field. The field repaints only itself; whether the marker shows depends on
/// the parent asking for its own repaint.
struct Typist {
    input: TextInput,
    typed: bool,
    asks_to_repaint: bool,
}

const MARKER: Rect = Rect::new(200, 10, 20, 20);

impl Widget for Typist {
    fn bounds(&self) -> Rect {
        Rect::new(0, 0, W, H)
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        self.input.paint(painter, theme);
        if self.typed {
            painter.fill_rect(MARKER, Color::BLACK);
        }
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.input.event(event, ctx);
        if matches!(event, Event::Char { .. }) && !self.typed {
            self.typed = true;
            if self.asks_to_repaint {
                ctx.request_paint_rect(MARKER);
            }
        }
    }
}

fn typist(asks_to_repaint: bool) -> Typist {
    let mut input = TextInput::new(FIELD);
    input.set_focused(true);
    Typist {
        input,
        typed: false,
        asks_to_repaint,
    }
}

#[test]
#[should_panic(expected = "stale pixels after Char")]
fn the_mock_damage_check_catches_a_change_left_out_of_the_damage() {
    let backend = backend(1.0).with_damage_check(true);
    let mut root = typist(false);
    backend.render(&mut root);
    backend.dispatch(&mut root, &char('a'));
}

#[test]
fn the_mock_damage_check_passes_a_change_inside_the_damage() {
    let backend = backend(1.0).with_damage_check(true);
    let mut root = typist(true);
    backend.render(&mut root);
    let damage = backend.dispatch(&mut root, &char('a')).damage;
    assert_eq!(
        damage.rects().len(),
        2,
        "the field and the marker: {damage:?}"
    );
}
