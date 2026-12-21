//! Repaint requests that don't wait for an event: a widget's [`Redraw`]
//! handle.
//!
//! A widget whose look can change outside its own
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
//! A widget the runtime can't reach — one inside a widget of the app's own
//! that has no `for_each_child` — still repaints only what it asked for, as
//! long as that says where: a [`Redraw::request_rect`], or a
//! [`Redraw::request`] from a built-in widget, which notes where it was
//! painted. Anything else — a request from a widget that was never painted,
//! or one that moved — repaints the whole window, as
//! [`EventCtx::request_paint`](crate::EventCtx::request_paint) does.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use crate::damage::Damage;
use crate::event::EventCtx;
use crate::geometry::Rect;
use crate::widget::{Pane, Widget};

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
/// The widget moved: where it is painted now is known only to the widget.
const MOVED: u8 = 1 << 5;
/// The node hangs straight off a window's root, which keeps it in
/// [`Node::direct`]: the runtime found no way to it through the tree, but it
/// was painted in the window, or asked for something while that window was
/// being looked at.
const DIRECT: u8 = 1 << 6;

thread_local! {
    /// A handle has been created, or has asked for something without being
    /// linked: the tree has to be linked again before the next collection.
    static RELINK: Cell<bool> = const { Cell::new(false) };
    /// Handles that asked for something while they weren't linked to a
    /// window. Those still not linked once the tree has been linked again
    /// are hung straight off the window's root (see [`DIRECT`]).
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
    /// On a root: the [`DIRECT`] nodes hanging off it.
    direct: RefCell<Vec<Weak<Node>>>,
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
            direct: RefCell::new(Vec::new()),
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

    /// Hang the node straight off `root`, a window's.
    fn attach(self: &Rc<Self>, root: &Rc<Node>) {
        *self.parent.borrow_mut() = Rc::downgrade(root);
        self.set(DIRECT);
        root.direct.borrow_mut().push(Rc::downgrade(self));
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
/// The runtime reaches the widget through the containers'
/// [`Widget::for_each_child`](crate::Widget::for_each_child). A widget it
/// can't reach can't say where it is: there, a `request` repaints the whole
/// window, and [`request_rect`](Self::request_rect) — which says where — is
/// the one to use. A widget of the app's own that only ever asks with
/// `request_rect` needn't hand out its handle at all:
///
/// ```
/// # use saudade::*;
/// struct Lamp { rect: Rect, on: bool, redraw: Redraw }
///
/// impl Lamp {
///     fn set_on(&mut self, on: bool) {
///         if on != self.on {
///             self.on = on;
///             self.redraw.request_rect(self.rect);
///         }
///     }
/// }
/// ```
///
/// Clones share the one handle, so a handler can hold on to the handle of the
/// widget it changes and ask for its repaint.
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
    /// moved, as they were when it was last painted. That takes a widget the
    /// runtime can reach; for one it can't, this repaints the whole window.
    pub fn request(&self) {
        self.0.mark(SELF);
    }

    /// [`request`](Self::request), for a widget that moved: one the runtime
    /// can't reach, which knows only where it was painted, repaints the whole
    /// window rather than leave its new place unpainted.
    pub(crate) fn request_moved(&self) {
        self.0.mark(SELF | MOVED);
    }

    /// The widget was painted at `bounds` in the window whose root is
    /// `root`: a request of a widget the runtime can't reach repaints there.
    pub(crate) fn painted_in(&self, root: &Redraw, bounds: Rect) {
        let node = &self.0;
        node.painted.set(Some(bounds));
        if node.parent.borrow().upgrade().is_none() {
            node.attach(&root.0);
        }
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
    /// See [`App::with_repaint_after_handlers`](crate::App::with_repaint_after_handlers).
    repaint_after_handlers: bool,
    /// The root's panes as they were after the last event (see
    /// [`Widget::collect_panes`]).
    panes: RefCell<Vec<Pane>>,
    /// The window shows its panes on surfaces of their own, which move and
    /// stack without the window being repainted: a pane that moved only marks
    /// [`Self::panes_moved`].
    panes_on_surfaces: Cell<bool>,
    /// A pane moved, came, went or changed places since the backend last
    /// looked.
    panes_moved: Cell<bool>,
}

impl WindowRedraw {
    pub(crate) fn new(repaint_after_handlers: bool) -> Self {
        Self {
            root: Node::new(true, false),
            linked: Cell::new(false),
            repaint_after_handlers,
            panes: RefCell::new(Vec::new()),
            panes_on_surfaces: Cell::new(false),
            panes_moved: Cell::new(false),
        }
    }

    /// Whether the window shows its panes on surfaces of their own (see
    /// [`Self::panes_moved`]) or paints them into itself, where a pane that
    /// moved is repainted where it was and where it is.
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) fn set_panes_on_surfaces(&self, on: bool) {
        self.panes_on_surfaces.set(on);
    }

    /// Whether a pane moved, came, went or changed places since the last
    /// call, on a window that shows its panes on surfaces of their own.
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) fn take_panes_moved(&self) -> bool {
        self.panes_moved.replace(false)
    }

    /// Look at the root's panes after an event: one that moved, came, went
    /// or changed places with another changes what the window shows there,
    /// without the app having to say so. On surfaces of their own that is
    /// for the backend to put right (see [`Self::take_panes_moved`]); painted
    /// into the window, it is repainted where the pane was and where it is.
    fn track_panes(&self, root: &dyn Widget, ctx: &mut EventCtx) {
        let mut now = Vec::new();
        root.collect_panes(&mut now);
        let mut old = self.panes.borrow_mut();
        if *old == now {
            return;
        }
        let damage = pane_changes(&old, &now);
        *old = now;
        if self.panes_on_surfaces.get() {
            self.panes_moved.set(true);
        } else {
            ctx.damage.merge(&damage);
        }
    }

    pub(crate) fn set_repaint_after_handlers(&mut self, on: bool) {
        self.repaint_after_handlers = on;
    }

    /// The handle a painter of the window's main pass hands the widgets'
    /// handles, for them to note where they were painted (see
    /// [`Painter::track`](crate::Painter::track)).
    pub(crate) fn root_handle(&self) -> Redraw {
        Redraw(self.root.clone())
    }

    /// After an event, and once before the first frame: settle which button
    /// shows as the default, link the tree if it needs it, call
    /// [`Widget::on_update`] on the widgets that poll, and add
    /// what the tree's handles asked for to `ctx` — rectangles to its damage,
    /// or the whole window.
    pub(crate) fn update(&self, root: &mut dyn Widget, ctx: &mut EventCtx) {
        // The focus may have moved onto a button, or off one, which then
        // shows as the default in place of the default button, or stops to.
        crate::widget::show_default_button(root);
        let mut out = Collected::default();
        if !self.linked.get() || RELINK.take() {
            self.link(root, &mut out);
        }
        if self.root.poll_child.get() {
            poll(root, ctx);
        }
        if std::mem::take(&mut ctx.layout_requested) {
            let bounds = root.bounds();
            root.layout(bounds);
            ctx.request_paint();
        }
        let flags = self.root.flags.replace(0);
        if flags & CHILD != 0 {
            collect(root, &mut out);
            collect_direct(&self.root, &mut out);
        }
        if flags & FULL != 0 {
            out.full = true;
        }
        // A handle that asked for something during `on_update` without being
        // linked.
        settle_unlinked(&self.root, &mut out);
        if self.repaint_after_handlers && ctx.handler_ran {
            out.full = true;
        }
        if out.full {
            ctx.request_paint();
        } else {
            ctx.damage.merge(&out.damage);
        }
        self.track_panes(root, ctx);
    }

    /// The window is about to be painted whole, which shows whatever the
    /// handles asked for: forget it, and note where every widget is painted
    /// now. A resize lays everything out again, and every widget that moved
    /// asks to be repainted, which would otherwise repaint the window once
    /// more after the event that follows.
    pub(crate) fn painting_whole(&self, root: &mut dyn Widget) {
        self.root.flags.set(0);
        self.link(root, &mut Collected::default());
        collect_direct(&self.root, &mut Collected::default());
    }

    /// Link every handle in the tree to its nearest ancestor that has one, or
    /// to the root, collecting what they asked for on the way.
    fn link(&self, root: &mut dyn Widget, out: &mut Collected) {
        self.root.poll_child.set(false);
        link(root, &self.root, out);
        self.linked.set(true);
        RELINK.set(false);
        settle_unlinked(&self.root, out);
    }
}

/// Go through the handles that asked for something while they weren't linked
/// to a window. Any that still aren't, now that the tree has been linked, the
/// runtime can't reach: they are hung straight off `root`, the window being
/// looked at, and repaint what they can say of where they show.
fn settle_unlinked(root: &Rc<Node>, out: &mut Collected) {
    UNLINKED.with_borrow_mut(|unlinked| {
        for node in unlinked.drain(..).filter_map(|node| node.upgrade()) {
            node.flags.set(node.flags.get() & !PENDING);
            if !node.reaches_root() {
                node.attach(root);
                settle(&node, out);
            }
        }
    });
}

/// Add what the [`DIRECT`] nodes hanging off `root` asked for to `out`, and
/// let go of those the tree reaches now.
fn collect_direct(root: &Node, out: &mut Collected) {
    root.direct.borrow_mut().retain(|node| {
        let Some(node) = node.upgrade() else {
            return false;
        };
        if node.flags.get() & DIRECT == 0 {
            return false;
        }
        settle(&node, out);
        true
    });
}

/// Where the window changes when its panes go from `old` to `now`, both bottom
/// to top: where a pane that moved or changed size was and is, where one came
/// or went, and, of those whose order among the others changed, where they
/// are. (Two panes that changed places with each other differ in where they
/// are in that order, at least one of them, and that one's rect holds their
/// overlap.)
fn pane_changes(old: &[Pane], now: &[Pane]) -> Damage {
    let mut damage = Damage::NONE;
    for pane in now {
        match old.iter().find(|o| o.id == pane.id) {
            Some(o) if o.rect == pane.rect => {}
            Some(o) => {
                damage.add(o.rect);
                damage.add(pane.rect);
            }
            None => damage.add(pane.rect),
        }
    }
    for o in old {
        if !now.iter().any(|p| p.id == o.id) {
            damage.add(o.rect);
        }
    }
    let kept_old = old.iter().filter(|o| now.iter().any(|p| p.id == o.id));
    let kept_now = now.iter().filter(|p| old.iter().any(|o| o.id == p.id));
    for (o, p) in kept_old.zip(kept_now) {
        if o.id != p.id {
            damage.add(p.rect);
        }
    }
    damage
}

/// Add what a node the runtime can't reach asked for to `out`, and clear it.
/// It knows where its widget was last painted, but not where it is now: a
/// widget that moved, or was never painted, repaints the whole window.
fn settle(node: &Node, out: &mut Collected) {
    let flags = node.flags.get();
    node.flags.set(flags & (PENDING | DIRECT));
    if flags & (FULL | MOVED) != 0 {
        out.full = true;
    } else if flags & SELF != 0 {
        match node.painted.get() {
            Some(painted) => out.damage.add(painted),
            None => out.full = true,
        }
    }
    if flags & RECTS != 0 {
        out.damage.merge(&node.rects.replace(Damage::NONE));
    }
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

pub(crate) fn poll(widget: &mut dyn Widget, ctx: &mut EventCtx) {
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
            if polls {
                widget.after_update(ctx);
            }
        }
        None => widget.for_each_child(&mut |child| poll(child, ctx)),
    }
}
