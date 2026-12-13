//! Repaint requests that don't wait for an event: a widget's [`Redraw`]
//! handle.
//!
//! The model is FLTK's. A widget whose look can change outside its own
//! [`event`](crate::Widget::event) — a setter called from another widget's
//! handler, a menu item, a timer — owns a [`Redraw`] and calls
//! [`Redraw::request`] when it changes. The request marks the widget and, on
//! the way up, every ancestor that owns a handle, up to the window's root. After
//! the event the runtime walks down only the marked branches, collects where
//! each marked widget was and is painted, and repaints that.
//!
//! The runtime finds a widget's children through
//! [`Widget::for_each_child`](crate::Widget::for_each_child) and its handle
//! through [`Widget::redraw_handle`](crate::Widget::redraw_handle). It links
//! every handle to the nearest ancestor that has one — or to the window — the
//! first time it sees the tree and whenever a handle was created since. A
//! widget without a handle is passed through: its children link to whatever
//! is above it.
//!
//! A request from a handle that isn't linked to a window — a widget nothing
//! visits, one whose parent has no `for_each_child`, one taken out of the
//! tree — repaints the whole window: it can't say where it shows, if at all,
//! so it is treated like [`EventCtx::request_paint`](crate::EventCtx::request_paint).

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::damage::Damage;
use crate::event::EventCtx;
use crate::geometry::Rect;
use crate::widget::Widget;

/// The widget itself is to be repainted: where it is painted now, and where it
/// was last painted.
const SELF: u8 = 1;
/// A descendant has asked for something.
const CHILD: u8 = 1 << 1;
/// The whole window is to be repainted.
const FULL: u8 = 1 << 2;
/// [`Node::rects`] holds rectangles to repaint.
const RECTS: u8 = 1 << 3;
/// The node is in [`UNLINKED`], to be checked once the tree is linked again.
const PENDING: u8 = 1 << 4;

thread_local! {
    /// A handle has been created, or has asked for something without being
    /// linked: the tree has to be linked again before the next collection.
    static RELINK: Cell<bool> = const { Cell::new(false) };
    /// Handles that asked for something while they weren't linked to a
    /// window. Those still not linked once the tree has been linked again
    /// repaint the whole window.
    static UNLINKED: RefCell<Vec<Weak<Node>>> = const { RefCell::new(Vec::new()) };
}

struct Node {
    flags: Cell<u8>,
    rects: Cell<Damage>,
    /// Where the widget was painted, as far as the runtime knows: its
    /// [`paint_bounds`](crate::Widget::paint_bounds) when it was last linked or
    /// collected. A widget that moved repaints there as well.
    painted: Cell<Option<Rect>>,
    parent: RefCell<Weak<Node>>,
    /// A window's root, which no widget owns.
    root: bool,
    /// The widget wants [`Widget::on_update`](crate::Widget::on_update) after
    /// every event.
    polls: bool,
    /// A descendant wants `on_update`; worked out each time the tree is
    /// linked.
    poll_child: Cell<bool>,
}

impl Node {
    fn new(root: bool, polls: bool) -> Rc<Self> {
        Rc::new(Self {
            flags: Cell::new(0),
            rects: Cell::new(Damage::NONE),
            painted: Cell::new(None),
            parent: RefCell::new(Weak::new()),
            root,
            polls,
            poll_child: Cell::new(false),
        })
    }

    fn set(&self, bits: u8) {
        self.flags.set(self.flags.get() | bits);
    }

    /// Mark the node with `bits` and every ancestor as having a marked
    /// descendant, up to the root — which also takes [`FULL`]. A node that
    /// doesn't reach a root is noted down for the next collection.
    fn mark(self: &Rc<Self>, bits: u8) {
        self.set(bits);
        let mut parent = self.parent.borrow().upgrade();
        while let Some(node) = parent {
            if node.root {
                node.set(CHILD | (bits & FULL));
                return;
            }
            node.set(CHILD);
            parent = node.parent.borrow().upgrade();
        }
        if self.flags.get() & PENDING == 0 {
            self.set(PENDING);
            UNLINKED.with_borrow_mut(|unlinked| unlinked.push(Rc::downgrade(self)));
        }
        RELINK.set(true);
    }

    fn reaches_root(&self) -> bool {
        let mut parent = self.parent.borrow().upgrade();
        while let Some(node) = parent {
            if node.root {
                return true;
            }
            parent = node.parent.borrow().upgrade();
        }
        false
    }
}

/// A widget's way to ask for a repaint from anywhere — a setter, another
/// widget's handler, a menu item, a timer — without an
/// [`EventCtx`](crate::EventCtx) at hand.
///
/// A widget whose look can change outside its own
/// [`event`](crate::Widget::event) keeps one, hands it out from
/// [`Widget::redraw_handle`](crate::Widget::redraw_handle), and calls
/// [`request`](Self::request) whenever it changes:
///
/// ```
/// # use saudade::*;
/// struct Gauge { rect: Rect, value: u32, redraw: Redraw }
///
/// impl Gauge {
///     fn set_value(&mut self, value: u32) {
///         if value != self.value {
///             self.value = value;
///             self.redraw.request();
///         }
///     }
/// }
///
/// impl Widget for Gauge {
///     fn bounds(&self) -> Rect { self.rect }
///     fn redraw_handle(&self) -> Option<&Redraw> { Some(&self.redraw) }
///     fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
///         painter.text(self.rect.x, self.rect.y, &self.value.to_string(), theme.font_size, theme.text);
///     }
/// }
/// ```
///
/// Every container between the widget and the window has to let the runtime
/// reach it, through [`Widget::for_each_child`](crate::Widget::for_each_child).
/// A request from a widget the runtime can't reach repaints the whole window.
///
/// Clones share the one handle, so a handler can hold on to the handle of the
/// widget it changes and ask for its repaint: what FLTK does with
/// `widget->redraw()`.
#[derive(Clone)]
pub struct Redraw(Rc<Node>);

impl Default for Redraw {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for Redraw {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Redraw")
            .field("polls", &self.0.polls)
            .finish_non_exhaustive()
    }
}

impl Redraw {
    /// A handle, linked to the window the next time the runtime looks at the
    /// tree.
    pub fn new() -> Self {
        RELINK.set(true);
        Self(Node::new(false, false))
    }

    /// A handle for a widget that wants
    /// [`Widget::on_update`](crate::Widget::on_update) after every event: one
    /// that shows state it can't hear change — a model shared with other
    /// widgets, say — and compares there.
    pub fn polling() -> Self {
        RELINK.set(true);
        Self(Node::new(false, true))
    }

    /// Repaint the widget: its
    /// [`paint_bounds`](crate::Widget::paint_bounds) as they are when the
    /// runtime collects the request, after the event — and, if the widget has
    /// moved, as they were when it was last painted.
    pub fn request(&self) {
        self.0.mark(SELF);
    }

    /// Repaint `rect`, in the same logical coordinates as the widget's bounds:
    /// for a change that shows in only part of the widget, or outside it.
    pub fn request_rect(&self, rect: Rect) {
        if rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let mut rects = self.0.rects.get();
        rects.add(rect);
        self.0.rects.set(rects);
        self.0.mark(RECTS);
    }

    /// Repaint the whole window: for a change that moves things about, or
    /// shows in a window of its own — a dialog opening.
    pub fn request_full(&self) {
        self.0.mark(FULL);
    }
}

/// What the runtime keeps of a window to collect its widgets' requests: the
/// root their handles link to.
pub(crate) struct WindowRedraw {
    root: Rc<Node>,
    linked: Cell<bool>,
    /// See [`App::repaint_after_handlers`](crate::App::repaint_after_handlers).
    repaint_after_handlers: bool,
}

impl WindowRedraw {
    pub(crate) fn new(repaint_after_handlers: bool) -> Self {
        Self {
            root: Node::new(true, false),
            linked: Cell::new(false),
            repaint_after_handlers,
        }
    }

    pub(crate) fn set_repaint_after_handlers(&mut self, on: bool) {
        self.repaint_after_handlers = on;
    }

    /// After an event, and once before the first frame: link the tree if it
    /// needs it, call [`Widget::on_update`] on the widgets that poll, and add
    /// what the tree's handles asked for to `ctx` — rectangles to its damage,
    /// or the whole window.
    pub(crate) fn update(&self, root: &mut dyn Widget, ctx: &mut EventCtx) {
        let mut out = Collected::default();
        if !self.linked.get() || RELINK.take() {
            self.link(root, &mut out);
        }
        if self.root.poll_child.get() {
            poll(root, ctx);
        }
        let flags = self.root.flags.replace(0);
        if flags & CHILD != 0 {
            collect(root, &mut out);
        }
        if flags & FULL != 0 {
            out.full = true;
        }
        // A handle that asked for something during `on_update` without being
        // linked can't say where it shows either.
        settle_unlinked(&mut out);
        if self.repaint_after_handlers && ctx.handler_ran {
            out.full = true;
        }
        if out.full {
            ctx.request_paint();
        } else {
            ctx.damage.merge(&out.damage);
        }
    }

    /// The window is about to be painted whole, which shows whatever the
    /// handles asked for: forget it, and note where every widget is painted
    /// now. A resize lays everything out again, and every widget that moved
    /// asks to be repainted, which would otherwise repaint the window once
    /// more after the event that follows.
    pub(crate) fn painting_whole(&self, root: &mut dyn Widget) {
        self.root.flags.set(0);
        self.link(root, &mut Collected::default());
    }

    /// Link every handle in the tree to its nearest ancestor that has one, or
    /// to the root, collecting what they asked for on the way.
    fn link(&self, root: &mut dyn Widget, out: &mut Collected) {
        self.root.poll_child.set(false);
        link(root, &self.root, out);
        self.linked.set(true);
        RELINK.set(false);
        settle_unlinked(out);
    }
}

/// Go through the handles that asked for something while they weren't linked
/// to a window. Any that still aren't, now that the tree has been linked,
/// can't say where they show, if at all: the whole window is repainted.
fn settle_unlinked(out: &mut Collected) {
    UNLINKED.with_borrow_mut(|unlinked| {
        for node in unlinked.drain(..).filter_map(|node| node.upgrade()) {
            node.flags.set(node.flags.get() & !PENDING);
            if !node.reaches_root() {
                node.flags.set(0);
                node.rects.set(Damage::NONE);
                out.full = true;
            }
        }
    });
}

#[derive(Default)]
struct Collected {
    damage: Damage,
    full: bool,
}

fn handle(widget: &dyn Widget) -> Option<Rc<Node>> {
    widget.redraw_handle().map(|redraw| redraw.0.clone())
}

fn link(widget: &mut dyn Widget, parent: &Rc<Node>, out: &mut Collected) {
    match handle(widget) {
        // A wrapper that hands out the handle of the widget it wraps, and
        // visits it too, is passed through rather than made its own parent.
        Some(node) if !Rc::ptr_eq(&node, parent) => {
            *node.parent.borrow_mut() = Rc::downgrade(parent);
            take(widget, &node, out);
            node.poll_child.set(false);
            widget.for_each_child(&mut |child| link(child, &node, out));
            if node.polls || node.poll_child.get() {
                parent.poll_child.set(true);
            }
        }
        _ => widget.for_each_child(&mut |child| link(child, parent, out)),
    }
}

fn collect(widget: &mut dyn Widget, out: &mut Collected) {
    match handle(widget) {
        Some(node) => {
            let flags = node.flags.get();
            if flags & !PENDING == 0 {
                return;
            }
            take(widget, &node, out);
            if flags & CHILD != 0 {
                widget.for_each_child(&mut |child| collect(child, out));
            }
        }
        None => widget.for_each_child(&mut |child| collect(child, out)),
    }
}

/// Add what `node`, `widget`'s handle, asked for to `out`, and clear it.
fn take(widget: &dyn Widget, node: &Node, out: &mut Collected) {
    let flags = node.flags.get();
    node.flags.set(flags & PENDING);
    let now = widget.paint_bounds();
    if flags & SELF != 0 {
        if let Some(was) = node.painted.get() {
            out.damage.add(was);
        }
        out.damage.add(now);
    }
    if flags & RECTS != 0 {
        out.damage.merge(&node.rects.replace(Damage::NONE));
    }
    if flags & FULL != 0 {
        out.full = true;
    }
    node.painted.set(Some(now));
}

fn poll(widget: &mut dyn Widget, ctx: &mut EventCtx) {
    let wants = widget
        .redraw_handle()
        .map(|redraw| (redraw.0.polls, redraw.0.poll_child.get()));
    match wants {
        Some((polls, poll_child)) => {
            if polls {
                widget.on_update(ctx);
            }
            if poll_child {
                widget.for_each_child(&mut |child| poll(child, ctx));
            }
        }
        None => widget.for_each_child(&mut |child| poll(child, ctx)),
    }
}
