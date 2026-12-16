//! A dialog opened over another one — a message box shown from a custom dialog
//! — closes on Escape on its own: the dialog beneath stays open until it gets
//! an Escape of its own.

use std::cell::RefCell;
use std::rc::Rc;

use saudade::mock::MockBackend;
use saudade::{
    Color, Column, Dialog, Event, FontSet, Key, Modal, Modifiers, NamedKey, Painter, PopupKind,
    PopupRequest, Rect, Size, Theme, Widget,
};

const PARENT: Rect = Rect::new(0, 0, 400, 320);

/// A window with a custom dialog open whose content holds a message box, both
/// shared so the test can show them, both open.
fn nested_dialogs() -> (Column, Rc<RefCell<Modal>>, Rc<RefCell<Dialog>>) {
    let inner = Rc::new(RefCell::new(Dialog::new()));
    let body = Column::new().add_overlay(inner.clone());
    let outer = Rc::new(RefCell::new(Modal::new()));
    let mut root = Column::new().add_overlay(outer.clone());
    root.layout(PARENT); // establish parent bounds
    outer
        .borrow_mut()
        .show_sized("Outer", Size::new(240, 160), body);
    root.layout(PARENT); // lay the content out
    inner
        .borrow_mut()
        .show_info("Inner", "Shown over the outer dialog.");
    root.layout(PARENT);
    (root, outer, inner)
}

fn escape() -> Event {
    Event::KeyDown {
        key: Key::Named(NamedKey::Escape),
        modifiers: Modifiers::default(),
    }
}

fn dialogs(root: &Column) -> usize {
    let mut popups = Vec::new();
    root.collect_popups(&mut popups);
    popups
        .iter()
        .filter(|p| p.kind == PopupKind::Dialog)
        .count()
}

#[test]
fn escape_closes_only_the_dialog_on_top() {
    let (mut root, outer, inner) = nested_dialogs();
    let backend = MockBackend::new(PARENT.w, PARENT.h);
    // The message box measured its message as it was shown: both windows are
    // asked for before anything is painted.
    assert_eq!(dialogs(&root), 2);
    backend.render(&mut root);
    assert_eq!(dialogs(&root), 2);

    backend.dispatch(&mut root, &escape());
    assert!(!inner.borrow().is_open(), "Escape closes the message box");
    assert!(outer.borrow().is_open(), "the dialog beneath stays open");
    assert_eq!(dialogs(&root), 1);

    backend.dispatch(&mut root, &escape());
    assert!(
        !outer.borrow().is_open(),
        "a second Escape closes that one too"
    );
}

/// Fills whatever it is laid out at with one color.
struct Fill(Color, Rect);

impl Widget for Fill {
    fn bounds(&self) -> Rect {
        self.1
    }
    fn layout(&mut self, bounds: Rect) {
        self.1 = bounds;
    }
    fn paint(&mut self, painter: &mut Painter, _theme: &Theme) {
        painter.fill_rect(self.1, self.0);
    }
}

#[test]
fn a_dialog_over_one_of_its_size_paints_only_its_own_window() {
    // The inner dialog is centered in the outer one's client area, which is
    // as big as it is: both windows are at the same place.
    let inner = Rc::new(RefCell::new(Modal::new()));
    let body = Column::new().add_overlay(inner.clone());
    let outer = Rc::new(RefCell::new(Modal::new()));
    let mut root = Column::new().add_overlay(outer.clone());
    root.layout(PARENT);
    outer
        .borrow_mut()
        .show_sized("Outer", Size::new(200, 100), body);
    root.layout(PARENT);
    let red = Color::rgb(255, 0, 0);
    inner.borrow_mut().show_sized(
        "Inner",
        Size::new(200, 100),
        Fill(red, Rect::new(0, 0, 0, 0)),
    );
    root.layout(PARENT);

    let mut popups = Vec::new();
    root.collect_popups(&mut popups);
    let [outer_req, inner_req] = popups.as_slice() else {
        panic!("two dialog windows, got {popups:?}");
    };
    assert_eq!(outer_req.rect, inner_req.rect);

    let theme = Theme::default();
    let pass = |req: &PopupRequest, root: &mut Column| {
        let mut pixels = vec![0u32; (PARENT.w * PARENT.h) as usize];
        let painter = Painter::with_popup_anchor(
            &mut pixels,
            PARENT.w,
            PARENT.h,
            1.0,
            0,
            0,
            FontSet::default(),
            Some(req.rect),
        );
        let mut painter = painter.with_popup_id(req.id);
        root.paint_overlay(&mut painter, &theme);
        pixels
    };
    assert!(
        !pass(outer_req, &mut root).contains(&red.0),
        "the outer window shows none of the inner one's body"
    );
    assert!(
        pass(inner_req, &mut root).contains(&red.0),
        "the inner window shows its body"
    );
}
