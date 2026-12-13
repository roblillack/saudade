//! circle_drawer — 7GUIs task 6.
//!
//! "Build a frame containing an undo and redo button as well as a canvas area
//! underneath. Left-clicking inside an empty area inside the canvas will create
//! an unfilled circle with a fixed diameter whose center is the left-clicked
//! point. The circle nearest to the mouse pointer such that the distance from
//! its center to the pointer is less than its radius, if it exists, is filled
//! with the color gray. The gray circle is the selected circle C. Right-clicking
//! C will make a popup menu appear with one entry 'Adjust diameter..'. Clicking
//! on this entry will open another frame with a slider inside that adjusts the
//! diameter of C. Changes are applied immediately. Closing this frame will mark
//! the last diameter as significant for the undo/redo history. Every circle
//! manipulation that was done while the diameter adjustment frame was open
//! should be batched as a single undo/redo step. The undo button will undo the
//! last significant change. The redo button will reverse the latest undo until
//! more recent changes have been made."
//!
//! This is the example that exercises custom canvas painting (there is no
//! circle primitive — [`Canvas`] rasterizes outlines with a midpoint algorithm
//! and fills disks with horizontal spans), pointer-driven *hover* selection,
//! an undo/redo history, and a real modal dialog.
//!
//! The "another frame with a slider" is a genuine modal dialog ([`Modal`]): a
//! separate top-level window hosting a [`Slider`] over the selected circle's
//! diameter. While the dialog is open the slider edits a shared *working*
//! diameter that the canvas reads live (so the circle resizes immediately in
//! the main window); closing the dialog commits that diameter as a single
//! undo/redo step — so every drag made while it was open collapses into one
//! step, as required. The right-click menu is a [`ContextMenu`], so the canvas
//! draws no menu chrome of its own.

use std::cell::RefCell;
use std::rc::Rc;

use saudade::{
    App, Button, Color, Column, Container, ContextMenu, Event, EventCtx, Label, MenuItem, Modal,
    MouseButton, Painter, Point, PopupRequest, Rect, Redraw, Size, Slider, Theme, Widget,
    WindowConfig,
};

const W: i32 = 480;
const H: i32 = 400;
/// The drawing surface, in window coordinates. Circle centers are stored in the
/// same space and clipped to this rectangle when painted.
const CANVAS_RECT: Rect = Rect::new(12, 48, 456, 340);

const DEFAULT_DIAMETER: i32 = 30;
const MIN_DIAMETER: i32 = 4;
const MAX_DIAMETER: i32 = 160;

/// Gray fill of the selected circle: #C8C8C8 on the light theme, a gray as far
/// off the canvas on the dark one.
fn selected_fill(theme: &Theme) -> Color {
    theme.background.mix(theme.text, 0.216)
}

/// Logical size of the diameter-adjustment dialog.
const DIALOG_W: i32 = 300;
const DIALOG_H: i32 = 120;

// Shared-handle aliases for the state the widgets pass around.
type SharedDoc = Rc<RefCell<Doc>>;
type SharedAdjust = Rc<RefCell<Option<Adjust>>>;
type SharedModalHandle = Rc<RefCell<Modal>>;

fn main() {
    let (config, root) = window();
    App::new(config, root).with_theme(Theme::windows_31()).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let (_doc, _adjust, _modal, root) = build_app();
    (WindowConfig::new("Circle Drawer", W, H), root)
}

/// Build the whole widget tree plus the shared state behind it. Returns the
/// shared handles too so tests can drive and inspect the same tree the mock
/// backend renders.
fn build_app() -> (SharedDoc, SharedAdjust, SharedModalHandle, Column) {
    let doc = Rc::new(RefCell::new(Doc::new()));
    // The live diameter being edited while the dialog is open (`None` when it
    // is closed). The dialog's slider writes it; the canvas reads it.
    let adjust: Rc<RefCell<Option<Adjust>>> = Rc::new(RefCell::new(None));

    // Closing the dialog commits the working diameter as one undo step.
    let modal = Rc::new(RefCell::new(Modal::new().on_dismiss({
        let doc = doc.clone();
        let adjust = adjust.clone();
        move |_| {
            if let Some(a) = adjust.borrow_mut().take() {
                let current = doc.borrow().circles().get(a.target).map(|c| c.d);
                if current != Some(a.diameter) {
                    doc.borrow_mut().set_diameter(a.target, a.diameter);
                }
            }
        }
    })));

    let undo = ToolButton::new(
        Button::new(Rect::new(12, 12, 84, 26), "Undo").on_click({
            let doc = doc.clone();
            move |_, _| doc.borrow_mut().undo()
        }),
        {
            let doc = doc.clone();
            move || doc.borrow().can_undo()
        },
    );

    let redo = ToolButton::new(
        Button::new(Rect::new(104, 12, 84, 26), "Redo").on_click({
            let doc = doc.clone();
            move |_, _| doc.borrow_mut().redo()
        }),
        {
            let doc = doc.clone();
            move || doc.borrow().can_redo()
        },
    );

    let toolbar = Container::new(W, CANVAS_RECT.y).add(undo).add(redo);
    let canvas = Canvas::new(doc.clone(), adjust.clone(), modal.clone());

    // The canvas sits in the root column itself, not in a container beside the
    // buttons: its context menu reads the keyboard as an accelerator, and a
    // container only passes keys on to its children while it holds the focus —
    // which, with both buttons disabled until there is something to undo,
    // nothing here does. The modal floats as an overlay so the runtime can host
    // it in its own top-level window via PopupRequest.
    let root = Column::new()
        .add_fixed(toolbar, CANVAS_RECT.y)
        .add_fill(canvas)
        .add_overlay(modal.clone());

    (doc, adjust, modal, root)
}

// ============================================================================
// Doc — the scene plus its snapshot-based undo/redo history.
// ============================================================================

#[derive(Clone, Copy, PartialEq, Eq)]
struct Circle {
    x: i32,
    y: i32,
    d: i32,
}

/// Whole-scene undo history. `history[index]` is the live scene; committing a
/// change truncates any redo tail and pushes a new snapshot.
struct Doc {
    history: Vec<Vec<Circle>>,
    index: usize,
}

impl Doc {
    fn new() -> Self {
        Self {
            history: vec![Vec::new()],
            index: 0,
        }
    }

    fn circles(&self) -> &[Circle] {
        &self.history[self.index]
    }

    /// Push `scene` as the new current snapshot, dropping any redo tail.
    fn commit(&mut self, scene: Vec<Circle>) {
        self.history.truncate(self.index + 1);
        self.history.push(scene);
        self.index += 1;
    }

    fn can_undo(&self) -> bool {
        self.index > 0
    }

    fn can_redo(&self) -> bool {
        self.index + 1 < self.history.len()
    }

    fn undo(&mut self) {
        if self.can_undo() {
            self.index -= 1;
        }
    }

    fn redo(&mut self) {
        if self.can_redo() {
            self.index += 1;
        }
    }

    /// Append a circle of the default diameter, centered at `(x, y)`.
    fn add_circle(&mut self, x: i32, y: i32) {
        let mut scene = self.circles().to_vec();
        scene.push(Circle {
            x,
            y,
            d: DEFAULT_DIAMETER,
        });
        self.commit(scene);
    }

    /// Commit a new diameter for circle `target` as one history step.
    fn set_diameter(&mut self, target: usize, d: i32) {
        let mut scene = self.circles().to_vec();
        if let Some(c) = scene.get_mut(target) {
            c.d = d;
        }
        self.commit(scene);
    }
}

/// The working diameter being edited by the open dialog.
struct Adjust {
    target: usize,
    diameter: i32,
}

/// The circle "nearest to the pointer such that the distance from its center to
/// the pointer is less than its radius", or `None`. Ties break toward the
/// closest center.
fn pick(circles: &[Circle], pointer: Option<Point>) -> Option<usize> {
    let p = pointer?;
    let mut best: Option<usize> = None;
    let mut best_d2 = i64::MAX;
    for (i, c) in circles.iter().enumerate() {
        let r = (c.d / 2) as i64;
        let dx = (p.x - c.x) as i64;
        let dy = (p.y - c.y) as i64;
        let d2 = dx * dx + dy * dy;
        if d2 < r * r && d2 < best_d2 {
            best_d2 = d2;
            best = Some(i);
        }
    }
    best
}

/// Diameter to *render* circle `index` with — the dialog's live working value
/// while that circle is being adjusted, otherwise its stored diameter.
fn render_diameter(index: usize, stored: i32, adjust: Option<&Adjust>) -> i32 {
    match adjust {
        Some(a) if a.target == index => a.diameter,
        _ => stored,
    }
}

/// The circle drawn gray: the one under adjustment, else the menu's target,
/// else the hover pick.
fn highlighted(
    circles: &[Circle],
    pointer: Option<Point>,
    menu_target: Option<usize>,
    adjust: Option<&Adjust>,
) -> Option<usize> {
    if let Some(a) = adjust {
        Some(a.target)
    } else if let Some(target) = menu_target {
        Some(target)
    } else {
        pick(circles, pointer)
    }
}

// ============================================================================
// Canvas — the interactive drawing surface plus its right-click menu, which is
// a `ContextMenu`. The diameter editor lives in a separate `Modal`, not here.
// ============================================================================

struct Canvas {
    doc: SharedDoc,
    adjust: SharedAdjust,
    modal: SharedModalHandle,
    /// Last pointer position inside the canvas, for hover selection.
    pointer: Option<Point>,
    menu: ContextMenu,
    /// Circle the open menu acts on — the one drawn gray while it is up.
    menu_target: Option<usize>,
    /// The circles and the working diameter as `on_update` last saw them:
    /// the undo and redo buttons and the dialog change them, not the canvas.
    shown: (Vec<Circle>, Option<(usize, i32)>),
    /// Polls: `on_update` runs after every event.
    redraw: Redraw,
}

impl Canvas {
    fn new(doc: SharedDoc, adjust: SharedAdjust, modal: SharedModalHandle) -> Self {
        Self {
            redraw: Redraw::polling(),
            doc,
            adjust,
            modal,
            pointer: None,
            menu: ContextMenu::new(),
            menu_target: None,
            shown: (Vec::new(), None),
        }
    }

    /// Open the menu on the circle at `target`. The single item captures clones
    /// of the shared state, so picking it needs nothing from the canvas — which
    /// is all a menu callback could reach anyway.
    fn open_menu(&mut self, pos: Point, target: usize) {
        let (doc, adjust, modal) = (self.doc.clone(), self.adjust.clone(), self.modal.clone());
        self.menu
            .set_items(vec![MenuItem::action("&Adjust diameter..", move |_| {
                open_dialog(&doc, &adjust, &modal, target)
            })]);
        self.menu_target = Some(target);
        self.menu.open_at(pos);
    }
}

/// Open the diameter dialog for `target`, seeding the working diameter from
/// the circle's current size. The dialog body is just a `Container` of
/// standard widgets — a label, the diameter slider (which writes the working
/// diameter live), and a default OK button that dismisses (closing commits
/// the edit). The Container drives focus / Tab / press routing and is valid
/// modal content because its `layout` shifts the widgets to the centered
/// dialog origin; no bespoke dialog-body widget is needed.
fn open_dialog(doc: &SharedDoc, adjust: &SharedAdjust, modal: &SharedModalHandle, target: usize) {
    let current = doc
        .borrow()
        .circles()
        .get(target)
        .map(|c| c.d)
        .unwrap_or(DEFAULT_DIAMETER);
    *adjust.borrow_mut() = Some(Adjust {
        target,
        diameter: current,
    });

    {
        // Controls are authored relative to the dialog's own top-left.
        let adjust = adjust.clone();
        let slider = Slider::new(
            Rect::new(16, 44, DIALOG_W - 32, 20),
            MIN_DIAMETER,
            MAX_DIAMETER,
        )
        .with_value(current)
        .on_change(move |_, _, value| {
            if let Some(a) = adjust.borrow_mut().as_mut() {
                a.diameter = value;
            }
        });
        let ok = Button::new(
            Rect::new((DIALOG_W - 64) / 2, DIALOG_H - 12 - 26, 64, 26),
            "OK",
        )
        .default(true)
        .on_click(|_, cx| cx.request_dismiss());
        let body = Container::new(DIALOG_W, DIALOG_H)
            .add(Label::new(
                Rect::new(16, 14, DIALOG_W - 32, 20),
                "Adjust diameter:",
            ))
            .add(slider)
            .add(ok);

        modal.borrow_mut().show(
            "Adjust diameter",
            Size::new(DIALOG_W, DIALOG_H),
            Box::new(body),
        );
    }
}

impl Canvas {
    fn event_canvas(&mut self, event: &Event, ctx: &mut EventCtx) {
        match *event {
            Event::PointerMove { pos } => {
                // Only repaint when the hovered circle actually changes.
                let before = {
                    let d = self.doc.borrow();
                    pick(d.circles(), self.pointer)
                };
                self.pointer = Some(pos);
                let after = {
                    let d = self.doc.borrow();
                    pick(d.circles(), self.pointer)
                };
                if before != after {
                    ctx.request_paint();
                }
            }
            Event::PointerLeave => {
                if self.pointer.is_some() {
                    self.pointer = None;
                    ctx.request_paint();
                }
            }
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            } => {
                self.pointer = Some(pos);
                self.doc.borrow_mut().add_circle(pos.x, pos.y);
                ctx.request_paint();
            }
            Event::PointerDown {
                pos,
                button: MouseButton::Right,
                ..
            } => {
                self.pointer = Some(pos);
                let target = {
                    let d = self.doc.borrow();
                    pick(d.circles(), Some(pos))
                };
                if let Some(target) = target {
                    self.open_menu(pos, target);
                    ctx.request_paint();
                }
            }
            _ => {}
        }
    }
}

impl Widget for Canvas {
    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.menu);
    }

    fn bounds(&self) -> Rect {
        CANVAS_RECT
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        let c = CANVAS_RECT;
        painter.fill_rect(c, theme.background);
        painter.sunken_bevel(c, theme.highlight, theme.shadow);
        painter.stroke_rect(c, theme.border);

        let saved = painter.push_clip(c.inset(1));
        let doc = self.doc.borrow();
        let circles = doc.circles();
        let adjust = self.adjust.borrow();
        let hi = highlighted(circles, self.pointer, self.menu_target, adjust.as_ref());
        for (i, circle) in circles.iter().enumerate() {
            let r = render_diameter(i, circle.d, adjust.as_ref()) / 2;
            if Some(i) == hi {
                fill_disk(painter, circle.x, circle.y, r, selected_fill(theme));
            }
            draw_circle_outline(painter, circle.x, circle.y, r, theme.text);
        }
        painter.restore_clip(saved);
        // Nothing lands on the canvas here — this is where the open menu
        // measures itself for the popup window it draws into.
        self.menu.paint(painter, theme);
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.menu.paint_overlay(painter, theme);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if self.menu.is_open() {
            self.menu.event(event, ctx);
            if !self.menu.is_open() {
                self.menu_target = None;
                ctx.request_paint();
            }
            // Only a right-press outside gets past the open menu, and it is
            // meant to: it opens a fresh menu on whatever it landed on.
            if ctx.is_consumed() {
                return;
            }
        }
        self.event_canvas(event, ctx);
    }

    /// Repaint the canvas when the history or the dialog changed what it
    /// shows; what the canvas changes itself, it repaints in `event`.
    fn on_update(&mut self, ctx: &mut EventCtx) {
        let adjust = self
            .adjust
            .borrow()
            .as_ref()
            .map(|a| (a.target, a.diameter));
        let doc = self.doc.borrow();
        if doc.circles() != self.shown.0.as_slice() || adjust != self.shown.1 {
            self.shown = (doc.circles().to_vec(), adjust);
            ctx.request_paint_rect(CANVAS_RECT);
        }
        drop(doc);
    }

    fn captures_pointer(&self) -> bool {
        // Keep events flowing here while the menu is up so it behaves modally.
        // (The diameter dialog is a real modal window handled by the runtime.)
        self.menu.is_open()
    }

    // The canvas never holds the focus, so this is how the open menu gets the
    // keyboard: Escape, the arrows, Enter and its mnemonics.
    fn accepts_accelerators(&self) -> bool {
        self.menu.accepts_accelerators()
    }

    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.menu.collect_popups(out);
    }
}

/// Midpoint-circle outline at logical center `(cx, cy)`, radius `r`.
fn draw_circle_outline(painter: &mut Painter, cx: i32, cy: i32, r: i32, color: Color) {
    if r <= 0 {
        painter.pixel(cx, cy, color);
        return;
    }
    let mut x = r;
    let mut y = 0;
    let mut err = 1 - r;
    while x >= y {
        for (px, py) in [
            (cx + x, cy + y),
            (cx - x, cy + y),
            (cx + x, cy - y),
            (cx - x, cy - y),
            (cx + y, cy + x),
            (cx - y, cy + x),
            (cx + y, cy - x),
            (cx - y, cy - x),
        ] {
            painter.pixel(px, py, color);
        }
        y += 1;
        if err < 0 {
            err += 2 * y + 1;
        } else {
            x -= 1;
            err += 2 * (y - x) + 1;
        }
    }
}

/// Filled disk drawn as horizontal spans — the gray selection fill.
fn fill_disk(painter: &mut Painter, cx: i32, cy: i32, r: i32, color: Color) {
    if r <= 0 {
        return;
    }
    let r2 = (r as i64) * (r as i64);
    for dy in -r..=r {
        let dy2 = (dy as i64) * (dy as i64);
        let half = ((r2 - dy2) as f64).sqrt() as i32;
        painter.h_line(cx - half, cy + dy, half * 2 + 1, color);
    }
}

// ============================================================================
// ToolButton — a Button that pulls its enabled flag from a predicate (here,
// `Doc::can_undo` / `can_redo`) in its `on_update`. Same pattern as the crud
// example: the buttons reflect the live history state without anyone pushing
// into them, and they never mutate themselves from inside their own click
// handler.
// ============================================================================

struct ToolButton {
    button: Button,
    enabled: Box<dyn Fn() -> bool>,
    /// Polls: `on_update` runs after every event.
    redraw: Redraw,
}

impl ToolButton {
    fn new(button: Button, enabled: impl Fn() -> bool + 'static) -> Self {
        Self {
            redraw: Redraw::polling(),
            button,
            enabled: Box::new(enabled),
        }
    }
}

impl Widget for ToolButton {
    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.button);
    }

    fn bounds(&self) -> Rect {
        self.button.bounds()
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        self.button.paint(painter, theme);
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.button.event(event, ctx);
    }
    /// Enable or disable the button as the history says now. The button
    /// repaints itself if that changed it.
    fn on_update(&mut self, _ctx: &mut EventCtx) {
        self.button.set_enabled((self.enabled)());
    }
    fn captures_pointer(&self) -> bool {
        self.button.captures_pointer()
    }
    fn focusable(&self) -> bool {
        (self.enabled)()
    }
    fn set_focused(&mut self, focused: bool) {
        self.button.set_focused(focused);
    }
    fn layout(&mut self, bounds: Rect) {
        self.button.layout(bounds);
    }
}

// ============================================================================
// Tests — the history and hit-testing logic is pure, so it runs headless and
// doubles as documentation of the 7GUIs undo/redo and selection rules.
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use saudade::{Key, NamedKey, PopupKind};

    fn circle(x: i32, y: i32, d: i32) -> Circle {
        Circle { x, y, d }
    }

    #[test]
    fn create_then_undo_redo_walks_the_history() {
        let mut doc = Doc::new();
        assert!(!doc.can_undo() && !doc.can_redo());

        doc.add_circle(100, 100);
        doc.add_circle(200, 150);
        assert_eq!(doc.circles().len(), 2);
        assert!(doc.can_undo() && !doc.can_redo());

        doc.undo();
        assert_eq!(doc.circles().len(), 1);
        doc.undo();
        assert_eq!(doc.circles().len(), 0);
        assert!(!doc.can_undo() && doc.can_redo());

        doc.redo();
        doc.redo();
        assert_eq!(doc.circles().len(), 2);
        assert!(!doc.can_redo());
    }

    #[test]
    fn a_new_change_drops_the_redo_tail() {
        let mut doc = Doc::new();
        doc.add_circle(100, 100);
        doc.add_circle(200, 150);
        doc.undo(); // back to 1 circle, redo available
        assert!(doc.can_redo());
        doc.add_circle(300, 300); // diverge
        assert!(!doc.can_redo());
        assert_eq!(doc.circles().len(), 2);
    }

    #[test]
    fn diameter_adjustment_is_one_undoable_step() {
        let mut doc = Doc::new();
        doc.add_circle(100, 100); // diameter == DEFAULT_DIAMETER
        let before = doc.circles()[0].d;
        doc.set_diameter(0, 90);
        assert_eq!(doc.circles()[0].d, 90);
        doc.undo();
        assert_eq!(doc.circles()[0].d, before); // one step back to the old size
        assert_eq!(doc.circles().len(), 1); // the circle itself is still there
    }

    #[test]
    fn pick_selects_the_nearest_circle_within_its_radius() {
        let circles = [circle(100, 100, 40), circle(160, 100, 40)];
        // Inside the first circle only.
        assert_eq!(pick(&circles, Some(Point::new(105, 100))), Some(0));
        // In the overlap region, nearer the second center.
        assert_eq!(pick(&circles, Some(Point::new(150, 100))), Some(1));
        // Outside every radius.
        assert_eq!(pick(&circles, Some(Point::new(300, 300))), None);
        // No pointer at all.
        assert_eq!(pick(&circles, None), None);
    }

    // The context menu reads the keyboard though the canvas never holds the
    // focus: Escape closes it, and Down + Enter picks its item.
    #[test]
    fn the_context_menu_takes_the_keyboard() {
        use saudade::mock::MockBackend;

        fn key(root: &mut Column, backend: &MockBackend, named: NamedKey) {
            let event = Event::KeyDown {
                key: Key::Named(named),
                modifiers: Default::default(),
            };
            backend.dispatch(root, &event);
            backend.render(root);
        }
        fn open_menu(root: &mut Column, backend: &MockBackend) {
            let event = Event::PointerDown {
                pos: Point::new(200, 200),
                button: MouseButton::Right,
                modifiers: Default::default(),
            };
            backend.dispatch(root, &event);
            backend.render(root);
        }
        fn menu_open(root: &Column) -> bool {
            let mut popups = Vec::new();
            root.collect_popups(&mut popups);
            popups.iter().any(|p| p.kind == PopupKind::Popup)
        }

        let (doc, _adjust, modal, mut root) = build_app();
        let backend = MockBackend::new(W, H);
        // As the runtime does on startup.
        root.focus_first();
        backend.render(&mut root);
        doc.borrow_mut().add_circle(200, 200);

        open_menu(&mut root, &backend);
        assert!(menu_open(&root));
        key(&mut root, &backend, NamedKey::Escape);
        assert!(!menu_open(&root), "Escape closes the menu");

        open_menu(&mut root, &backend);
        key(&mut root, &backend, NamedKey::Down);
        key(&mut root, &backend, NamedKey::Enter);
        assert!(!menu_open(&root));
        assert!(modal.borrow().is_open(), "Enter fires 'Adjust diameter..'");
    }

    // Drive the whole create → hover → right-click menu → modal dialog →
    // slider drag → dismiss → undo flow through the mock backend, rendering at
    // each step. This exercises the `ContextMenu` and its popup window, the real
    // modal dialog (its popup-pass painting and event routing through `Modal`),
    // the shared working-diameter state, and the commit-on-close undo batching.
    #[test]
    fn interactive_flow_renders_without_panicking() {
        use saudade::mock::MockBackend;

        fn down(x: i32, y: i32, button: MouseButton) -> Event {
            Event::PointerDown {
                pos: Point::new(x, y),
                button,
                modifiers: Default::default(),
            }
        }

        let (doc, adjust, modal, mut root) = build_app();
        let backend = MockBackend::new(W, H);
        backend.render(&mut root);

        // Create a circle, then hover its center.
        backend.dispatch(&mut root, &down(200, 200, MouseButton::Left));
        backend.dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(200, 200),
            },
        );
        backend.render(&mut root);
        assert_eq!(doc.borrow().circles().len(), 1);

        // Right-click the circle → context menu; click its item → modal dialog.
        backend.dispatch(&mut root, &down(200, 200, MouseButton::Right));
        backend.render(&mut root);
        backend.dispatch(&mut root, &down(210, 210, MouseButton::Left));
        backend.render(&mut root); // renders the dialog via the popup pass
        assert!(modal.borrow().is_open());
        assert!(adjust.borrow().is_some());

        // Drag the dialog's slider (it lives at the dialog's centered rect).
        // 90 + (400-120)/2 = 90,140 origin; the slider spans the body width.
        backend.dispatch(&mut root, &down(200, 189, MouseButton::Left));
        backend.dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(250, 189),
            },
        );
        backend.dispatch(
            &mut root,
            &Event::PointerUp {
                pos: Point::new(250, 189),
                button: MouseButton::Left,
                modifiers: Default::default(),
            },
        );
        backend.render(&mut root);

        // Close the dialog with Escape → commits the new diameter as one step.
        backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::Escape),
                modifiers: Default::default(),
            },
        );
        backend.render(&mut root);
        assert!(!modal.borrow().is_open());
        {
            let d = doc.borrow();
            assert_eq!(d.circles().len(), 1);
            let diameter = d.circles()[0].d;
            assert_ne!(diameter, DEFAULT_DIAMETER);
            assert!((MIN_DIAMETER..=MAX_DIAMETER).contains(&diameter));
            assert!(d.can_undo());
        }

        // Undo the diameter change (button fires on release).
        backend.dispatch(&mut root, &down(54, 25, MouseButton::Left));
        backend.dispatch(
            &mut root,
            &Event::PointerUp {
                pos: Point::new(54, 25),
                button: MouseButton::Left,
                modifiers: Default::default(),
            },
        );
        backend.render(&mut root);
        let d = doc.borrow();
        assert_eq!(d.circles().len(), 1);
        assert_eq!(d.circles()[0].d, DEFAULT_DIAMETER);
        assert!(d.can_redo());
    }
}
