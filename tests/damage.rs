//! Repainting only what changed: after every event, a window repainted in
//! part — the damage the widgets reported, over the last frame — must look
//! exactly like one painted from scratch. A widget whose damage misses
//! something it changed leaves stale pixels behind and fails here.

#[allow(dead_code)] // Only the fonts are wanted here.
mod common;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use saudade::mock::{MockBackend, Snapshot};
use saudade::{
    Button, Checkbox, Color, Container, Damage, Dropdown, Event, EventCtx, Key, Label, List,
    ListItem, Modifiers, MouseButton, NamedKey, Painter, Point, Rect, Redraw, ScrollBar,
    TextEditor, TextInput, Theme, Widget,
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

/// Play `events` into the window `window` builds, at `scale`, repainting in
/// part whenever the widgets allow it, and compare each frame with a fresh
/// render. Returns how many frames were partial.
fn replay(scale: f32, window: fn() -> Container, events: &[Event]) -> usize {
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
        // A held scrollbar arrow repeats on a clock, too: let it.
        if matches!(event, Event::Tick) {
            std::thread::sleep(std::time::Duration::from_millis(400));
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
        let partial = replay(scale, window, &events);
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

/// Wrapped, the caret's line is a line on screen, not a row of the text, and
/// stands as far in as the editor's padding says.
#[test]
fn a_blinking_caret_in_wrapped_text_damages_its_line_on_screen() {
    let paragraph = "the quick brown fox jumps over the lazy dog ".repeat(3);
    let text = [paragraph.as_str(); 3].join("\n");
    for scale in [1.0, 1.5, 2.0] {
        let backend = backend(scale);
        let editor = TextEditor::new(EDITOR)
            .with_text(&text)
            .with_word_wrap(true)
            .with_frame(false)
            .with_padding(6);
        let mut root = Container::new(W, H).add(editor);
        let mut frame = backend.render(&mut root);
        backend.dispatch(&mut root, &down(at(EDITOR)));
        backend.dispatch(&mut root, &up(at(EDITOR)));
        backend.dispatch(&mut root, &key(NamedKey::PageUp));
        // Down the lines on screen of the first paragraph, into the third
        // one of them.
        for _ in 0..3 {
            backend.dispatch(&mut root, &key(NamedKey::Down));
        }
        backend.repaint(&mut root, &mut frame, &Damage::FULL);
        for _ in 0..2 {
            std::thread::sleep(std::time::Duration::from_millis(560));
            let damage = backend.dispatch(&mut root, &Event::Tick).damage;
            let [line] = damage.rects() else {
                panic!("one line, not {damage:?}");
            };
            assert_eq!(line.y, EDITOR.y + 6 + 3 * 14, "{line:?}");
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
    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.input);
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

// Lists, scrollbars, checkboxes and dropdowns.

const CHECK: Rect = Rect::new(10, 10, 120, 16);
const LIST: Rect = Rect::new(10, 34, 180, 100);
const COMBO: Rect = Rect::new(200, 34, 100, 20);
/// The list's scrollbar, pinned to its right edge.
const LIST_BAR_X: i32 = LIST.x + LIST.w - 8;
/// A row of the list's view, counted from the top.
fn list_row(n: i32) -> Point {
    Point::new(LIST.x + 40, LIST.y + 2 + n * 16 + 8)
}
/// A row of the open dropdown's popup, counted from the top.
fn combo_row(n: i32) -> Point {
    Point::new(COMBO.x + 30, COMBO.bottom() + 2 + n * 18 + 9)
}

fn rows(n: usize) -> Vec<ListItem> {
    (0..n).map(|i| ListItem::new(format!("row {i}"))).collect()
}

fn controls() -> Container {
    let mut list = List::new(LIST).with_items(rows(40)).with_multi_select(true);
    list.layout(LIST);
    Container::new(W, 300)
        .add(Checkbox::new(CHECK, "Check me"))
        .add(list)
        .add(Dropdown::new(COMBO).with_items((0..30).map(|i| format!("item {i}"))))
        .add(Label::new(Rect::new(200, 10, 100, 16), "A label"))
}

fn shift() -> Modifiers {
    Modifiers {
        shift: true,
        ..Modifiers::default()
    }
}

fn ctrl() -> Modifiers {
    Modifiers {
        control: true,
        ..Modifiers::default()
    }
}

fn click(pos: Point) -> [Event; 2] {
    [down(pos), up(pos)]
}

/// What a user does to the controls: check the box by mouse and keyboard,
/// pick and range-select rows, scroll the list every way there is, and pick
/// from the dropdown by mouse, keyboard and wheel.
fn controls_script() -> Vec<Event> {
    let mut events = Vec::new();
    // The checkbox: a click that takes the focus, another one, a press
    // dragged off and back, Space.
    events.extend(click(at(CHECK)));
    events.extend(click(at(CHECK)));
    events.extend([
        down(at(CHECK)),
        Event::PointerMove {
            pos: Point::new(W - 5, 290),
        },
        Event::PointerMove { pos: at(CHECK) },
        up(at(CHECK)),
        key(NamedKey::Space),
    ]);

    // The list, at the top: its scrollbar's thumb dragged down and back up,
    // a page down by the track, an arrow held until it repeats, slid off and
    // back, the wheel.
    let thumb = Point::new(LIST_BAR_X, LIST.y + 16 + 8);
    events.extend([
        down(thumb),
        Event::PointerMove {
            pos: Point::new(LIST_BAR_X, LIST.y + 50),
        },
        Event::PointerMove { pos: thumb },
        up(thumb),
    ]);
    events.extend(click(Point::new(LIST_BAR_X, LIST.bottom() - 24)));
    let down_arrow = Point::new(LIST_BAR_X, LIST.bottom() - 8);
    events.extend([
        down(down_arrow),
        Event::Tick,
        Event::PointerMove {
            pos: Point::new(LIST_BAR_X, LIST.y + 40),
        },
        Event::PointerMove { pos: down_arrow },
        up(down_arrow),
    ]);
    events.push(Event::Scroll {
        pos: list_row(2),
        delta_x: 0.0,
        delta_y: -3.0,
    });
    // Rows: one picked (taking the focus), another, then the keyboard,
    // ranges by Shift, a row toggled by Ctrl, and a press on a member of
    // the selection that collapses it on release.
    events.extend(click(list_row(1)));
    events.extend(click(list_row(3)));
    events.extend([key(NamedKey::Down), key(NamedKey::Up)]);
    events.push(Event::KeyDown {
        key: Key::Named(NamedKey::Down),
        modifiers: shift(),
    });
    events.push(Event::PointerDown {
        pos: list_row(0),
        button: MouseButton::Left,
        modifiers: ctrl(),
    });
    events.push(up(list_row(0)));
    events.extend(click(list_row(4)));
    events.extend([key(NamedKey::PageDown), key(NamedKey::End)]);
    events.extend([key(NamedKey::Home), key(NamedKey::Down)]);

    // The dropdown: opened by a click that takes the focus, the pointer over
    // its rows, the keyboard down past the end of the view, the wheel over
    // the popup, its scrollbar's arrow, Escape.
    events.extend(click(at(COMBO)));
    events.extend([
        Event::PointerMove { pos: combo_row(2) },
        Event::PointerMove { pos: combo_row(5) },
    ]);
    events.extend(std::iter::repeat_n(key(NamedKey::Down), 12));
    events.push(Event::Scroll {
        pos: combo_row(4),
        delta_x: 0.0,
        delta_y: -3.0,
    });
    let popup_arrow = Point::new(COMBO.right() - 9, COMBO.bottom() + 4 + 12 * 18 - 9);
    events.extend(click(popup_arrow));
    events.push(key(NamedKey::Escape));
    // Closed, the arrows pick in place; Space opens, Enter picks, a click
    // opens and another picks a row.
    events.extend([key(NamedKey::Down), key(NamedKey::Down), key(NamedKey::Up)]);
    events.extend([
        key(NamedKey::Space),
        key(NamedKey::Down),
        key(NamedKey::Enter),
    ]);
    events.extend(click(at(COMBO)));
    events.extend(click(combo_row(3)));
    events
}

#[test]
fn partial_repaints_of_the_controls_match_full_ones() {
    let events = controls_script();
    for scale in [1.0, 1.5, 2.0] {
        let partial = replay(scale, controls, &events);
        assert!(
            partial > events.len() / 2,
            "most of these events only change one widget ({partial} of {} were partial)",
            events.len()
        );
    }
}

/// Every rectangle of `damage`, which mustn't be the whole window, lies
/// inside `within`.
fn assert_inside(damage: &Damage, within: Rect) {
    assert!(!damage.is_full() && !damage.is_empty(), "{damage:?}");
    for r in damage.rects() {
        assert_eq!(r.intersection(within), Some(*r), "{r:?} outside {within:?}");
    }
}

#[test]
fn a_focused_checkbox_damages_only_its_box() {
    let backend = backend(1.0);
    let mut root = controls();
    backend.render(&mut root);
    // Taking the focus repaints the checkbox, focus rectangle and all, and
    // whatever had the focus before — nothing else.
    let take_focus = backend.dispatch(&mut root, &down(at(CHECK))).damage;
    assert_inside(&take_focus, CHECK.inset(-2));
    backend.dispatch(&mut root, &up(at(CHECK)));
    let toggle = backend.dispatch(&mut root, &key(NamedKey::Space)).damage;
    assert_inside(&toggle, Rect::new(CHECK.x, CHECK.y, 13, CHECK.h));
}

/// A focusable widget of an app's own, with no repaint handle: it shows the
/// focus by filling itself.
struct Swatch {
    rect: Rect,
    focused: bool,
}

impl Widget for Swatch {
    fn bounds(&self) -> Rect {
        self.rect
    }
    fn paint(&mut self, painter: &mut Painter, _theme: &Theme) {
        let color = if self.focused {
            Color::rgb(0, 0, 128)
        } else {
            Color::rgb(192, 192, 192)
        };
        painter.fill_rect(self.rect, color);
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if matches!(event, Event::PointerDown { .. }) {
            ctx.request_focus();
        }
    }
    fn focusable(&self) -> bool {
        true
    }
    fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }
}

#[test]
fn moving_the_focus_repaints_the_widgets_it_leaves_and_reaches() {
    const SWATCH: Rect = Rect::new(200, 40, 40, 40);
    let backend = backend(1.0).with_damage_check(true);
    let mut root = window().add(Swatch {
        rect: SWATCH,
        focused: false,
    });
    root.focus_child(0);
    backend.render(&mut root);

    let tab = backend.dispatch(&mut root, &key(NamedKey::Tab)).damage;
    assert_inside(&tab, FIELD.union(EDITOR));

    // A widget with no handle of its own is repainted too, gaining the
    // focus and losing it.
    let take = backend.dispatch(&mut root, &down(at(SWATCH))).damage;
    assert_inside(&take, EDITOR.union(SWATCH));
    backend.dispatch(&mut root, &up(at(SWATCH)));
    let give = backend.dispatch(&mut root, &down(at(BUTTON))).damage;
    assert_inside(&give, SWATCH.union(BUTTON));
}

#[test]
fn moving_through_a_list_damages_only_the_rows_it_leaves_and_reaches() {
    let backend = backend(1.0);
    let mut root = controls();
    backend.render(&mut root);
    backend.dispatch(&mut root, &down(list_row(1)));
    backend.dispatch(&mut root, &up(list_row(1)));
    let step = backend.dispatch(&mut root, &key(NamedKey::Down)).damage;
    assert_inside(&step, LIST);
    let bounds = step.bounds().unwrap();
    assert!(bounds.h <= 2 * 16 + 4, "two rows: {bounds:?}");

    // Off the bottom of the view the list scrolls: all of it repaints.
    let end = backend.dispatch(&mut root, &key(NamedKey::End)).damage;
    assert_eq!(end, Damage::rect(LIST));

    // Enter activates the row. Whatever the app answers with asks for its
    // own repaint.
    let enter = backend.dispatch(&mut root, &key(NamedKey::Enter)).damage;
    assert_eq!(enter, Damage::rect(LIST));
}

#[test]
fn a_dropdown_damages_its_field_and_its_popup() {
    let backend = backend(1.0);
    let mut root = controls();
    backend.render(&mut root);
    backend.dispatch(&mut root, &down(at(COMBO)));
    backend.dispatch(&mut root, &up(at(COMBO)));
    let popup = Rect::new(COMBO.x, COMBO.bottom(), COMBO.w + 2, 4 + 12 * 18 + 2);

    let hover = backend.dispatch(&mut root, &Event::PointerMove { pos: combo_row(3) });
    assert_eq!(hover.damage, Damage::rect(popup));

    // Escape closes it: the field's button rises, the popup goes.
    let closed = backend.dispatch(&mut root, &key(NamedKey::Escape)).damage;
    assert_inside(&closed, COMBO.union(popup));

    // Closed, an arrow picks the next item in place.
    let pick = backend.dispatch(&mut root, &key(NamedKey::Down)).damage;
    assert_eq!(pick, Damage::rect(COMBO));
}

// What handlers change: the widgets they change ask for their own repaints.

/// A widget shared with a handler, as an app holds one: a clone for the
/// handler, and one for the tree.
fn shared<W>(widget: W) -> (Rc<RefCell<W>>, Rc<RefCell<W>>) {
    let cell = Rc::new(RefCell::new(widget));
    (cell.clone(), cell)
}

#[test]
fn a_handler_changes_its_own_widget_while_the_tree_holds_it() {
    let backend = backend(1.0).with_damage_check(true);
    let clicks = Rc::new(Cell::new(0));
    let button = Rc::new(RefCell::new(Button::new(BUTTON, "Clicked 0").on_click({
        let clicks = clicks.clone();
        move |button, _| {
            clicks.set(clicks.get() + 1);
            button.set_label(format!("Clicked {}", clicks.get()));
        }
    })));
    let mut root = Container::new(W, H).add(button.clone());
    root.focus_child(0);
    backend.render(&mut root);

    backend.dispatch(&mut root, &down(at(BUTTON)));
    let release = backend.dispatch(&mut root, &up(at(BUTTON))).damage;
    assert_eq!(button.borrow().label(), "Clicked 1");
    assert_inside(&release, BUTTON);
}

#[test]
fn what_a_handler_sets_on_other_widgets_repaints_just_them() {
    let backend = backend(1.0).with_damage_check(true);
    let (label, shared_label) = shared(Label::new(LABEL, "off"));
    let (button, shared_button) = shared(Button::new(BUTTON, "Go"));
    let check = Checkbox::new(CHECK, "Check me").on_toggle(move |_, _, on| {
        label.borrow_mut().set_text(if on { "on" } else { "off" });
        button.borrow_mut().set_enabled(!on);
    });
    let mut root = Container::new(W, H)
        .add(check)
        .add(shared_label)
        .add(shared_button);
    root.focus_child(0);
    backend.render(&mut root);

    let toggle = backend.dispatch(&mut root, &key(NamedKey::Space)).damage;
    assert!(!toggle.is_full(), "{toggle:?}");
    assert_inside(&toggle, CHECK.union(LABEL).union(BUTTON));
}

/// Paints a count it shares with a handler.
struct Counter {
    count: Rc<Cell<i32>>,
    redraw: Option<Redraw>,
    /// The count last painted, for [`Widget::on_update`] to compare with.
    shown: i32,
}

const COUNTER: Rect = Rect::new(200, 150, 60, 20);

impl Counter {
    fn new(count: Rc<Cell<i32>>, redraw: Option<Redraw>) -> Self {
        let shown = count.get();
        Self {
            count,
            redraw,
            shown,
        }
    }
}

impl Widget for Counter {
    fn bounds(&self) -> Rect {
        COUNTER
    }
    fn redraw_handle(&self) -> Option<&Redraw> {
        self.redraw.as_ref()
    }
    fn on_update(&mut self, _ctx: &mut EventCtx) {
        if self.count.get() != self.shown {
            self.shown = self.count.get();
            if let Some(redraw) = &self.redraw {
                redraw.request();
            }
        }
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        let text = self.count.get().to_string();
        painter.text(COUNTER.x, COUNTER.y, &text, theme.font_size, theme.text);
    }
}

/// A dropdown whose handler bumps a count the [`Counter`] beside it shows.
fn counted(counter: impl FnOnce(Rc<Cell<i32>>) -> (Counter, Option<Redraw>)) -> Container {
    let count = Rc::new(Cell::new(0));
    let (counter, asks) = counter(count.clone());
    let combo = Dropdown::new(COMBO)
        .with_items(["one", "two", "three"])
        .on_change(move |_, _, _| {
            count.set(count.get() + 1);
            if let Some(redraw) = &asks {
                redraw.request();
            }
        });
    let mut root = Container::new(W, H).add(combo).add(counter);
    root.focus_child(0);
    root
}

fn pick_and_idle(backend: &MockBackend, root: &mut Container) -> (Damage, Damage) {
    backend.render(root);
    let pick = backend.dispatch(root, &key(NamedKey::Down)).damage;
    let idle = backend
        .dispatch(
            root,
            &Event::PointerMove {
                pos: Point::new(5, 200),
            },
        )
        .damage;
    (pick, idle)
}

#[test]
fn a_handler_repaints_a_widget_through_a_clone_of_its_handle() {
    let backend = backend(1.0).with_damage_check(true);
    let mut root = counted(|count| {
        let redraw = Redraw::new();
        (Counter::new(count, Some(redraw.clone())), Some(redraw))
    });
    let (pick, idle) = pick_and_idle(&backend, &mut root);
    assert_eq!(pick.rects(), [COMBO, COUNTER]);
    assert!(idle.is_empty(), "nothing to keep up with: {idle:?}");
}

#[test]
fn a_polling_widget_repaints_what_changed_since_it_last_looked() {
    let backend = backend(1.0).with_damage_check(true);
    let mut root = counted(|count| (Counter::new(count, Some(Redraw::polling())), None));
    let (pick, idle) = pick_and_idle(&backend, &mut root);
    assert_eq!(pick.rects(), [COMBO, COUNTER]);
    assert!(idle.is_empty(), "nothing changed since: {idle:?}");
}

#[test]
fn repainting_after_handlers_keeps_a_widget_without_a_handle_current() {
    let backend = backend(1.0)
        .with_damage_check(true)
        .with_repaint_after_handlers(true);
    let mut root = counted(|count| (Counter::new(count, None), None));
    let (pick, idle) = pick_and_idle(&backend, &mut root);
    assert!(pick.is_full(), "{pick:?}");
    assert!(idle.is_empty(), "no handler ran: {idle:?}");
}

#[test]
#[should_panic(expected = "stale pixels after KeyDown")]
fn a_widget_nobody_repaints_goes_stale() {
    let backend = backend(1.0).with_damage_check(true);
    let mut root = counted(|count| (Counter::new(count, None), None));
    pick_and_idle(&backend, &mut root);
}

/// A widget a handler moves.
struct Marker {
    rect: Rect,
    redraw: Redraw,
}

impl Marker {
    fn move_to(&mut self, rect: Rect) {
        self.rect = rect;
        self.redraw.request();
    }
}

impl Widget for Marker {
    fn bounds(&self) -> Rect {
        self.rect
    }
    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }
    fn paint(&mut self, painter: &mut Painter, _theme: &Theme) {
        painter.fill_rect(self.rect, Color::BLACK);
    }
}

#[test]
fn a_widget_that_moves_repaints_where_it_was_too() {
    let backend = backend(1.0).with_damage_check(true);
    let from = Rect::new(200, 20, 20, 20);
    let to = Rect::new(200, 80, 20, 20);
    let (marker, shared_marker) = shared(Marker {
        rect: from,
        redraw: Redraw::new(),
    });
    let button = Button::new(BUTTON, "Move").on_click(move |_, _| marker.borrow_mut().move_to(to));
    let mut root = Container::new(W, H).add(button).add(shared_marker);
    backend.render(&mut root);

    backend.dispatch(&mut root, &down(at(BUTTON)));
    let click = backend.dispatch(&mut root, &up(at(BUTTON))).damage;
    assert!(!click.is_full(), "{click:?}");
    assert_inside(&click, BUTTON.union(from).union(to));
}

/// Holds a label without handing it to [`Widget::for_each_child`]: the
/// runtime can't tell where it shows.
struct Hidden {
    label: Rc<RefCell<Label>>,
}

impl Widget for Hidden {
    fn bounds(&self) -> Rect {
        self.label.borrow().bounds()
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        self.label.borrow_mut().paint(painter, theme);
    }
}

#[test]
fn a_widget_the_runtime_cant_reach_repaints_just_where_it_was_painted() {
    let backend = backend(1.0).with_damage_check(true);
    let label = Rc::new(RefCell::new(Label::new(LABEL, "off")));
    let set = label.clone();
    let button = Button::new(BUTTON, "Go").on_click(move |_, _| set.borrow_mut().set_text("on"));
    let mut root = Container::new(W, H).add(button).add(Hidden { label });
    backend.render(&mut root);

    backend.dispatch(&mut root, &down(at(BUTTON)));
    let click = backend.dispatch(&mut root, &up(at(BUTTON))).damage;
    assert_inside(&click, BUTTON.union(LABEL));
}

#[test]
fn a_widget_the_runtime_cant_reach_that_moves_repaints_everything() {
    let backend = backend(1.0).with_damage_check(true);
    let label = Rc::new(RefCell::new(Label::new(LABEL, "here")));
    let set = label.clone();
    let button = Button::new(BUTTON, "Go")
        .on_click(move |_, _| set.borrow_mut().set_rect(Rect::new(10, 10, 120, 16)));
    let mut root = Container::new(W, H).add(button).add(Hidden { label });
    backend.render(&mut root);

    backend.dispatch(&mut root, &down(at(BUTTON)));
    let click = backend.dispatch(&mut root, &up(at(BUTTON))).damage;
    assert!(click.is_full(), "{click:?}");
}

/// A widget of an app's own that only ever asks with `request_rect`: it holds
/// a handle and hands it to nobody.
struct Lamp {
    rect: Rect,
    on: bool,
    redraw: Redraw,
}

impl Lamp {
    fn set_on(&mut self, on: bool) {
        if on != self.on {
            self.on = on;
            self.redraw.request_rect(self.rect);
        }
    }
}

impl Widget for Lamp {
    fn bounds(&self) -> Rect {
        self.rect
    }
    fn paint(&mut self, painter: &mut Painter, _theme: &Theme) {
        let color = if self.on {
            Color::rgb(255, 255, 0)
        } else {
            Color::BLACK
        };
        painter.fill_rect(self.rect, color);
    }
}

#[test]
fn a_widget_that_says_where_it_shows_needs_no_more_wiring() {
    const LAMP: Rect = Rect::new(200, 40, 20, 20);
    let backend = backend(1.0).with_damage_check(true);
    let (lamp, shared_lamp) = shared(Lamp {
        rect: LAMP,
        on: false,
        redraw: Redraw::new(),
    });
    let check =
        Checkbox::new(CHECK, "Lamp").on_toggle(move |_, _, on| lamp.borrow_mut().set_on(on));
    let mut root = Container::new(W, H).add(check).add(shared_lamp);
    root.focus_child(0);
    backend.render(&mut root);

    for _ in 0..2 {
        let toggle = backend.dispatch(&mut root, &key(NamedKey::Space)).damage;
        assert_inside(&toggle, CHECK.union(LAMP));
    }
}

#[test]
fn a_widget_added_later_is_linked_and_repaints_in_part() {
    let backend = backend(1.0).with_damage_check(true);
    let mut root = Container::new(W, H).add(Button::new(BUTTON, "Go"));
    backend.render(&mut root);

    root.push(Label::new(LABEL, "new"));
    let added = backend.dispatch(&mut root, &Event::PointerLeave).damage;
    assert_eq!(added.rects(), [LABEL], "where the new label shows");

    // Linked now: its own changes repaint it alone.
    let mut label = Label::new(Rect::new(10, 10, 60, 16), "later");
    label.set_text("changed");
    root.push(label);
    let later = backend.dispatch(&mut root, &Event::PointerLeave).damage;
    assert!(
        !later.is_full(),
        "asked before it was linked, and linked now: {later:?}"
    );
    let idle = backend.dispatch(&mut root, &Event::PointerLeave).damage;
    assert!(idle.is_empty(), "{idle:?}");
}

/// A pane that paints a number its scrollbar scrolls, beside the bar.
struct Pane {
    bar: ScrollBar,
}

const PANE: Rect = Rect::new(10, 10, 100, 100);
const PANE_BAR: Rect = Rect::new(110, 10, 16, 100);

impl Widget for Pane {
    fn bounds(&self) -> Rect {
        PANE.union(PANE_BAR)
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        let text = format!("{}", self.bar.value());
        painter.text(PANE.x + 4, PANE.y + 4, &text, theme.font_size, theme.text);
        self.bar.paint(painter, theme);
    }
    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.bar);
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.bar.event(event, ctx);
    }
    fn captures_pointer(&self) -> bool {
        self.bar.captures_pointer()
    }
}

fn pane(content: Option<Rect>) -> Pane {
    let mut bar = ScrollBar::vertical(PANE_BAR);
    bar.set_range(10, 20);
    bar.set_content_rect(content);
    Pane { bar }
}

#[test]
fn a_scroll_repaints_everything_unless_the_bar_knows_its_content() {
    let up_arrow = Point::new(PANE_BAR.x + 8, PANE_BAR.y + 8);
    let down_arrow = Point::new(PANE_BAR.x + 8, PANE_BAR.bottom() - 8);
    for content in [None, Some(PANE)] {
        let backend = backend(1.0).with_damage_check(true);
        let mut root = pane(content);
        backend.render(&mut root);

        // Already at the top: the arrow sinks and rises, nothing scrolls.
        let sink = backend.dispatch(&mut root, &down(up_arrow)).damage;
        assert_eq!(sink, Damage::rect(PANE_BAR), "{content:?}");
        let rise = backend.dispatch(&mut root, &up(up_arrow)).damage;
        assert_eq!(rise, Damage::rect(PANE_BAR), "{content:?}");

        let scroll = backend.dispatch(&mut root, &down(down_arrow)).damage;
        match content {
            None => assert!(scroll.is_full()),
            Some(content) => assert_eq!(scroll, Damage::rect(content.union(PANE_BAR))),
        }
        backend.dispatch(&mut root, &up(down_arrow));
    }
}

/// A root that shows two cards as panes, the first draggable by a pointer
/// press and move, the second shuffled to the bottom by a right-click.
struct Cards {
    rects: [Rect; 2],
    /// Pane ids, bottom to top.
    order: [u64; 2],
    grab: Option<Point>,
}

impl Widget for Cards {
    fn bounds(&self) -> Rect {
        Rect::new(0, 0, W, H)
    }
    fn paint(&mut self, _painter: &mut Painter, _theme: &Theme) {}
    fn collect_panes(&self, out: &mut Vec<saudade::Pane>) {
        for id in self.order {
            out.push(saudade::Pane {
                id,
                rect: self.rects[id as usize],
            });
        }
    }
    fn paint_pane(&mut self, id: u64, painter: &mut Painter, _theme: &Theme) {
        let color = [Color::rgb(0xc0, 0x40, 0x40), Color::rgb(0x40, 0x40, 0xc0)][id as usize];
        painter.fill_rect(self.rects[id as usize], color);
    }
    fn event(&mut self, event: &Event, _ctx: &mut EventCtx) {
        match *event {
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            } => self.grab = Some(pos),
            Event::PointerDown {
                button: MouseButton::Right,
                ..
            } => self.order.reverse(),
            Event::PointerMove { pos } => {
                if let Some(grab) = self.grab {
                    let r = &mut self.rects[0];
                    *r = Rect::new(r.x + pos.x - grab.x, r.y + pos.y - grab.y, r.w, r.h);
                    self.grab = Some(pos);
                }
            }
            Event::PointerUp { .. } => self.grab = None,
            _ => {}
        }
    }
}

#[test]
fn a_pane_that_moves_or_restacks_is_repainted_without_being_asked() {
    let backend = backend(1.0).with_damage_check(true);
    let mut root = Cards {
        rects: [Rect::new(10, 10, 40, 30), Rect::new(30, 20, 40, 30)],
        order: [0, 1],
        grab: None,
    };
    backend.render(&mut root);

    // Moved by the pointer, without asking for a repaint: where it was and
    // where it is now are repainted all the same.
    backend.dispatch(&mut root, &down(Point::new(15, 15)));
    let moved = backend
        .dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(115, 65),
            },
        )
        .damage;
    assert!(!moved.is_full());
    assert!(moved.intersects(Rect::new(10, 10, 40, 30)));
    assert!(moved.intersects(Rect::new(110, 60, 40, 30)));
    assert!(!moved.intersects(Rect::new(200, 200, 10, 10)));
    backend.dispatch(&mut root, &up(Point::new(115, 65)));

    // Back over the other one, and then put under it.
    backend.dispatch(&mut root, &down(Point::new(115, 65)));
    backend.dispatch(
        &mut root,
        &Event::PointerMove {
            pos: Point::new(25, 25),
        },
    );
    backend.dispatch(&mut root, &up(Point::new(25, 25)));
    let restacked = backend
        .dispatch(
            &mut root,
            &Event::PointerDown {
                pos: Point::new(300, 200),
                button: MouseButton::Right,
                modifiers: Modifiers::default(),
            },
        )
        .damage;
    assert!(!restacked.is_full());
    assert!(restacked.intersects(Rect::new(30, 20, 40, 30)));

    // Nothing moved: nothing to repaint.
    let still = backend
        .dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(300, 200),
            },
        )
        .damage;
    assert!(still.is_empty());
}
