use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{
    ElementState, Ime as WinitIme, InnerSizeWriter, MouseButton as WinitMouseButton,
    MouseScrollDelta, WindowEvent,
};
#[cfg(unix)]
use winit::event_loop::EventLoopProxy;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key as WKey, ModifiersKeyState, NamedKey as WNamedKey};
use winit::monitor::MonitorHandle;
use winit::window::{
    CursorIcon, Fullscreen, Window, WindowAttributes, WindowButtons, WindowId, WindowLevel,
};

// X11 platform extensions. winit 0.30's generic `with_parent_window` is
// not enough on X11 (it reparents into the main window, which then clips
// the popup to its bounds) and has no effect on Wayland (the backend
// still creates an `xdg_toplevel` instead of an `xdg_popup`). We use
// override-redirect + the DropdownMenu window type hint to get proper
// instant-popup behavior on X11. Wayland keeps the top-level fallback
// until winit adds real popup support.
#[cfg(all(unix, not(target_os = "macos")))]
use winit::platform::x11::{WindowAttributesExtX11, WindowType as XWindowType};
// macOS: `with_has_shadow` lives on the same kind of platform extension trait.
#[cfg(target_os = "macos")]
use winit::platform::macos::WindowAttributesExtMacOS;

use crate::appearance::{Appearance, Themes};
use crate::background::BackgroundState;
use crate::damage::{Damage, DamageCheck};
use crate::event::{
    Cursor, DragData, Event, EventCtx, Key, Modifiers, MouseButton, NamedKey,
    SCROLL_PIXELS_PER_LINE, WHEEL_LINES_PER_DETENT,
};
use crate::font::{Font, FontFamily, FontSet};
use crate::geometry::{Color, Point, Rect, Size};
use crate::ime::ImeTracker;
use crate::painter::Painter;
use crate::present::{Alpha, Surface};
use crate::redraw::WindowRedraw;
use crate::svg::SvgImage;
use crate::theme::Theme;
use crate::waker::Waker;
use crate::widget::{PopupId, PopupKind, PopupRequest, Widget};
use crate::widgets::{DialogHost, DialogKeyHandler, Dialogs, DialogsHandle, MenuBar};
// The main window's own drop target, where saudade has one: see
// `AppHandler::flush_os_drags`.
#[cfg(windows)]
use crate::win32_drop as os_drop;
#[cfg(all(unix, not(target_os = "macos")))]
use crate::x11_drop as os_drop;

pub struct WindowConfig {
    pub title: String,
    /// The window's inner size, in logical pixels. `None` opens it as big as
    /// its root widget — see [`new`](Self::new).
    pub size: Option<Size>,
    pub resizable: bool,
    /// Smallest inner size the window may be resized to, in logical pixels.
    /// `None` leaves the lower bound to the window manager. Only meaningful for
    /// [`with_resizable`](Self::with_resizable) windows.
    pub min_size: Option<Size>,
    /// The program's icon, as vectors — see [`with_icon`](Self::with_icon). `None` leaves
    /// whatever default the platform gives an app that doesn't name one.
    pub icon: Option<SvgImage>,
    /// Open the window fullscreen — see [`with_fullscreen`](Self::with_fullscreen).
    pub fullscreen: bool,
    /// The name the desktop knows the program by — see [`with_app_id`](Self::with_app_id).
    /// `None` takes the executable's file name.
    pub app_id: Option<String>,
    /// Where to open the window — see [`with_position`](Self::with_position). `None`
    /// leaves it to the window manager.
    pub position: Option<Point>,
    /// Make the window an overlay on the desktop rather than an application
    /// window — see [`with_overlay`](Self::with_overlay). `None` for an
    /// ordinary window.
    pub overlay: Option<Stacking>,
}

/// Where an [overlay](WindowConfig::with_overlay) window sits among the other
/// windows on the desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stacking {
    /// Like any other window: raised above the others when it is clicked,
    /// and covered by another window that is.
    Normal,
    /// On the desktop: above the wallpaper and the desktop icons, below every
    /// application window — where sticky notes and desktop widgets live.
    Below,
    /// Above the application windows (but below a fullscreen one, where the
    /// platform keeps that distinction).
    Above,
}

impl WindowConfig {
    /// A window as big as its root widget: as a [`Row`](crate::Row) or
    /// [`Column`](crate::Column) is before it is laid out, as big as its
    /// children need, or as a [`Container`](crate::Container) was built.
    ///
    /// ```no_run
    /// # use saudade::*;
    /// let root = Column::new()
    ///     .with_padding(12)
    ///     .add(Button::new(Rect::sized(80, 26), "OK"));
    /// App::new(WindowConfig::new("Form"), root).run();
    /// ```
    ///
    /// A root that fills whatever room it gets has no size of its own to
    /// open at; give its window one with [`with_size`](Self::with_size).
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            size: None,
            resizable: false,
            min_size: None,
            icon: None,
            fullscreen: false,
            app_id: None,
            position: None,
            overlay: None,
        }
    }

    /// Open the window at this inner size, in logical pixels, whatever size
    /// its root is.
    ///
    /// ```no_run
    /// # use saudade::*;
    /// WindowConfig::new("Notepad").with_size(520, 340).with_resizable(true);
    /// ```
    pub fn with_size(mut self, width: i32, height: i32) -> Self {
        self.size = Some(Size::new(width, height));
        self
    }

    pub fn with_resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// Constrain how small the user may drag the window. The window manager
    /// enforces the bound, so the layout never has to cope with sizes below it.
    pub fn with_min_size(mut self, width: i32, height: i32) -> Self {
        self.min_size = Some(Size::new(width, height));
        self
    }

    /// The icon that stands for this program wherever the desktop shows it:
    /// the Windows title bar, taskbar and Alt-Tab switcher, an X11 window
    /// manager's `_NET_WM_ICON`, a Wayland compositor's window switcher, the
    /// macOS dock.
    ///
    /// ```no_run
    /// # use saudade::*;
    /// const ICON: SvgImage = include_svg!("assets/icons/notepad.svg");
    /// WindowConfig::new("Notepad").with_size(520, 340).with_icon(ICON);
    /// ```
    ///
    /// Vectors rather than a bitmap because every one of those consumers picks
    /// its own size — from 16 px in a title bar to 512 in a dock tile, doubled
    /// again on a HiDPI display — and each is rasterized from the geometry at
    /// the size actually asked for. Draw the artwork to read at the small end:
    /// what looks like detail at 512 is mud at 16.
    ///
    /// Comes from [`include_svg!`](crate::include_svg) like any other saudade
    /// icon, so it costs nothing at run time beyond the rasterization, and the
    /// SVG parser stays out of the binary.
    pub fn with_icon(mut self, icon: SvgImage) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Open the window filling its display, as if a widget had called
    /// [`EventCtx::set_fullscreen`](crate::event::EventCtx::set_fullscreen)
    /// straight away — for kiosks, slideshows and the like. The size it would
    /// have opened at is still the size it takes when it leaves fullscreen.
    pub fn with_fullscreen(mut self, fullscreen: bool) -> Self {
        self.fullscreen = fullscreen;
        self
    }

    /// The name the desktop knows this program by: the app_id of its Wayland
    /// toplevel, and both halves of its X11 `WM_CLASS`. Docks, task bars and
    /// compositors look for the desktop-entry file of the same name —
    /// `<app_id>.desktop` — to learn the program's name and icon, so give it
    /// the basename of the `.desktop` file the program installs.
    ///
    /// ```no_run
    /// # use saudade::*;
    /// // Installed as share/applications/notepad.desktop
    /// WindowConfig::new("Notepad").with_size(520, 340).with_app_id("notepad");
    /// ```
    ///
    /// Without one, both take the file name the executable was started by
    /// (`argv[0]`), which is often the right name already. The window's title
    /// stands in should that be missing. It has no effect on Windows or macOS,
    /// which identify a program by other means.
    pub fn with_app_id(mut self, app_id: impl Into<String>) -> Self {
        self.app_id = Some(app_id.into());
        self
    }

    /// Open the window with its top-left corner at `(x, y)` on the desktop, in
    /// the platform's own logical coordinates — the ones
    /// [`EventCtx::window_position`](crate::event::EventCtx::window_position)
    /// reports, so an app can put its window back where the user left it:
    ///
    /// ```no_run
    /// # use saudade::*;
    /// # fn saved() -> Option<(Point, Size)> { None }
    /// let mut config = WindowConfig::new("Notes").with_size(400, 600).with_resizable(true);
    /// if let Some((pos, size)) = saved() {
    ///     config = config.with_size(size.w, size.h).with_position(pos.x, pos.y);
    /// }
    /// ```
    ///
    /// Wayland gives a window no say in where it goes, so it is ignored there.
    pub fn with_position(mut self, x: i32, y: i32) -> Self {
        self.position = Some(Point::new(x, y));
        self
    }

    /// The size the window opens at around `root`: [`size`](Self::size), or
    /// else the root's.
    pub(crate) fn size_for(&self, root: &dyn Widget) -> Size {
        self.size.unwrap_or_else(|| {
            let bounds = root.bounds();
            Size::new(bounds.w, bounds.h)
        })
    }

    /// The size the window opens at, once [`App::run`] has settled it.
    pub(crate) fn inner_size(&self) -> Size {
        self.size.unwrap_or(Size::new(0, 0))
    }

    /// Make the main window an overlay on the desktop: a see-through window
    /// with no frame, no title bar and no background, covering the whole
    /// display, stacked as the given [`Stacking`] says. Whatever the widget tree leaves
    /// unpainted is see-through, and a click there goes to whatever is beneath
    /// — so a root that paints a few cards here and there puts just those cards
    /// on the desktop. Sticky notes, desktop widgets, a clock on the
    /// wallpaper.
    ///
    /// ```no_run
    /// # use saudade::*;
    /// # let root = Container::new(1, 1);
    /// App::new(WindowConfig::new("Notes").with_overlay(Stacking::Normal), root).run();
    /// ```
    ///
    /// The root widget is laid out to the size of the display (less any panels
    /// that reserve room for themselves), whatever
    /// [`with_size`](Self::with_size), [`with_position`](Self::with_position),
    /// [`with_resizable`](Self::with_resizable) and
    /// [`with_fullscreen`](Self::with_fullscreen) say, and requests to resize
    /// or fullscreen it are ignored. The window background pattern is not
    /// drawn.
    /// A pixel is see-through, and lets clicks through, exactly where its
    /// alpha is zero: a widget that wants to stay clickable paints something
    /// there, however faint.
    ///
    /// With [`Stacking::Normal`] it stacks like a window among the others:
    /// clicking what it paints brings it to the front, picking another
    /// window puts that one in front of it — but it can't be moved, resized
    /// or maximized.
    ///
    /// On Wayland a [`Stacking::Normal`] overlay is a maximized toplevel
    /// without decorations: a window, which the compositor raises, lists in
    /// its taskbar and switches to (Alt-Tab) like any other. Its min and max
    /// size are pinned to the size it is maximized to, and it asks to be
    /// maximized again should the compositor let the user drag it off.
    /// [`Stacking::Below`]
    /// and [`Stacking::Above`] are a `zwlr_layer_shell_v1` surface in the
    /// `bottom` or `top` layer, which takes the keyboard when it is clicked; a
    /// compositor without layer shell (GNOME's Mutter) gets a fullscreen
    /// toplevel without decorations instead. An overlay that puts what it
    /// shows into [panes](crate::Widget::collect_panes) has each of them on a
    /// surface of its own there, which the compositor moves without anything
    /// being drawn again. On X11, Windows and macOS it is
    /// an undecorated, transparent window the size of the primary display, at
    /// winit's normal, always-on-bottom or always-on-top level.
    pub fn with_overlay(mut self, stacking: Stacking) -> Self {
        self.overlay = Some(stacking);
        self
    }
}

/// Top-level entry point. Owns the window configuration, the themes, and the
/// root widget tree, and drives the winit event loop until the user closes the
/// window or a widget calls [`EventCtx::close`](crate::event::EventCtx::close).
pub struct App {
    window: WindowConfig,
    theme: Theme,
    dark_theme: Theme,
    root: Box<dyn Widget>,
    ui_scale: Option<f32>,
    waker: Waker,
    menu_bar: Option<MenuBar>,
    repaint_after_handlers: bool,
    /// The dialogs over `root` that handlers open with
    /// [`EventCtx::show_info`](crate::EventCtx::show_info),
    /// [`EventCtx::show_modal`](crate::EventCtx::show_modal) and their
    /// siblings: set as [`run`](Self::run) puts them there — see [`DialogHost`].
    dialogs: Option<DialogsHandle>,
    /// App-wide fallback for unhandled [`Event::KeyDown`] events while a
    /// dialog is open (e.g. `F1` help).
    on_dialog_key: Option<DialogKeyHandler>,
    /// Whether the window may close as the user asks: see
    /// [`on_close`](Self::on_close).
    on_close: Option<CloseHandler>,
}

/// See [`App::on_close`].
type CloseHandler = Box<dyn FnMut(&mut EventCtx) -> bool>;

impl App {
    pub fn new(window: WindowConfig, root: impl Widget + 'static) -> Self {
        Self {
            window,
            theme: Theme::windows_31(),
            dark_theme: Theme::windows_31_dark(),
            root: Box::new(root),
            ui_scale: None,
            waker: Waker::default(),
            menu_bar: None,
            repaint_after_handlers: false,
            dialogs: None,
            on_dialog_key: None,
            on_close: None,
        }
    }

    /// Ask `handler` whether the window may close as the user closes it —
    /// its close button, or Quit in a Mac's application menu: `true` closes
    /// it, `false` keeps it open. A window with changes to save keeps open
    /// and asks in a [task](crate::spawn), which closes it with
    /// [`close_window`](crate::close_window) once they are saved or let go:
    ///
    /// ```no_run
    /// # use saudade::*;
    /// # #[derive(Clone)] struct Doc { modified: Shared<bool> }
    /// # impl Doc { async fn may_discard(&self) -> bool { true } }
    /// # let doc = Doc { modified: shared(false) };
    /// # let (config, root) = (WindowConfig::new("Notes"), Label::fit(""));
    /// App::new(config, root)
    ///     .on_close(clone!(doc, move |_| {
    ///         if !doc.modified.get() {
    ///             return true;
    ///         }
    ///         spawn_with(&doc, |doc| async move {
    ///             if doc.may_discard().await {
    ///                 close_window();
    ///             }
    ///         });
    ///         false
    ///     }))
    ///     .run();
    /// ```
    ///
    /// The app's own ways of closing — [`EventCtx::close`],
    /// [`close_window`](crate::close_window) — don't ask.
    pub fn on_close(mut self, handler: impl FnMut(&mut EventCtx) -> bool + 'static) -> Self {
        self.on_close = Some(Box::new(handler));
        self
    }

    /// Handle unhandled [`Event::KeyDown`] events while a modal dialog is open
    /// — e.g. `F1` context-sensitive help inspecting
    /// [`dialogs::top_title`](crate::dialogs::top_title). Runs before the root
    /// widget's [`Widget::on_dialog_key`]; return `true` to consume the key.
    pub fn on_dialog_key(
        mut self,
        handler: impl FnMut(Key, Modifiers, &mut EventCtx) -> bool + 'static,
    ) -> Self {
        self.on_dialog_key = Some(Box::new(handler));
        self
    }

    /// Give the window a menu bar — the system's on a Mac, the window's own
    /// everywhere else.
    ///
    /// ```no_run
    /// # use saudade::*;
    /// # let (config, root) = (WindowConfig::new("Notes"), Container::new(400, 300));
    /// let bar = MenuBar::new(Rect::new(0, 0, 400, 20)).add_menu(Menu::new(
    ///     "&File",
    ///     vec![MenuItem::action("E&xit", |cx| cx.close()).with_role(MenuRole::Quit)],
    /// ));
    /// App::new(config, root).with_menu_bar(bar).run();
    /// ```
    ///
    /// On macOS a window has no menu bar of its own: the menu bar at the top of
    /// the screen belongs to the app in front. The bar becomes that one, and
    /// `root` gets the whole window. Each item is a native item with the same
    /// title (without its `&` mnemonic marker — a Mac has none) and its
    /// accelerator as its key equivalent, read the Mac way: `primary` is ⌘,
    /// `secondary` ⌃, `alt` ⌥. Its [`with_enabled`](crate::MenuItem::with_enabled)
    /// and [`with_checked`](crate::MenuItem::with_checked) predicates are asked
    /// each time a menu opens and before a key equivalent fires it, and its
    /// callback runs on the event loop, with an [`EventCtx`] whose requests are
    /// carried out as for any event. In front of the app's menus is the
    /// application menu — `About` and `Settings…` if the bar has items with
    /// those [roles](crate::MenuItem::with_role), Services, `Hide`, `Hide
    /// Others`, `Show All`, `Quit` — named after the program (see
    /// [`MenuBar::with_app_name`]), and a standard Window menu goes in front of
    /// Help. Without an item with [`MenuRole::Quit`](crate::MenuRole::Quit),
    /// `Quit` (⌘Q) closes the window as its close button does: the root's
    /// [`on_cancel`](crate::Widget::on_cancel), then the end of the app.
    ///
    /// While one of saudade's own popup windows is open — a dialog, a menu, a
    /// dropdown's list — the app's items are disabled, so that their keys reach
    /// it as key presses (⌘C, ⌘V in a dialog's text field) rather than acting
    /// on the window behind it. The application menu's items stay enabled.
    ///
    /// On Windows, X11 and Wayland the bar goes in the window instead, across
    /// the top above `root`, as tall as the `Rect` it was built with — the way
    /// [`MenuBar::above`] puts it there, which is what the app would get from
    /// `Column::new().add_fixed(bar, height).add_fill(root)`: mnemonics, Alt,
    /// accelerators while a widget below has the keyboard, the keyboard
    /// starting out with `root`'s first focusable widget. Roles change nothing
    /// there.
    ///
    /// An app that keeps a `MenuBar` in its widget tree itself still can; it is
    /// then drawn in the window on every platform, macOS included. A second
    /// call replaces the first bar.
    pub fn with_menu_bar(mut self, bar: MenuBar) -> Self {
        self.menu_bar = Some(bar);
        self
    }

    /// A [`Waker`] for this app's event loop: whoever holds it can have the
    /// widget tree handed an [`Event::Tick`](crate::Event::Tick) from outside
    /// the loop — another thread, or a callback from the operating system.
    /// Take it before [`run`](Self::run), which keeps the loop to itself.
    pub fn waker(&self) -> Waker {
        self.waker.clone()
    }

    /// The theme to paint with while the system is in light mode —
    /// [`Theme::windows_31`] unless set.
    ///
    /// An app paints with one of two themes, whichever matches the system's
    /// light or dark appearance, and switches between them as soon as the user
    /// flips it. The system's say is the default; the `SAUDADE_THEME`
    /// environment variable overrides it: `light` or `dark` paints with that
    /// theme whatever the system says, and `auto` — as good as unset — goes
    /// back to following it.
    ///
    /// An app that customizes this theme will usually want to bring a matching
    /// [`with_dark_theme`](Self::with_dark_theme) too, or dark mode shows the
    /// stock [`Theme::windows_31_dark`]. To keep one look whatever the system
    /// does, pass the same theme to both.
    ///
    /// The appearance comes from the platform itself on macOS and Windows, and
    /// from the freedesktop settings portal's `color-scheme` on X11 and
    /// Wayland — what GNOME, KDE and the like set from their own light / dark
    /// switch. A desktop that runs no portal is taken to be light.
    pub fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// The theme to paint with while the system is in dark mode —
    /// [`Theme::windows_31_dark`] unless set. See
    /// [`with_theme`](Self::with_theme) for when it applies.
    pub fn with_dark_theme(mut self, theme: Theme) -> Self {
        self.dark_theme = theme;
        self
    }

    /// The scale to draw at: how many physical pixels a saudade logical pixel
    /// is worth, outright.
    ///
    /// It *replaces* what the runtime would work out, the system scale factor
    /// included, so `with_ui_scale(3.0)` draws at 3.0 on any display. Left
    /// alone, the runtime aims a logical pixel at 1/72 in and multiplies that
    /// alignment by the factor the platform reports — a Windows display at 100%
    /// draws at 1.333x and at 150% at 2x, a Retina Mac at 2.667x.
    ///
    /// Two environment variables win over this, so a UI can be tried at
    /// another size without a rebuild: `SAUDADE_UI_SCALE` sets the scale
    /// outright, the same way, and `SAUDADE_UI_DPI` moves the 72-dpi reference
    /// instead, which changes the scale on every display rather than pinning
    /// one. Set to `auto`, either is as good as unset.
    ///
    /// The Wayland backend works the scale out the same way, from the scale
    /// the compositor presents the surface at — the one
    /// `wp_fractional_scale_v1` reports, else the integer buffer scale. A
    /// surface-local unit is the platform's own, nominally 96-dpi one there as
    /// much as on Windows or X11, so the same ladder applies; the integer
    /// buffer scale the content is rasterized at sits on top of it and is the
    /// compositor's business, not the app's.
    pub fn with_ui_scale(mut self, scale: f32) -> Self {
        self.ui_scale = Some(scale.max(0.01));
        self
    }

    /// Repaint the whole window after every handler of the app's a widget
    /// runs — `Button::on_click`, `TextInput::on_change`, a menu item, a
    /// `List` activation — as saudade did before widgets could ask for less.
    ///
    /// Without it a handler's changes show only where something asks for a
    /// repaint: the built-in widgets' setters do, through their
    /// [`Redraw`](crate::Redraw) handles, and so must widgets of the app's
    /// own whose look a handler changes. An app written before that, whose
    /// widgets don't, turns this on to keep showing everything its handlers
    /// change. `SAUDADE_CHECK_DAMAGE=1` reports the repaints it would miss
    /// without. Default: off.
    pub fn with_repaint_after_handlers(mut self, on: bool) -> Self {
        self.repaint_after_handlers = on;
        self
    }

    pub fn run(self) {
        crate::dialogs::mark_ui_thread();
        crate::tasks::set_app_waker(self.waker.clone());
        let mut app = self.bar_in_window().with_dialog_host();
        app.fit_root();
        app.window.size = Some(app.window.size_for(app.root.as_ref()));
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            if is_wayland_session() {
                crate::wayland::run(app);
                return;
            }
        }
        app.run_winit();
    }

    /// Everywhere but macOS a menu bar is the window's own: the root the
    /// backends run is the bar above the app's root — see
    /// [`MenuBar::above`]. On macOS the runtime makes it the system's.
    fn bar_in_window(self) -> Self {
        #[cfg(not(target_os = "macos"))]
        if let Some(bar) = self.menu_bar {
            return Self {
                root: Box::new(crate::widgets::MenuBarHost::new(bar, self.root)),
                menu_bar: None,
                ..self
            };
        }
        self
    }

    /// Float the app's own dialogs over the root — over the menu bar too,
    /// where it is in the window — for handlers to open with
    /// [`EventCtx::show_info`](crate::EventCtx::show_info),
    /// [`EventCtx::show_modal`](crate::EventCtx::show_modal) and their
    /// siblings.
    fn with_dialog_host(self) -> Self {
        let dialogs = Dialogs::handle();
        let on_dialog_key = self.on_dialog_key;
        Self {
            root: Box::new(DialogHost::new(self.root, dialogs.clone()).with_on_key(on_dialog_key)),
            dialogs: Some(dialogs),
            on_dialog_key: None,
            ..self
        }
    }

    /// Fit the widget tree to what it shows — see [`Widget::fit`] — with the
    /// fonts every window of the app paints with, and the light theme, which
    /// a [`Modal`](crate::Modal) fits its content with later, too.
    fn fit_root(&mut self) {
        crate::widget::set_fit_theme(self.theme.clone());
        crate::widget::fit_with_system_fonts(self.root.as_mut());
    }

    fn run_winit(self) {
        // The user events are the system appearance, for the platforms where
        // winit doesn't report it itself, and `None` from X11's drop target,
        // which only wakes the loop to take up the drags it queued.
        let event_loop = EventLoop::<Option<Appearance>>::with_user_event()
            .build()
            .expect("saudade: failed to create event loop");
        event_loop.set_control_flow(ControlFlow::Wait);

        let mut handler = AppHandler::new(self);
        {
            // A `None` user event only wakes the loop; `about_to_wait` then
            // finds the waker's flag and dispatches the tick.
            let proxy = event_loop.create_proxy();
            handler.waker.install(move || {
                let _ = proxy.send_event(None);
            });
        }
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            handler.drop_waker = Some(event_loop.create_proxy());
        }
        #[cfg(target_os = "macos")]
        {
            handler.menu_waker = Some(event_loop.create_proxy());
        }
        // X11: ask the settings portal, before the window opens so it can open
        // in the right theme, and hear about every change after on the loop.
        #[cfg(all(unix, not(target_os = "macos")))]
        if handler.themes.follows_system() {
            let proxy = event_loop.create_proxy();
            let initial =
                crate::portal::watch(move |appearance| proxy.send_event(Some(appearance)).is_ok());
            if let Some(appearance) = initial {
                handler.themes.follow(appearance);
            }
        }
        event_loop
            .run_app(&mut handler)
            .expect("saudade: event loop error");
    }

    /// The dialogs [`run`](Self::run) put over the root — see
    /// [`DialogHost`].
    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) fn dialogs(&self) -> Option<DialogsHandle> {
        self.dialogs.clone()
    }

    #[cfg(all(unix, not(target_os = "macos")))]
    pub(crate) fn into_parts(
        self,
    ) -> (
        WindowConfig,
        Themes,
        Box<dyn Widget>,
        Option<f32>,
        Waker,
        bool,
    ) {
        let themes = Themes::new(self.theme, self.dark_theme);
        (
            self.window,
            themes,
            self.root,
            self.ui_scale,
            self.waker,
            self.repaint_after_handlers,
        )
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn is_wayland_session() -> bool {
    std::env::var_os("WAYLAND_DISPLAY")
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

/// All persistent runtime state. Constructed at startup; resources that
/// require an `ActiveEventLoop` (the main window, softbuffer context, the
/// optional popup window) are filled in on `resumed`.
struct AppHandler {
    // Static configuration:
    window_config: WindowConfig,
    design_size: Size,
    /// The light and dark themes, and which one the system's appearance —
    /// or `SAUDADE_THEME` — currently calls for.
    themes: Themes,
    root: Box<dyn Widget>,
    font: Option<Rc<Font>>,
    serif_font: Option<Rc<Font>>,
    mono_font: Option<Rc<Font>>,

    // Resources created in `resumed`:
    main_win: Option<Rc<Window>>,
    main_id: Option<WindowId>,
    context: Option<softbuffer::Context<Rc<Window>>>,
    main_surface: Option<Surface>,
    /// An overlay's input region as last given to X11, in physical pixels.
    #[cfg(all(unix, not(target_os = "macos")))]
    input_region: Option<Vec<Rect>>,
    /// X11: the size an overlay pinned itself to while maximized, `None`
    /// while it isn't (see [`Self::keep_overlay_maximized`]).
    #[cfg(all(unix, not(target_os = "macos")))]
    overlay_pinned: Option<PhysicalSize<u32>>,
    physical: PhysicalSize<u32>,
    /// Logical→physical scale factor: [`Window::scale_factor`], which the OS
    /// owns, times [`Self::ui_scale`], which follows from it. Refreshed when
    /// the platform reports a
    /// [`ScaleFactorChanged`](winit::event::WindowEvent::ScaleFactorChanged)
    /// event. Widget code cannot override it — a widget that wants to render
    /// at a different scale paints into a sub-region with
    /// [`Painter::with_scale`](crate::Painter::with_scale) instead.
    scale: f32,
    /// How much bigger a saudade logical pixel is than one of the platform's
    /// own logical units, folded into [`Self::scale`]. A function of the OS
    /// scale factor, so it moves with it: see [`ui_scale`](crate::ui_scale).
    ui_scale: f32,
    /// A scale the app or the environment pinned, drawn at verbatim in place of
    /// the per-display default. `None` means "take the default".
    scale_pin: Option<f32>,
    /// The density a logical pixel is aimed at — [`REFERENCE_DPI`] unless
    /// `SAUDADE_UI_DPI` says otherwise. Read once at startup, since it is a
    /// property of this run and not of any display.
    ///
    /// [`REFERENCE_DPI`]: crate::ui_scale
    reference_dpi: f32,

    // Per-frame state:
    cursor: Option<Point>,
    /// The pointer position winit last reported for the main window, kept when
    /// the pointer leaves it: winit doesn't report it again for a pointer that
    /// comes back to that very spot — see the `CursorEntered` arm in
    /// [`Self::handle_main_event`].
    last_pointer: Option<PhysicalPosition<f64>>,
    /// Pointer shape currently applied to the main window. Tracked so we only
    /// call into winit (whose cursor is a sticky window attribute) when a move
    /// actually changes the shape. Reset toward [`Cursor::Default`] when no
    /// widget under the pointer asks for one.
    cursor_icon: Cursor,
    /// Mouse buttons currently held. While any is down an OS pointer grab is in
    /// effect, which on X11 keeps motion flowing past the window edge — see
    /// [`PointerButtons`] and the `CursorLeft` handling.
    buttons: PointerButtons,
    /// The release of a click too quick to have shown — see [`QuickRelease`].
    quick_release: QuickRelease,
    /// Whether the main window has the keyboard, by its last `Focused` event.
    main_focused: bool,
    /// Whether one of the app's windows had the keyboard when the widgets
    /// were last told: see [`Event::WindowFocus`].
    window_focused: bool,
    modifiers: Modifiers,
    /// The whole main window is to be repainted.
    needs_redraw: bool,
    /// Parts of the main window widgets asked to have repainted (see
    /// [`EventCtx::request_paint_rect`]), when `needs_redraw` isn't set.
    /// Painted straight from `about_to_wait`, never through a
    /// `RedrawRequested` — see there.
    damage: Damage,
    /// The main window's last frame, kept for a surface that can't say what
    /// its buffer still holds (softbuffer on macOS): painted in part, then
    /// copied over whole. `None` where the surface buffer keeps the last frame
    /// itself, which is painted in part directly.
    retained: Option<Vec<u32>>,
    /// The main surface has handed back a buffer still holding the last
    /// frame, so it needs no [`Self::retained`] copy.
    surface_keeps_frames: bool,
    /// How many more frames painted whole are copied into
    /// [`Self::retained`]: reset by every frame asked for in part, so the copy
    /// — a whole frame's worth of memory traffic — is only made while there
    /// are frames to paint in part over it.
    retain_for: u8,
    /// The main window's last frame, for `SAUDADE_CHECK_DAMAGE` (see
    /// [`DamageCheck`]).
    damage_check: DamageCheck,
    /// Where the widgets' [`Redraw`](crate::Redraw) handles take their
    /// requests.
    redraw: WindowRedraw,
    /// Background pattern + color for the main window, toggled with the
    /// `p` / `c` debug keys. Popups/dialogs ignore it and stay plain.
    bg: BackgroundState,
    /// Where the display is, in the root widget's logical coordinates —
    /// [`Painter::screen_area`], handed to every paint pass. Recomputed only
    /// when the window moves, resizes, changes DPI or comes back to the front,
    /// since asking the platform costs a round trip and the answer is stable in
    /// between.
    screen: Option<Rect>,
    /// How many device pixels that display fits to the inch —
    /// [`Painter::display_dpi`]. Recomputed along with [`Self::screen`].
    display_dpi: Option<f32>,
    /// Stack of popup windows, outermost first. Usually empty or one entry (a
    /// menu / dropdown / dialog); a dropdown opened *inside* a dialog nests a
    /// second entry on top.
    popups: Vec<PopupWindow>,
    /// Last `Event::Tick` we dispatched. `None` until the first tick is
    /// fired. The runtime uses this to pace ticks while a widget
    /// reports `wants_ticks()`.
    last_tick: Option<Instant>,
    /// The earliest deadline a widget asked to be ticked at with
    /// [`EventCtx::request_tick_at`]; cleared when its tick is dispatched.
    tick_deadline: Option<Instant>,
    /// The app's [`Waker`]: a wake makes `pump_ticks` dispatch a tick.
    waker: Waker,
    /// Whether the window may close as the user asks: see [`App::on_close`].
    on_close: Option<CloseHandler>,
    /// Where the main window sits on the desktop, in the platform's logical
    /// coordinates, for [`EventCtx::window_position`]. Kept up to date from
    /// `Moved` rather than asked for on every dispatch, which is a round trip
    /// to the X server.
    window_position: Option<Point>,
    /// Whether the root has already heard that the window is going away — its
    /// `on_cancel` ran for the close button, or the app closed it itself — so
    /// `exiting` tells it only when something else ends the app (⌘Q from the
    /// macOS application menu, logging out).
    root_released: bool,
    /// Latch set whenever a dispatch called [`EventCtx::request_tick`] — the
    /// *push* path to keep ticks flowing without any `wants_ticks()` forwarding.
    /// Cleared just before each tick we fire, so the tick handler re-arms it
    /// only while it still needs more (see [`Self::pump_ticks`]).
    tick_requested: bool,
    /// A window size asked for while the window was fullscreen, held until it
    /// leaves fullscreen — while it fills the display, the display decides.
    windowed_resize: Option<Size>,
    /// Windows: the display a fullscreen window fills and the windowed rect it
    /// goes back to — see [`crate::win32_fullscreen`].
    #[cfg(windows)]
    fullscreen_home: Option<crate::win32_fullscreen::Home>,
    /// Windows: the main window was moved, resized or rescaled during this
    /// event burst; a fullscreen window is fitted to its display again once
    /// the burst is over.
    #[cfg(windows)]
    refit_fullscreen: bool,

    // File drag-and-drop coalescing. winit reports `HoveredFile` / `DroppedFile`
    // one path at a time with no "that's all the files" terminal event, so we
    // accumulate the paths arriving in an event burst and flush a single
    // `DragEnter` / `Drop` from `about_to_wait`, once the burst has settled.
    /// Paths gathered from `HoveredFile` events for the in-flight hover.
    drag_hovered: Vec<PathBuf>,
    /// Paths gathered from `DroppedFile` events, flushed as one `Drop`.
    drag_dropped: Vec<PathBuf>,
    /// `true` once we've emitted `DragEnter` for the current hover, so we don't
    /// re-announce it every idle iteration while the drag lingers.
    drag_active: bool,
    /// Windows and X11: the main window's own drop target, which reads more of
    /// a drag than winit's and where it is (see `win32_drop` and `x11_drop`).
    /// Its drags are taken up in `about_to_wait`, like winit's file drags.
    #[cfg(any(windows, all(unix, not(target_os = "macos"))))]
    os_drags: Option<Rc<os_drop::Drags>>,
    /// X11: what the drop target's thread wakes the event loop with, to have
    /// its drags taken up. Handed to it as the main window is created.
    #[cfg(all(unix, not(target_os = "macos")))]
    drop_waker: Option<EventLoopProxy<Option<Appearance>>>,
    /// Tracks a key press a widget asked to swallow until release (via
    /// [`EventCtx::swallow_key_until_release`]).
    swallow: KeySwallow,
    /// macOS: the app's menu bar, until `resumed` makes it the system's — see
    /// `macos_menu`. Elsewhere it is part of `root` (see [`App::run`]).
    #[cfg(target_os = "macos")]
    menu_bar: Option<MenuBar>,
    /// macOS: what wakes the event loop when the system menu bar has fired an
    /// item, which `about_to_wait` then runs.
    #[cfg(target_os = "macos")]
    menu_waker: Option<EventLoopProxy<Option<Appearance>>>,
    /// What the input method is composing, and whether the focused widget
    /// takes text — see [`Self::apply_ime`].
    ime: ImeTracker,
    /// The app's own dialogs, which the root holds: what opens a dialog a
    /// handler asked for outside an event dispatched through the root — see
    /// [`DialogHost`].
    dialogs: Option<DialogsHandle>,
    /// The window the input method is allowed on, and the caret area it was
    /// last given there, in that window's physical pixels. `None` while it is
    /// allowed nowhere.
    ime_on: Option<(WindowId, Rect)>,
}

/// Bookkeeping for a key press a widget asked to swallow until its release.
///
/// A single physical press surfaces as separate `KeyDown` / `Char` / `KeyUp`
/// events (and OS autorepeat re-fires the first two). When a handler signals
/// [`EventCtx::swallow_key_until_release`], the runtime must drop every one of
/// those for the same key until the release — otherwise the trailing text leaks
/// past the handler (e.g. into a dialog the handler just opened).
///
/// Shared by both runtime backends — the winit `AppHandler` here and the
/// Wayland `State` — which run identical `KeyDown` / `Char` / `KeyUp` paths.
#[derive(Default)]
pub(crate) struct KeySwallow {
    /// The key currently being swallowed, or `None` when nothing is.
    key: Option<Key>,
}

impl KeySwallow {
    /// True if a fresh press of `mapped` should be dropped wholesale — it's an
    /// autorepeat of the key being swallowed.
    pub(crate) fn drops_press(&self, mapped: Option<Key>) -> bool {
        mapped.is_some() && mapped == self.key
    }

    /// Record that the press of `mapped` is now swallowed until release.
    pub(crate) fn begin(&mut self, mapped: Option<Key>) {
        self.key = mapped;
    }

    /// True if the release of `mapped` ends the swallowed press (also clearing
    /// it, so the key is handled normally again afterwards).
    pub(crate) fn ends_on_release(&mut self, mapped: Option<Key>) -> bool {
        if mapped.is_some() && mapped == self.key {
            self.key = None;
            true
        } else {
            false
        }
    }
}

/// How long a mouse press is given on screen before its release is acted on.
const MIN_PRESS: Duration = Duration::from_millis(60);

/// Holds back a release that follows its press too closely to be seen.
///
/// A tap on a trackpad set to tap-to-click reports its press and its release
/// in one burst, a few milliseconds apart at most. Both would reach the
/// widgets before the frame in between is painted, so a button would run its
/// action without ever looking pressed. The release of such a click waits
/// here until the press has had [`MIN_PRESS`] on screen. Whatever else the
/// user does in the meantime lets it go at once, so events stay in order.
#[derive(Default)]
struct QuickRelease {
    pressed_at: Option<Instant>,
    /// The release, and when it is due.
    held: Option<(Event, Instant)>,
}

impl QuickRelease {
    /// Record a button press dispatched at `now`.
    fn press(&mut self, now: Instant) {
        self.pressed_at = Some(now);
    }

    /// A release arrived at `now`. It comes back if it is to be dispatched
    /// right away; a release that is too early is kept instead.
    fn release(&mut self, event: Event, now: Instant) -> Option<Event> {
        match self.pressed_at.take() {
            Some(pressed) if now < pressed + MIN_PRESS => {
                self.held = Some((event, pressed + MIN_PRESS));
                None
            }
            _ => Some(event),
        }
    }

    /// The release that is kept, whether it is due or not.
    fn take(&mut self) -> Option<Event> {
        self.held.take().map(|(event, _)| event)
    }

    /// The release that is kept, once it is due at `now`.
    fn take_due(&mut self, now: Instant) -> Option<Event> {
        match self.held {
            Some((_, due)) if now >= due => self.take(),
            _ => None,
        }
    }

    /// When the release that is kept is due.
    fn due(&self) -> Option<Instant> {
        self.held.as_ref().map(|(_, due)| *due)
    }
}

/// Count of mouse buttons currently held down on the winit backend.
///
/// X11 keeps an implicit pointer grab from the first button press until the
/// last release; during it, motion events keep flowing to the grabbing window
/// even after the cursor leaves it. The runtime consults [`Self::any_held`] to
/// recognize that grab and ignore the `CursorLeft` winit reports across the
/// window edge mid-drag (see [`AppHandler::drag_grab_active`]).
///
/// A plain count tolerates a missing event (e.g. a release delivered to another
/// window) without going negative; pairing it with an active-capture check at
/// the call site means a drifted count can never wrongly swallow a real leave.
#[derive(Default)]
struct PointerButtons {
    held: u32,
}

impl PointerButtons {
    /// Record a button press.
    fn press(&mut self) {
        self.held += 1;
    }

    /// Record a button release.
    fn release(&mut self) {
        self.held = self.held.saturating_sub(1);
    }

    /// True while at least one button is down — i.e. an OS pointer grab is
    /// keeping motion events flowing regardless of the cursor's position.
    fn any_held(&self) -> bool {
        self.held > 0
    }
}

/// How many frames painted whole in a row keep the last frame copied for a
/// surface that doesn't keep it, once no frame is asked for in part — see
/// `AppHandler::retain_for`.
const RETAIN_FRAMES: u8 = 8;

/// Target interval between [`Event::Tick`](crate::event::Event::Tick)
/// dispatches when a widget is animating — roughly 60 Hz.
const TICK_INTERVAL: Duration = Duration::from_millis(16);

impl AppHandler {
    fn new(app: App) -> Self {
        let design_size = app.window.inner_size();
        let [font, serif_font, mono_font] =
            [FontFamily::Sans, FontFamily::Serif, FontFamily::Mono].map(Font::system);
        Self {
            window_config: app.window,
            design_size,
            themes: Themes::new(app.theme, app.dark_theme),
            root: app.root,
            font,
            serif_font,
            mono_font,
            main_win: None,
            main_id: None,
            context: None,
            main_surface: None,
            #[cfg(all(unix, not(target_os = "macos")))]
            input_region: None,
            #[cfg(all(unix, not(target_os = "macos")))]
            overlay_pinned: None,
            physical: PhysicalSize::new(0, 0),
            scale: 1.0,
            ui_scale: 1.0,
            scale_pin: crate::ui_scale::pinned(app.ui_scale),
            reference_dpi: crate::ui_scale::reference_dpi(),
            cursor: None,
            last_pointer: None,
            cursor_icon: Cursor::Default,
            buttons: PointerButtons::default(),
            modifiers: Modifiers::default(),
            needs_redraw: true,
            damage: Damage::NONE,
            retained: None,
            surface_keeps_frames: false,
            retain_for: 0,
            damage_check: DamageCheck::default(),
            redraw: WindowRedraw::new(app.repaint_after_handlers),
            bg: BackgroundState::from_env(),
            screen: None,
            display_dpi: None,
            popups: Vec::new(),
            last_tick: None,
            tick_deadline: None,
            waker: app.waker,
            on_close: app.on_close,
            window_position: None,
            root_released: false,
            tick_requested: false,
            windowed_resize: None,
            #[cfg(windows)]
            fullscreen_home: None,
            #[cfg(windows)]
            refit_fullscreen: false,
            drag_hovered: Vec::new(),
            drag_dropped: Vec::new(),
            drag_active: false,
            #[cfg(any(windows, all(unix, not(target_os = "macos"))))]
            os_drags: None,
            #[cfg(all(unix, not(target_os = "macos")))]
            drop_waker: None,
            swallow: KeySwallow::default(),
            quick_release: QuickRelease::default(),
            main_focused: false,
            window_focused: false,
            #[cfg(target_os = "macos")]
            menu_bar: app.menu_bar,
            #[cfg(target_os = "macos")]
            menu_waker: None,
            ime: ImeTracker::default(),
            dialogs: app.dialogs,
            ime_on: None,
        }
    }
}

impl ApplicationHandler<Option<Appearance>> for AppHandler {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.main_win.is_some() {
            return; // already initialized; ignore redundant resumes
        }
        // Both sizes are in the *platform's* logical unit, which is only
        // saudade's own until a UI scale applies — and the display the window
        // will open on can only be guessed at before there is a window to ask.
        // The primary monitor is that guess, and is right for the single-display
        // case and for the usual multi-display one; a window that lands
        // somewhere else is corrected below, once there is a window to ask.
        if let Some(monitor) = event_loop.primary_monitor() {
            let (scale, ui_scale) = self.scales_for(monitor.scale_factor() as f32);
            self.scale = scale;
            self.ui_scale = ui_scale;
        }
        let mut attrs = WindowAttributes::default()
            .with_title(&self.window_config.title)
            .with_inner_size(self.to_platform(self.window_config.inner_size()))
            .with_resizable(self.window_config.resizable)
            .with_theme(self.window_theme());
        if let Some(min) = self.window_config.min_size {
            attrs = attrs.with_min_inner_size(self.to_platform(min));
        }
        if let Some(pos) = self.window_config.position {
            attrs = attrs.with_position(LogicalPosition::new(pos.x as f64, pos.y as f64));
        }
        // X11: the app_id as both halves of `WM_CLASS`, which is what a window
        // manager matches against `StartupWMClass` and desktop-entry names.
        #[cfg(all(unix, not(target_os = "macos")))]
        if let Some(app_id) = &self.window_config.app_id {
            attrs = attrs.with_name(app_id, app_id);
        }
        // An overlay: no frame, see-through, over the whole primary display,
        // and stacked like a window, or kept below or above every other one.
        if let Some(stacking) = self.window_config.overlay {
            attrs = attrs
                .with_decorations(false)
                .with_transparent(true)
                // X11 pins an unresizable window's size to the one it starts
                // with, which keeps the window manager from maximizing it.
                .with_resizable(cfg!(all(unix, not(target_os = "macos"))))
                .with_window_level(match stacking {
                    Stacking::Normal => WindowLevel::Normal,
                    Stacking::Below => WindowLevel::AlwaysOnBottom,
                    Stacking::Above => WindowLevel::AlwaysOnTop,
                });
            if let Some(monitor) = event_loop.primary_monitor() {
                attrs = attrs
                    .with_inner_size(monitor.size())
                    .with_position(monitor.position());
            }
            // X11: a window manager places a managed window where it likes
            // and lets it be moved — whatever size and position it asks for.
            // A maximized one it gives the display, and pinned to that size
            // (see `keep_overlay_maximized`) it can't be moved or resized.
            #[cfg(all(unix, not(target_os = "macos")))]
            {
                attrs = attrs.with_maximized(true);
            }
            // One kept out of the way of the windows is no window to switch
            // to; one stacked among them is.
            #[cfg(windows)]
            if stacking != Stacking::Normal {
                use winit::platform::windows::WindowAttributesExtWindows;
                attrs = attrs.with_skip_taskbar(true);
            }
        }
        // Windows: saudade's drop target in place of winit's, which reads only
        // file paths. A window takes one target, so winit's is turned off.
        #[cfg(windows)]
        let own_drop_target = crate::win32_drop::init_ole();
        #[cfg(windows)]
        {
            use winit::platform::windows::WindowAttributesExtWindows;
            attrs = attrs.with_drag_and_drop(!own_drop_target);
        }
        let win = event_loop
            .create_window(attrs)
            .expect("saudade: failed to create window");
        #[cfg(windows)]
        {
            if own_drop_target {
                self.os_drags = crate::win32_drop::register(&win);
            }
            crate::win32_dpi::watch_dpi_changes(&win);
            crate::win32_popup::dismiss_popups_on_frame_click(&win);
        }
        // X11: saudade's drop target in place of winit's, which reads only file
        // paths.
        #[cfg(all(unix, not(target_os = "macos")))]
        if let Some(wake) = self.drop_waker.take() {
            self.os_drags = crate::x11_drop::register(&win, wake);
        }
        if let Some(image) = self.window_config.icon.as_ref() {
            crate::icon::set_window_icon(&win, image);
            crate::icon::set_app_icon(image);
        }
        // macOS and Windows report the system's appearance on the window: take
        // it before the first paint. (X11 reports none; the portal answered for
        // it before the loop started.)
        if let Some(theme) = win.theme() {
            self.themes.follow(appearance_of(theme));
        }
        self.window_position = logical_position(&win);
        let win = Rc::new(win);
        let id = win.id();

        let context = softbuffer::Context::new(win.clone())
            .expect("saudade: failed to create softbuffer context");

        // Now that there is a window there is a display to take a scale from,
        // rather than the guess above. Re-ask for the size the design wants only
        // if that guess was wrong, since asking is a visible resize.
        let (scale, ui_scale) = self.scales_for(win.scale_factor() as f32);
        let guessed_right = ui_scale == self.ui_scale;
        self.ui_scale = ui_scale;
        self.scale = scale;
        // An overlay is as big as the display it covers, at any scale.
        self.physical = if guessed_right || self.window_config.overlay.is_some() {
            win.inner_size()
        } else {
            self.fit_window(&win, self.design_size)
        };
        // See-through where nothing is painted: a layered window on Windows, a
        // Core Animation layer on macOS. X11's softbuffer surface already keeps
        // the alpha byte of a window with an alpha visual, which
        // `with_transparent` asked for, so it needs nothing more.
        let alpha = if self.window_config.overlay.is_some() {
            Alpha::Straight
        } else {
            Alpha::Opaque
        };
        let surface = Surface::new(&context, win.clone(), self.physical, alpha)
            .expect("saudade: failed to create softbuffer surface");
        relayout(&mut self.root, self.physical, self.scale, self.design_size);
        // Give the first focusable widget in the tree keyboard focus by
        // default so apps with a clear "primary" target (a text editor, a
        // list) accept typing / arrow keys without manual setup.
        self.root.focus_first();
        // Link the widgets' repaint handles; whatever they asked for is in the
        // first frame, which is painted whole.
        let mut ctx = self.event_ctx();
        self.redraw.update(&mut *self.root, &mut ctx);

        self.main_win = Some(win);
        self.main_id = Some(id);
        self.context = Some(context);
        self.main_surface = Some(surface);
        self.refresh_screen();
        self.needs_redraw = true;
        // Only now, with the window at its windowed size, so that size is what
        // it returns to on leaving fullscreen.
        if self.window_config.fullscreen {
            self.apply_fullscreen(true);
        }
        // macOS: the bar becomes the system menu bar, in place of the one
        // winit put up as the app finished launching, just before this.
        #[cfg(target_os = "macos")]
        if let Some(bar) = self.menu_bar.take() {
            let waker = self.menu_waker.take();
            crate::macos_menu::install(bar, move || {
                if let Some(waker) = &waker {
                    // `None` only wakes the loop; `about_to_wait` runs the item.
                    let _ = waker.send_event(None);
                }
            });
        }
        // A text field that took the focus above takes the very first key
        // through the input method, a dead key included.
        self.probe_ime(event_loop);
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        // Every window is told; whichever is first flips the theme for all.
        if let WindowEvent::ThemeChanged(theme) = event {
            self.follow_system(appearance_of(theme));
            return;
        }
        // A release that is held back goes ahead of whatever comes next, so
        // the widgets see events in the order they happened. A repaint is no
        // such thing: it is what the release is waiting for.
        if !matches!(event, WindowEvent::RedrawRequested) {
            self.flush_quick_release(event_loop);
        }
        if Some(window_id) == self.main_id {
            self.handle_main_event(event, event_loop);
        } else if let Some(idx) = self.popups.iter().position(|p| p.win_id == window_id) {
            self.handle_popup_event(idx, event, event_loop);
        }
    }

    /// The settings portal reported the system's appearance (X11).
    fn user_event(&mut self, _event_loop: &ActiveEventLoop, appearance: Option<Appearance>) {
        if let Some(appearance) = appearance {
            self.follow_system(appearance);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(event) = self.quick_release.take_due(Instant::now()) {
            self.dispatch(&event, event_loop);
            self.mark_popups_dirty();
        }
        self.flush_file_drag(event_loop);
        #[cfg(any(windows, all(unix, not(target_os = "macos"))))]
        self.flush_os_drags(event_loop);
        // Once the whole burst is in: the keyboard passing between our own
        // windows — the main one to a menu — loses it from one and gives it
        // to the other in separate events.
        let focused = self.main_focused || self.popups.iter().any(|p| p.focused);
        if focused != self.window_focused {
            self.window_focused = focused;
            self.dispatch(&Event::WindowFocus { focused }, event_loop);
            self.mark_popups_dirty();
        }
        // Once the moves and resizes of this burst have all landed — a
        // Win+Shift+Arrow move between displays is several of them.
        #[cfg(windows)]
        if std::mem::take(&mut self.refit_fullscreen) {
            self.refit_fullscreen();
        }
        // Before the popups are brought in line: an item may have opened one.
        #[cfg(target_os = "macos")]
        self.run_menu_commands(event_loop);
        self.run_tasks(event_loop);
        self.update_dialogs();
        self.sync_popup(event_loop);
        #[cfg(target_os = "macos")]
        self.refresh_menu_keys();
        // A dialog opened or closed takes the input method along with the
        // keyboard.
        self.apply_ime();
        self.pump_ticks(event_loop);

        // A whole repaint waits for the `RedrawRequested` it asks for. A
        // partial one is painted right here instead: winit folds a redraw the
        // window system asks for — an expose, after another window uncovered
        // part of this one — into one already requested, and a partial frame
        // standing in for it would leave the exposed part as it was. Painted
        // here, it never stands in, and every `RedrawRequested` repaints all.
        if let Some(win) = self.main_win.as_ref() {
            if self.needs_redraw {
                win.request_redraw();
                self.needs_redraw = false;
                self.damage = Damage::NONE;
            } else if !self.damage.is_empty() {
                let damage = std::mem::take(&mut self.damage);
                self.paint_main(&damage);
            }
        }
        for p in &mut self.popups {
            if p.needs_redraw {
                p.win.request_redraw();
                p.needs_redraw = false;
            }
        }
        // Wake up for a release that is held back, whatever `pump_ticks`
        // settled on.
        if let Some(due) = self.quick_release.due() {
            let wake = match event_loop.control_flow() {
                ControlFlow::WaitUntil(next) => next.min(due),
                _ => due,
            };
            event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        // Something other than the window's close button or the app itself is
        // ending the app — ⌘Q in the macOS application menu, a logout — so the
        // root hears of it the way it would of the close button, while its
        // window still stands: a last chance to save.
        if !self.root_released {
            self.root_released = true;
            let mut ctx = EventCtx::with_fullscreen(self.is_fullscreen());
            ctx.window_position = self.window_position;
            self.root.on_cancel(&mut ctx);
        }
        // Tear the windows (and the drawing surfaces holding `Rc<Window>`
        // clones) down here, while the event loop is still alive. On macOS a
        // winit `Window` dropped *after* `run_app` returns calls into a
        // by-then-deconfigured `NSApplication` delegate and panics inside
        // `Window::drop` — and a panic in `drop` can't unwind, so the process
        // aborts. Releasing every `Rc<Window>` now drops the windows while the
        // delegate is still configured. Order: surfaces/context before the
        // window handles, since they hold the other `Rc` clones.
        self.close_popups_from(0);
        self.main_surface = None;
        self.context = None;
        self.main_win = None;
        // The callbacks of the system menu bar's items hold on to the app's
        // state, which goes with the rest of the app rather than being kept
        // to the end of the process.
        #[cfg(target_os = "macos")]
        {
            self.menu_bar = crate::macos_menu::take_bar();
        }
    }
}

impl AppHandler {
    fn handle_main_event(&mut self, event: WindowEvent, event_loop: &ActiveEventLoop) {
        // What the window manager did to the window shows in these.
        #[cfg(all(unix, not(target_os = "macos")))]
        let placed = matches!(
            event,
            WindowEvent::Resized(_) | WindowEvent::Moved(_) | WindowEvent::Focused(_)
        );
        self.handle_main_event_inner(event, event_loop);
        #[cfg(all(unix, not(target_os = "macos")))]
        if placed {
            self.keep_overlay_maximized();
        }
    }

    /// X11: keep an overlay maximized, the way the Wayland backend keeps a
    /// [`Stacking::Normal`] one. While maximized, its min and max size are
    /// pinned to the size it has, so the window manager offers no way to
    /// resize it, and — a maximized window that can't be resized having no
    /// other size to go back to — no way to move it either. Should it be
    /// unmaximized all the same, it asks to be maximized again; only then, so
    /// a window manager that never maximizes it isn't asked over and over.
    #[cfg(all(unix, not(target_os = "macos")))]
    fn keep_overlay_maximized(&mut self) {
        if self.window_config.overlay.is_none() {
            return;
        }
        let Some(win) = self.main_win.clone() else {
            return;
        };
        if win.is_maximized() {
            let size = win.inner_size();
            if self.overlay_pinned != Some(size) {
                win.set_min_inner_size(Some(size));
                win.set_max_inner_size(Some(size));
                self.overlay_pinned = Some(size);
            }
        } else if self.overlay_pinned.take().is_some() {
            win.set_min_inner_size(None::<PhysicalSize<u32>>);
            win.set_max_inner_size(None::<PhysicalSize<u32>>);
            win.set_maximized(true);
        }
    }

    fn handle_main_event_inner(&mut self, event: WindowEvent, event_loop: &ActiveEventLoop) {
        match event {
            WindowEvent::CloseRequested => self.close_window(event_loop),
            WindowEvent::Moved(_) => {
                if let Some(win) = self.main_win.as_ref() {
                    self.window_position = logical_position(win);
                }
                // The main window changed screen position. Override-redirect
                // popups are unmanaged top-level windows that don't follow
                // their "parent", so we have to reposition them manually
                // each time the main window moves. (On macOS the window server
                // has carried them along already — see `macos_popup` — and
                // this finds them in place.)
                self.reposition_popup();
                // The screen rect is relative to the window, and the window may
                // even have crossed onto another display.
                self.refresh_screen();
                #[cfg(windows)]
                {
                    self.refit_fullscreen = true;
                }
            }
            // The main window took the keyboard back while a menu was up, so
            // something outside the menu was clicked — the title bar, most
            // often, on the way to dragging the window. Native menus don't
            // survive that. (On Windows and macOS a menu never takes the
            // keyboard in the first place: see the arm below.)
            WindowEvent::Focused(true) => {
                self.main_focused = true;
                self.dismiss_transient_popup(event_loop);
                // A display's resolution or scaling changed in another app —
                // "Larger Text" in System Settings — tells the window nothing
                // when the scale factor stays the same, so this is where it is
                // first seen.
                self.refresh_screen();
                self.probe_ime(event_loop);
            }
            // On Windows and macOS a menu leaves the keyboard with the window
            // it drops from (see `win32_popup`, `macos_popup`), so this losing
            // it is the user going elsewhere — another app, or a dialog of
            // this one. (Whether the app as a whole has lost it is worked out
            // in `about_to_wait`.)
            WindowEvent::Focused(false) => {
                self.main_focused = false;
                #[cfg(any(windows, target_os = "macos"))]
                self.keyboard_left(None, event_loop);
            }
            WindowEvent::Resized(new_size) => {
                self.physical = new_size;
                if let Some(s) = self.main_surface.as_mut() {
                    s.resize(self.physical);
                }
                relayout(&mut self.root, self.physical, self.scale, self.design_size);
                // Dragging the top or left edge resizes *and* moves the window.
                self.refresh_screen();
                self.needs_redraw = true;
                #[cfg(windows)]
                {
                    self.refit_fullscreen = true;
                }
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                mut inner_size_writer,
            } => {
                // Before winit gets to place the window itself, which it
                // otherwise sends back to the display it is leaving. A
                // fullscreen window fills the display it is crossing to, at
                // that display's size, rather than the rect Windows suggests.
                #[cfg(windows)]
                if let Some(win) = self.main_win.clone() {
                    if self.is_fullscreen() {
                        if let Some(size) = crate::win32_fullscreen::follow_dpi_change(&win) {
                            let _ = inner_size_writer.request_inner_size(size);
                        }
                        self.refit_fullscreen = true;
                    } else {
                        crate::win32_dpi::follow_dpi_change(&win);
                    }
                }
                self.adopt_scale(scale_factor as f32, &mut inner_size_writer);
                self.needs_redraw = true;
            }
            // winit sends no `CursorMoved` with this when the pointer comes
            // back to the very spot it was last reported at — as it does when
            // a popup that opened under it closes again: on Windows it never
            // reports the same position twice in a row. Unreported, the pointer
            // would have no position here, and the next click nowhere to land,
            // so take up the one it was last seen at. Where winit does report a
            // move, that one follows straight away.
            WindowEvent::CursorEntered { device_id } => {
                if let Some(position) = self.last_pointer {
                    let moved = WindowEvent::CursorMoved {
                        device_id,
                        position,
                    };
                    self.handle_main_event(moved, event_loop);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                self.last_pointer = Some(position);
                let content = self.root.bounds().into();
                let (origin_x, origin_y) = origin(content, self.scale, self.physical);
                let pos = physical_to_logical(position, self.scale, origin_x, origin_y);
                self.cursor = Some(pos);
                let ctx = self.dispatch(&Event::PointerMove { pos }, event_loop);
                // The widget the pointer now rests over picks the shape; an
                // unanswered move falls back to the arrow.
                if let Some(win) = self.main_win.clone() {
                    reconcile_cursor(&win, &mut self.cursor_icon, ctx.cursor_request);
                }
            }
            WindowEvent::CursorLeft { .. } => {
                // Ignore the leave while a button-held drag owns the pointer:
                // the OS grab keeps motion flowing past the window edge, so the
                // drag genuinely continues even though winit reports a leave
                // here (see `drag_grab_active`). Honoring it would cut a
                // scrollbar / slider thumb drag short.
                if self.drag_grab_active() {
                    return;
                }
                self.cursor = None;
                self.dispatch(&Event::PointerLeave, event_loop);
                // Back to the arrow so a stale hand / I-beam doesn't linger if
                // the pointer re-enters over empty space.
                if let Some(win) = self.main_win.clone() {
                    reconcile_cursor(&win, &mut self.cursor_icon, Some(Cursor::Default));
                }
            }
            WindowEvent::MouseInput {
                state,
                button: winit_button,
                ..
            } => {
                let Some(button) = map_button(winit_button) else {
                    return;
                };
                // Track the OS pointer grab before anything can bail out, so the
                // held-button count stays balanced regardless of cursor state.
                match state {
                    ElementState::Pressed => self.buttons.press(),
                    ElementState::Released => self.buttons.release(),
                }
                let Some(pos) = self.cursor else { return };
                let modifiers = self.modifiers;
                let event = match state {
                    ElementState::Pressed => Event::PointerDown {
                        pos,
                        button,
                        modifiers,
                    },
                    ElementState::Released => Event::PointerUp {
                        pos,
                        button,
                        modifiers,
                    },
                };
                self.dispatch_button(state, event, event_loop);
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // The wheel carries no position; use the last cursor location.
                let Some((pos, scale)) = self.wheel_target(None) else {
                    return;
                };
                let (delta_x, delta_y) = scroll_delta_lines(delta, scale);
                self.dispatch(
                    &Event::Scroll {
                        pos,
                        delta_x,
                        delta_y,
                    },
                    event_loop,
                );
            }
            // File drag-and-drop. winit delivers these one path at a time and
            // without a cursor position, so we only buffer here; the actual
            // `DragEnter` / `DragLeave` / `Drop` events are synthesized and
            // coalesced in `flush_file_drag`, called from `about_to_wait`.
            WindowEvent::HoveredFile(path) => {
                self.drag_hovered.push(path);
            }
            WindowEvent::HoveredFileCancelled => {
                if self.drag_active {
                    self.dispatch(&Event::DragLeave, event_loop);
                }
                self.drag_hovered.clear();
                self.drag_active = false;
            }
            WindowEvent::DroppedFile(path) => {
                self.drag_dropped.push(path);
            }
            WindowEvent::ModifiersChanged(new_mods) => {
                self.modifiers_changed(&new_mods, event_loop);
            }
            WindowEvent::KeyboardInput {
                event: key,
                is_synthetic,
                ..
            } => {
                self.dispatch_key(&key, None, is_synthetic, event_loop);
            }
            WindowEvent::Ime(ime) => self.dispatch_ime(ime, None, event_loop),
            // Ours or the window system's, always the whole window: partial
            // frames are painted from `about_to_wait`.
            WindowEvent::RedrawRequested => {
                self.paint_main(&Damage::FULL);
                self.mark_popups_dirty();
            }
            _ => {}
        }
    }

    fn handle_popup_event(&mut self, idx: usize, event: WindowEvent, event_loop: &ActiveEventLoop) {
        match event {
            WindowEvent::CloseRequested => {
                self.dismiss_via_escape(event_loop);
            }
            // The menu itself lost the keyboard: the user switched to another
            // app, or to another window of this one. Only the popup on top of
            // the stack speaks for the stack — a *parent* popup loses focus for
            // an innocent reason, namely a nested popup of its own opening
            // above it (a dropdown inside a dialog). Except on Windows and
            // macOS, where that nested popup leaves the keyboard with the
            // dialog, and the dialog losing it is the user going elsewhere.
            WindowEvent::Focused(focused) => {
                let Some(p) = self.popups.get_mut(idx) else {
                    return;
                };
                p.focused = focused;
                if focused {
                    p.was_focused = true;
                    if p.kind == PopupKind::Dialog {
                        self.probe_ime(event_loop);
                    }
                    return;
                }
                // A brand-new popup window reports one unfocused *before* it is
                // given the keyboard, so a loss only means anything once it has
                // actually held it.
                if !p.was_focused {
                    return;
                }
                if idx + 1 == self.popups.len() {
                    self.dismiss_transient_popup(event_loop);
                }
                #[cfg(any(windows, target_os = "macos"))]
                if self.popups[idx].kind == PopupKind::Dialog {
                    self.keyboard_left(Some(idx), event_loop);
                }
            }
            WindowEvent::Moved(_) => {
                // A managed popup (typically a dialog) was dragged by the
                // user / WM. Override-redirect popups nested inside it
                // (e.g. an open dropdown) need to follow.
                self.reposition_popup();
                // And a dialog may have crossed onto another display.
                self.refresh_dialog_dpi(idx);
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor,
                mut inner_size_writer,
            } => {
                self.adopt_dialog_scale(idx, scale_factor as f32, &mut inner_size_writer);
            }
            WindowEvent::Resized(new_size) => {
                if let Some(p) = self.popups.get_mut(idx) {
                    p.physical = new_size;
                    p.surface.resize(new_size);
                    p.needs_redraw = true;
                }
            }
            // As in the main window: winit may not report where the pointer
            // came back in.
            WindowEvent::CursorEntered { device_id } => {
                if let Some(position) = self.popups.get(idx).and_then(|p| p.last_pointer) {
                    let moved = WindowEvent::CursorMoved {
                        device_id,
                        position,
                    };
                    self.handle_popup_event(idx, moved, event_loop);
                }
            }
            WindowEvent::CursorMoved { position, .. } => {
                let Some(p) = self.popups.get_mut(idx) else {
                    return;
                };
                p.last_pointer = Some(position);
                let pos = popup_position_to_widget(position, p);
                p.cursor = Some(pos);
                let ctx = self.dispatch(&Event::PointerMove { pos }, event_loop);
                if let Some(p) = self.popups.get_mut(idx) {
                    let win = p.win.clone();
                    reconcile_cursor(&win, &mut p.cursor_icon, ctx.cursor_request);
                }
                self.mark_popups_dirty();
            }
            WindowEvent::CursorLeft { .. } => {
                // As in the main window: keep a button-held drag alive across
                // the popup edge instead of cutting it short on the spurious
                // winit leave.
                if self.drag_grab_active() {
                    return;
                }
                if let Some(p) = self.popups.get_mut(idx) {
                    p.cursor = None;
                }
                self.dispatch(&Event::PointerLeave, event_loop);
                if let Some(p) = self.popups.get_mut(idx) {
                    let win = p.win.clone();
                    reconcile_cursor(&win, &mut p.cursor_icon, Some(Cursor::Default));
                }
                self.mark_popups_dirty();
            }
            WindowEvent::MouseInput {
                state,
                button: winit_button,
                ..
            } => {
                let Some(button) = map_button(winit_button) else {
                    return;
                };
                match state {
                    ElementState::Pressed => self.buttons.press(),
                    ElementState::Released => self.buttons.release(),
                }
                let Some(pos) = self.popups.get(idx).and_then(|p| p.cursor) else {
                    return;
                };
                let modifiers = self.modifiers;
                let event = match state {
                    ElementState::Pressed => Event::PointerDown {
                        pos,
                        button,
                        modifiers,
                    },
                    ElementState::Released => Event::PointerUp {
                        pos,
                        button,
                        modifiers,
                    },
                };
                self.dispatch_button(state, event, event_loop);
                self.mark_popups_dirty();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                // As in the main window, the wheel lands at the last cursor
                // location. Pixel deltas are in the physical pixels of the
                // window under it, and a dialog may sit on a display of its own
                // DPI.
                let Some((pos, scale)) = self.wheel_target(Some(idx)) else {
                    return;
                };
                let (delta_x, delta_y) = scroll_delta_lines(delta, scale);
                self.dispatch(
                    &Event::Scroll {
                        pos,
                        delta_x,
                        delta_y,
                    },
                    event_loop,
                );
                self.mark_popups_dirty();
            }
            WindowEvent::ModifiersChanged(new_mods) => {
                self.modifiers_changed(&new_mods, event_loop);
            }
            WindowEvent::KeyboardInput {
                event: key,
                is_synthetic,
                ..
            } => {
                self.dispatch_key(&key, Some(idx), is_synthetic, event_loop);
                self.mark_popups_dirty();
            }
            WindowEvent::Ime(ime) => {
                self.dispatch_ime(ime, Some(idx), event_loop);
                self.mark_popups_dirty();
            }
            WindowEvent::RedrawRequested => {
                self.paint_popup(idx);
            }
            _ => {}
        }
    }

    /// Where a wheel turn sent to the window at `idx` in the popup stack — the
    /// main window for `None` — lands, and the scale of the window it lands in.
    /// That is the pointer's place in that window, or, with the pointer over a
    /// popup instead, its place there: Windows can send the wheel to the window
    /// holding the keyboard rather than the one under the pointer ("Scroll
    /// inactive windows" turned off), and a menu leaves the keyboard with the
    /// window it drops from.
    fn wheel_target(&self, idx: Option<usize>) -> Option<(Point, f32)> {
        let own = match idx {
            None => self.cursor.map(|pos| (pos, self.scale)),
            Some(idx) => self
                .popups
                .get(idx)
                .and_then(|p| Some((p.cursor?, p.scale))),
        };
        own.or_else(|| {
            self.popups
                .iter()
                .rev()
                .find_map(|p| Some((p.cursor?, p.scale)))
        })
    }

    /// Dispatch a mouse button's press or release, holding back a release
    /// that follows its press too closely to be seen — see [`QuickRelease`].
    fn dispatch_button(&mut self, state: ElementState, event: Event, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        match state {
            ElementState::Pressed => {
                self.dispatch(&event, event_loop);
                self.quick_release.press(now);
            }
            ElementState::Released => {
                if let Some(event) = self.quick_release.release(event, now) {
                    self.dispatch(&event, event_loop);
                }
            }
        }
    }

    /// Dispatch the release that is held back, if there is one.
    fn flush_quick_release(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(event) = self.quick_release.take() {
            self.dispatch(&event, event_loop);
            self.mark_popups_dirty();
        }
    }

    /// Mark every popup window dirty. Cheap, and the right thing after any
    /// dispatch: a single event can change widgets shown in several popups at
    /// once (e.g. closing a nested dropdown repaints the dialog beneath it).
    fn mark_popups_dirty(&mut self) {
        for p in &mut self.popups {
            p.needs_redraw = true;
        }
    }

    /// Repaint the popups `damage` to the main window shows through: a popup
    /// without a see-through surface paints the app beneath itself.
    fn mark_popups_under(&mut self, damage: &Damage) {
        for p in &mut self.popups {
            if damage.intersects(p.anchor) {
                p.needs_redraw = true;
            }
        }
    }

    /// The system switched to `appearance`: repaint every window in the
    /// matching theme, unless it is the one showing already or the
    /// environment pinned the other.
    fn follow_system(&mut self, appearance: Appearance) {
        if !self.themes.follow(appearance) {
            return;
        }
        self.needs_redraw = true;
        self.mark_popups_dirty();
        // X11 decorations follow the hint on each window, so pass it on.
        #[cfg(all(unix, not(target_os = "macos")))]
        {
            let theme = self.window_theme();
            let wins = self
                .main_win
                .iter()
                .chain(self.popups.iter().map(|p| &p.win));
            for win in wins {
                win.set_theme(theme);
            }
        }
    }

    /// The theme to hand a window, which decides how the system draws its
    /// title bar and frame. macOS and Windows match the system's own
    /// appearance by themselves, given `None`, so only a pinned one is passed
    /// on. An X11 window manager goes by a hint on each window instead, which
    /// is set to whatever is showing.
    fn window_theme(&self) -> Option<winit::window::Theme> {
        let x11 = cfg!(all(unix, not(target_os = "macos")));
        (x11 || !self.themes.follows_system()).then(|| match self.themes.appearance() {
            Appearance::Light => winit::window::Theme::Light,
            Appearance::Dark => winit::window::Theme::Dark,
        })
    }

    /// Whether an OS pointer grab is currently keeping a widget's drag alive
    /// past the window edge — a mouse button is held *and* a widget is
    /// capturing the pointer from that press.
    ///
    /// This is the signal to ignore winit's `CursorLeft`: on X11 the pointer is
    /// implicitly grabbed for the lifetime of a button press, during which
    /// motion keeps being delivered even after the cursor crosses the window
    /// edge — but winit still reports that crossing as a leave (an `XI_Leave`
    /// with mode `WhileGrabbed`, which it does not filter out). Treating it as a
    /// real leave would end a scrollbar / slider thumb drag the moment the
    /// cursor stepped outside. Wayland's compositor sends no leave at all during
    /// its own implicit grab, so suppressing the winit one makes the backends
    /// agree. Requiring an active capture keeps a popup-held capture (an open
    /// menu / dropdown the user navigates without holding a button) still
    /// receiving its leave.
    fn drag_grab_active(&self) -> bool {
        self.buttons.any_held() && self.root.captures_pointer()
    }

    /// The window's close button was clicked, or the macOS application menu's
    /// own Quit chosen. Give the root a chance to react before we quit: a
    /// widget used directly as the window root (rather than hosted in a
    /// `Modal`) gets its `on_cancel` here, so a dialog-as-window can revert
    /// pending edits on close, just as Escape or a `Modal`'s close would, and
    /// an editor can save. Most roots leave this a no-op.
    fn close_window(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(mut may_close) = self.on_close.take() {
            let mut ctx = self.event_ctx();
            let close = may_close(&mut ctx);
            self.on_close = Some(may_close);
            self.apply_ctx(&mut ctx, event_loop);
            if !close {
                return;
            }
        }
        let mut ctx = EventCtx::with_fullscreen(self.is_fullscreen());
        ctx.window_position = self.window_position;
        self.root.on_cancel(&mut ctx);
        self.root_released = true;
        event_loop.exit();
    }

    /// Run the tasks that were woken — see [`crate::spawn`] — and let the
    /// widgets see what they changed, as after an event; close the window if
    /// one asked to.
    fn run_tasks(&mut self, event_loop: &ActiveEventLoop) {
        if crate::tasks::run_ready() {
            self.dispatch(&Event::Tick, event_loop);
        }
        if crate::tasks::take_close_request() {
            self.root_released = true;
            event_loop.exit();
        }
    }

    /// Open the dialogs asked for since the last event — from an
    /// `on_update`, an item of the macOS menu bar, the startup, code that
    /// isn't a handler — and close those closed from outside: what a dispatch
    /// through the root does at its end, for everything else. Waits for the
    /// window, which the dialogs are centered over.
    fn update_dialogs(&mut self) {
        if self.main_win.is_none() {
            return;
        }
        let changed = self
            .dialogs
            .as_ref()
            .is_some_and(|dialogs| dialogs.borrow_mut().update(None));
        if changed {
            self.needs_redraw = true;
            self.mark_popups_dirty();
        }
    }

    /// A fresh [`EventCtx`] for a dispatch, filled in with what the runtime
    /// knows about the window.
    fn event_ctx(&self) -> EventCtx {
        let mut ctx = EventCtx::with_fullscreen(self.is_fullscreen());
        ctx.modifiers = self.modifiers;
        ctx.window_position = self.window_position;
        ctx
    }

    /// Dispatch `event` into the widget tree and apply the requests it left on
    /// the [`EventCtx`], which comes back for the caller to read what it acts
    /// on itself. Then settle the input method: a key or a click may have
    /// moved the focus, which the widget now holding it is asked about — see
    /// [`ImeTracker`].
    fn dispatch(&mut self, event: &Event, event_loop: &ActiveEventLoop) -> EventCtx {
        let ctx = self.dispatch_once(event, event_loop);
        if let Some(probe) = self.ime.settle(event, ctx.ime_area) {
            let answer = self.dispatch_once(&probe, event_loop);
            self.ime.probed(answer.ime_area);
        }
        self.apply_ime();
        ctx
    }

    /// Ask the focused widget whether it takes text, as [`Self::dispatch`] does
    /// after a key or a click, for a moment the focus may have moved without
    /// either: the first focus, given at startup, and a window coming to the
    /// front.
    fn probe_ime(&mut self, event_loop: &ActiveEventLoop) {
        let probe = self.ime.probe();
        let answer = self.dispatch_once(&probe, event_loop);
        self.ime.probed(answer.ime_area);
        self.apply_ime();
    }

    /// Hand what the platform's input method reports for the window at `from`
    /// — its index in the popup stack, or `None` for the main window — to the
    /// widget tree as an [`Event::Ime`].
    fn dispatch_ime(&mut self, ime: WinitIme, from: Option<usize>, event_loop: &ActiveEventLoop) {
        let event = match ime {
            // The composition starts with its first preedit; nothing to tell.
            WinitIme::Enabled => None,
            WinitIme::Preedit(text, cursor) => self.ime.preedit(text, cursor),
            WinitIme::Commit(text) => self.ime.commit(text),
            // Turned off — by us, or by the user switching input sources on a
            // Mac — with whatever was being composed gone.
            WinitIme::Disabled => self.ime.cancel(),
        };
        // As for keys: a window under a dialog has no business typing into it.
        if let Some(event) = event
            && !self.under_dialog(from)
        {
            self.dispatch(&event, event_loop);
        }
    }

    /// Let the platform's input method at the keyboard while the focused widget
    /// takes text, anchored at its caret, and keep it away while it doesn't:
    /// what [`ImeTracker::wanted`] says, on the window holding the keyboard.
    ///
    /// That window is the dialog on top of the popup stack, if one is open — a
    /// dialog is modal, and a menu takes no text — else the main window. A
    /// dialog's window comes and goes in `sync_popup`, after the dispatch that
    /// opened or closed it, which is why `about_to_wait` calls this again.
    fn apply_ime(&mut self) {
        let target = self.ime.wanted().and_then(|area| {
            match self
                .popups
                .iter()
                .rposition(|p| p.kind == PopupKind::Dialog)
            {
                Some(idx) => {
                    let p = &self.popups[idx];
                    let local = Rect::new(area.x - p.anchor.x, area.y - p.anchor.y, area.w, area.h);
                    Some((p.win.clone(), physical_rect(local, p.scale, 0, 0)))
                }
                None => {
                    let win = self.main_win.clone()?;
                    let content = self.root.bounds().into();
                    let (origin_x, origin_y) = origin(content, self.scale, self.physical);
                    Some((win, physical_rect(area, self.scale, origin_x, origin_y)))
                }
            }
        });
        if let Some((id, _)) = self.ime_on
            && target.as_ref().map(|(win, _)| win.id()) != Some(id)
        {
            if let Some(win) = self.window_by_id(id) {
                // An input method that held a composition when the focus left
                // would carry on with it when the input method comes back.
                #[cfg(target_os = "macos")]
                if self.ime.is_composing() {
                    discard_composition(&win);
                }
                win.set_ime_allowed(false);
            }
            // A text field that lost the focus mid-composition has dropped its
            // preedit by itself; one that keeps it, under an open menu, hears
            // of it from the probe once the menu is gone.
            let _ = self.ime.cancel();
            self.ime_on = None;
        }
        let Some((win, area)) = target else {
            return;
        };
        if self.ime_on.is_none() {
            win.set_ime_allowed(true);
        }
        if self.ime_on.map(|(_, on)| on) != Some(area) {
            win.set_ime_cursor_area(
                PhysicalPosition::new(area.x, area.y),
                PhysicalSize::new(area.w.max(1) as u32, area.h.max(1) as u32),
            );
        }
        self.ime_on = Some((win.id(), area));
    }

    /// The main window or the popup window with id `id`, if it is still open.
    fn window_by_id(&self, id: WindowId) -> Option<Rc<Window>> {
        if self.main_id == Some(id) {
            return self.main_win.clone();
        }
        self.popups
            .iter()
            .find(|p| p.win_id == id)
            .map(|p| p.win.clone())
    }

    fn dispatch_once(&mut self, event: &Event, event_loop: &ActiveEventLoop) -> EventCtx {
        let mut ctx = self.event_ctx();
        crate::event::note_enter(event);
        self.root.event(event, &mut ctx);
        self.apply_ctx(&mut ctx, event_loop);
        ctx
    }

    /// Run the items the macOS menu bar has fired since the last time, each as
    /// a dispatch of its own: an [`EventCtx`] like any event's, handed to the
    /// item's callback, and whatever it asks for carried out — see
    /// `macos_menu`. The application menu's own Quit closes the window as its
    /// close button does.
    #[cfg(target_os = "macos")]
    fn run_menu_commands(&mut self, event_loop: &ActiveEventLoop) {
        for command in crate::macos_menu::take_commands() {
            if event_loop.exiting() {
                break;
            }
            match command {
                crate::macos_menu::Command::Quit => self.close_window(event_loop),
                crate::macos_menu::Command::Item(tag) => {
                    let mut ctx = self.event_ctx();
                    crate::macos_menu::fire(tag, &mut ctx);
                    self.apply_ctx(&mut ctx, event_loop);
                    // An item may have moved the focus, as a key or a click
                    // may: opened a dialog, say.
                    self.probe_ime(event_loop);
                }
            }
        }
    }

    /// macOS: bring the system menu bar's key equivalents in line with what
    /// the widgets have just done — an item enabled or disabled, a dialog
    /// opened or closed, which disables the app's items while it is open. See
    /// `macos_menu`.
    #[cfg(target_os = "macos")]
    fn refresh_menu_keys(&self) {
        if !crate::macos_menu::installed() {
            return;
        }
        let mut popups = Vec::new();
        self.root.collect_popups(&mut popups);
        crate::macos_menu::refresh(!popups.is_empty());
    }

    /// Carry out what the widgets asked for while handling an event — or a
    /// menu item's callback, on macOS — through `ctx`.
    fn apply_ctx(&mut self, ctx: &mut EventCtx, event_loop: &ActiveEventLoop) {
        // An Edit menu's command, for the focused widget.
        if let Some(command) = ctx.edit_request.take() {
            self.root.edit(command, ctx);
        }
        self.redraw.update(&mut *self.root, ctx);
        if crate::event::note_focused_edits(self.root.edit_commands()) {
            self.redraw.update(&mut *self.root, ctx);
        }
        #[cfg(target_os = "macos")]
        self.refresh_menu_keys();
        if ctx.paint_requested {
            self.needs_redraw = true;
            self.mark_popups_dirty();
        } else if !ctx.damage.is_empty() {
            self.damage.merge(&ctx.damage);
            self.mark_popups_under(&ctx.damage);
        }
        // Push-based tick keep-alive: any widget that asked for another tick
        // (e.g. a scrollbar auto-repeating while held) latches it here, no
        // matter how deeply it's nested — no `wants_ticks()` forwarding needed.
        if ctx.tick_requested {
            self.tick_requested = true;
        }
        if let Some(at) = ctx.tick_at {
            self.tick_deadline = Some(self.tick_deadline.map_or(at, |d| d.min(at)));
        }
        if ctx.close_requested {
            self.root_released = true;
            event_loop.exit();
        }
        if let Some(size) = ctx.resize_request {
            self.apply_resize(size);
        }
        if let Some(fullscreen) = ctx.fullscreen_request {
            self.apply_fullscreen(fullscreen);
        }
        if let Some(title) = ctx.title_request.take() {
            self.apply_title(title);
        }
        if ctx.drag_request.is_some() {
            // A widget asked to start an outbound drag. winit exposes no API to
            // initiate a drag-and-drop operation on any of its platforms
            // (macOS, Windows, X11), so we can only drop the request here —
            // drag *sources* are a Wayland-only capability (see
            // `EventCtx::start_drag`). Receiving drops still works everywhere.
        }
        // A drop target may have called `accept_drop`, but the OS has already
        // committed to offering the file drag on the winit backends — we can't
        // refuse it the way Wayland can — so the flag is advisory here and the
        // `Drop` is delivered regardless. saudade's own drop targets on Windows
        // and X11 are the exception: `flush_os_drags` reads the flag off the
        // returned context.
        let _ = ctx.accepted_drop;
    }

    /// Dispatch the drags saudade's own drop target queued (see `win32_drop`
    /// and `x11_drop`), with the positions it reported, and tell it whether a
    /// widget took each one. A drop where none did ends the drag instead, as on
    /// Wayland.
    #[cfg(any(windows, all(unix, not(target_os = "macos"))))]
    fn flush_os_drags(&mut self, event_loop: &ActiveEventLoop) {
        use os_drop::Drag;
        let Some(drags) = self.os_drags.clone() else {
            return;
        };
        for drag in drags.take() {
            let (scale, content) = (self.scale, self.root.bounds().into());
            let (origin_x, origin_y) = origin(content, scale, self.physical);
            let at = |p| physical_to_logical(p, scale, origin_x, origin_y);
            match drag {
                Drag::Enter(p) => {
                    let ctx = self.dispatch(&Event::DragEnter { pos: at(p) }, event_loop);
                    drags.set_accepted(Some(ctx.accepted_drop.is_some()));
                }
                Drag::Move(p) => {
                    let ctx = self.dispatch(&Event::DragMove { pos: at(p) }, event_loop);
                    drags.set_accepted(Some(ctx.accepted_drop.is_some()));
                }
                Drag::Leave => {
                    drags.set_accepted(None);
                    self.dispatch(&Event::DragLeave, event_loop);
                }
                Drag::Drop(p, data) => {
                    let event = match drags.accepted() {
                        Some(false) => Event::DragLeave,
                        _ => Event::Drop { pos: at(p), data },
                    };
                    drags.set_accepted(None);
                    self.dispatch(&event, event_loop);
                }
            }
        }
    }

    /// Turn the file paths buffered from `HoveredFile` / `DroppedFile` events
    /// into coalesced [`Event::DragEnter`] / [`Event::Drop`] events. Called once
    /// per loop iteration from `about_to_wait`, after the event burst that
    /// delivered the individual paths has settled, so all files from one drag
    /// arrive in a single event.
    ///
    /// winit carries no cursor position with these events, so the drop point is
    /// the last in-window pointer location (`self.cursor`) — exact on platforms
    /// that move the cursor during a drag, stale otherwise. Defaults to the
    /// origin when the pointer has never entered the window.
    fn flush_file_drag(&mut self, event_loop: &ActiveEventLoop) {
        if self.drag_hovered.is_empty() && self.drag_dropped.is_empty() {
            return;
        }
        let pos = self.cursor.unwrap_or(Point::new(0, 0));

        if !self.drag_active && !self.drag_hovered.is_empty() {
            self.drag_active = true;
            self.drag_hovered.clear();
            self.dispatch(&Event::DragEnter { pos }, event_loop);
        }

        if !self.drag_dropped.is_empty() {
            let data = DragData::from_paths(std::mem::take(&mut self.drag_dropped));
            self.dispatch(&Event::Drop { pos, data }, event_loop);
            self.drag_hovered.clear();
            self.drag_active = false;
        }
    }

    /// Resize the window to `size` logical pixels, at the widget's request.
    /// winit applies the new inner size either synchronously (returning the new
    /// physical size, which we adopt right away) or by emitting a later
    /// `Resized` event — which runs the same surface-resize + relayout path.
    ///
    /// Asked for in physical pixels, since `size` counts *saudade's* logical
    /// pixels and a UI scale makes those larger than the platform's own unit.
    /// Whether the main window is fullscreen. winit tracks this itself,
    /// including a switch the user made through the platform (macOS's green
    /// button), so there is no copy of it to keep in sync here.
    fn is_fullscreen(&self) -> bool {
        self.main_win
            .as_ref()
            .is_some_and(|w| w.fullscreen().is_some())
    }

    /// Give the main window a new title, at a widget's request (see
    /// [`EventCtx::set_window_title`]).
    fn apply_title(&mut self, title: String) {
        if let Some(win) = self.main_win.as_ref() {
            win.set_title(&title);
        }
        self.window_config.title = title;
    }

    /// Put the main window into borderless fullscreen on the display it is on,
    /// or back into an ordinary window, at a widget's request (see
    /// [`EventCtx::set_fullscreen`]). The size change arrives as a `Resized`
    /// event like any other, which relayouts and repaints.
    fn apply_fullscreen(&mut self, fullscreen: bool) {
        let Some(win) = self.main_win.clone() else {
            return;
        };
        if self.window_config.overlay.is_some() {
            return;
        }
        if fullscreen == self.is_fullscreen() {
            return;
        }
        if fullscreen {
            #[cfg(windows)]
            {
                self.fullscreen_home = crate::win32_fullscreen::remember(&win);
            }
            win.set_fullscreen(Some(Fullscreen::Borderless(None)));
        } else {
            // On Windows the window may have been moved to another display
            // meanwhile, which winit's restore knows nothing about.
            #[cfg(windows)]
            crate::win32_fullscreen::leave(&win, self.fullscreen_home.take());
            #[cfg(not(windows))]
            win.set_fullscreen(None);
        }
        self.needs_redraw = true;
        if !fullscreen && let Some(size) = self.windowed_resize.take() {
            self.apply_resize(size);
        }
    }

    /// Windows: make a fullscreen main window fill the display it is on, after
    /// something moved or resized it — Win+Shift+Left / Right, most often, which
    /// moves it to the next display like any other window. See
    /// [`crate::win32_fullscreen`].
    #[cfg(windows)]
    fn refit_fullscreen(&mut self) {
        let Some(win) = self.main_win.clone() else {
            return;
        };
        if self.is_fullscreen() {
            crate::win32_fullscreen::refit(&win);
        }
    }

    fn apply_resize(&mut self, size: Size) {
        let Some(win) = self.main_win.clone() else {
            return;
        };
        if self.window_config.overlay.is_some() {
            // An overlay is the size of the display, whatever is asked.
            return;
        }
        if self.is_fullscreen() {
            self.windowed_resize = Some(size);
            return;
        }
        let requested = self.to_physical(size);
        if let Some(new_phys) = win.request_inner_size(requested) {
            self.physical = new_phys;
            if let Some(s) = self.main_surface.as_mut() {
                s.resize(new_phys);
            }
            relayout(&mut self.root, self.physical, self.scale, self.design_size);
            self.needs_redraw = true;
        }
    }

    /// Drive animation ticks: if any widget in the tree wants ticks,
    /// dispatch [`Event::Tick`] when the interval has elapsed and ask
    /// the event loop to wake us up again at the next deadline.
    /// Otherwise revert to a plain `Wait` so the process stays idle
    /// when nothing is animating.
    fn pump_ticks(&mut self, event_loop: &ActiveEventLoop) {
        // Three reasons to dispatch a tick: a widget that *pulls* a steady
        // stream via `wants_ticks()` (e.g. an animation), or one that *pushed*
        // a one-shot request via `EventCtx::request_tick` (transient, e.g. a
        // held scrollbar arrow) — both paced at `TICK_INTERVAL` — and a
        // deadline from `EventCtx::request_tick_at` or a `Waker`, each due once.
        let now = Instant::now();
        let streaming = self.root.wants_ticks() || self.tick_requested;
        let deadline_due = self.tick_deadline.is_some_and(|d| d <= now);
        let woken = self.waker.take();
        if !streaming {
            self.last_tick = None;
        }
        let stream_due = streaming
            && match self.last_tick {
                None => true,
                Some(prev) => now.duration_since(prev) >= TICK_INTERVAL,
            };
        if stream_due || deadline_due || woken {
            if streaming {
                self.last_tick = Some(now);
            }
            if deadline_due {
                self.tick_deadline = None;
            }
            // Clear the push latch *before* dispatching: the tick handler
            // re-arms it (via `request_tick`) only if it still wants more, so a
            // widget that's done lets the ticks stop on their own.
            self.tick_requested = false;
            self.dispatch(&Event::Tick, event_loop);
        }
        // Sleep until whichever comes first: the stream's next tick, or the
        // earliest deadline. Neither means sleeping until something happens.
        let stream_next = (self.root.wants_ticks() || self.tick_requested)
            .then(|| self.last_tick.unwrap_or(now) + TICK_INTERVAL);
        // The tasks whose sleep is over wake — and the loop with them — and
        // the next one to wake is a deadline too.
        let sleeper_next = crate::tasks::fire_timers();
        let next = [stream_next, self.tick_deadline, sleeper_next]
            .into_iter()
            .flatten()
            .min();
        event_loop.set_control_flow(match next {
            Some(next) => ControlFlow::WaitUntil(next),
            None => ControlFlow::Wait,
        });
    }

    /// Take up the modifier keys winit reports as held now. A change is then
    /// shown under the pointer — see [`Self::rehover`].
    fn modifiers_changed(
        &mut self,
        new_mods: &winit::event::Modifiers,
        event_loop: &ActiveEventLoop,
    ) {
        let s = new_mods.state();
        let modifiers = Modifiers {
            shift: s.shift_key(),
            control: s.control_key(),
            alt: s.alt_key(),
            // Right Alt / Option = AltGr: reserved for composing
            // characters, so it must not trigger menu mnemonics.
            alt_graph: new_mods.ralt_state() == ModifiersKeyState::Pressed,
            logo: s.super_key(),
        };
        if modifiers != self.modifiers {
            self.modifiers = modifiers;
            self.rehover(event_loop);
        }
    }

    /// Dispatch a `PointerMove` where the pointer last was, though it hasn't
    /// moved, and show the cursor the widgets ask for there. Hover feedback
    /// that depends on more than the position — the modifiers, or a drag a
    /// key has just called off — so keeps up with it. The pointer is over the
    /// main window or over one of the popups, or over neither, when there's
    /// nothing to do.
    fn rehover(&mut self, event_loop: &ActiveEventLoop) {
        if let Some(pos) = self.cursor {
            let ctx = self.dispatch(&Event::PointerMove { pos }, event_loop);
            if let Some(win) = self.main_win.clone() {
                reconcile_cursor(&win, &mut self.cursor_icon, ctx.cursor_request);
            }
        } else if let Some((idx, pos)) = self
            .popups
            .iter()
            .enumerate()
            .find_map(|(i, p)| Some((i, p.cursor?)))
        {
            let ctx = self.dispatch(&Event::PointerMove { pos }, event_loop);
            if let Some(p) = self.popups.get_mut(idx) {
                let win = p.win.clone();
                reconcile_cursor(&win, &mut p.cursor_icon, ctx.cursor_request);
            }
        } else {
            return;
        }
        self.mark_popups_dirty();
    }

    /// Hand a key to the widget tree. `from` is the window it arrived at: its
    /// index in the popup stack, or `None` for the main window. While a mouse
    /// button is held the pointer's hover is run again after it, so a drag
    /// shows at once what a key did to it (Escape calling it off, say).
    fn dispatch_key(
        &mut self,
        key: &winit::event::KeyEvent,
        from: Option<usize>,
        is_synthetic: bool,
        event_loop: &ActiveEventLoop,
    ) {
        self.route_key(key, from, is_synthetic, event_loop);
        if self.buttons.any_held() {
            self.rehover(event_loop);
        }
    }

    fn route_key(
        &mut self,
        key: &winit::event::KeyEvent,
        from: Option<usize>,
        is_synthetic: bool,
        event_loop: &ActiveEventLoop,
    ) {
        let mapped = map_base_key(key);
        match key.state {
            // A key held down as a window takes the keyboard, which winit
            // reports as pressed again (Windows, X11). It went down somewhere
            // else, and was handled there: in the dialog it just closed, say,
            // which hands the keyboard to the one beneath — where the same
            // Escape would close that dialog too.
            ElementState::Pressed if is_synthetic => {}
            // A key pressed in a window with a dialog open over it, which would
            // reach that dialog through the widget tree. Windows and macOS
            // never give that window the keyboard, nor does an X11 window
            // manager that heeds `_NET_WM_STATE_MODAL`, but WSLg's lets it take
            // it (see `x11`). The release still goes through: nothing arms on a
            // press it hasn't seen, and one that went down in the dialog ends
            // there.
            ElementState::Pressed if self.under_dialog(from) => {}
            // Windows: a key the input method took for its composition. It
            // reaches the composition, as `WindowEvent::Ime`, and not the
            // widgets.
            ElementState::Pressed if key.logical_key == WKey::Named(WNamedKey::Process) => {}
            ElementState::Pressed => {
                // A key whose press a widget asked to swallow (e.g. the letter
                // that fired a menu item) is dropped wholesale — including OS
                // autorepeat — until its release, so neither the `KeyDown` nor
                // the text it produces reaches the tree.
                if self.swallow.drops_press(mapped) {
                    return;
                }
                if let Some(m) = mapped {
                    let ctx = self.dispatch(
                        &Event::KeyDown {
                            key: m,
                            modifiers: self.modifiers,
                        },
                        event_loop,
                    );
                    if ctx.swallow_key {
                        // The handler fully owns this press; drop its trailing
                        // text now and everything up to the release.
                        self.swallow.begin(mapped);
                        return;
                    }
                }
                if !self.modifiers.suppresses_text()
                    && let Some(text) = key.text.as_deref()
                {
                    for ch in text.chars() {
                        if (ch.is_control() && ch != '\t' && ch != '\n') || ch == '\r' {
                            continue;
                        }
                        let ctx = self.dispatch(
                            &Event::Char {
                                ch,
                                modifiers: self.modifiers,
                            },
                            event_loop,
                        );
                        if ctx.swallow_key {
                            // A handler fired on the text itself (a mnemonic
                            // routed through `Char` on this platform); swallow
                            // the rest of the press too.
                            self.swallow.begin(mapped);
                            return;
                        }
                    }
                }
            }
            ElementState::Released => {
                // The release that ends a swallowed press: consume it and arm
                // the key for normal handling again.
                if self.swallow.ends_on_release(mapped) {
                    return;
                }
                if let Some(m) = mapped {
                    self.dispatch(
                        &Event::KeyUp {
                            key: m,
                            modifiers: self.modifiers,
                        },
                        event_loop,
                    );
                }
            }
        }
    }

    /// Fold away a transient popup — a menu, a dropdown list — because
    /// something outside it took over the keyboard. A menu is a modal gesture
    /// that belongs to the click that opened it; clicking a title bar or
    /// switching apps ends the gesture, and every desktop's own menus close on
    /// it.
    ///
    /// A [`PopupKind::Dialog`] is *not* transient — it is a window in its own
    /// right and stays put — so this only acts while a [`PopupKind::Popup`] is
    /// on top. It dismisses by way of Escape, which the widget owning that
    /// popup consumes: that is what lets a dropdown open inside a dialog close
    /// without taking the dialog with it.
    ///
    /// What is on top is asked of the widget tree, not of the popup windows,
    /// which only catch up with it once the event burst is over. The keyboard
    /// moving from a dialog to the main window is two focus changes in one
    /// burst, both of which call this: going by the windows, the second would
    /// still see the dropdown the first one closed, and its Escape would cancel
    /// the dialog.
    fn dismiss_transient_popup(&mut self, event_loop: &ActiveEventLoop) {
        let mut requests = Vec::new();
        self.root.collect_popups(&mut requests);
        if requests
            .last()
            .is_some_and(|req| req.kind == PopupKind::Popup)
        {
            self.dismiss_via_escape(event_loop);
        }
    }

    /// Windows and macOS: the window at `idx` in the popup stack — the main
    /// window for `None` — lost the keyboard. If everything stacked above it is
    /// a transient popup, it was holding the keyboard for them (see
    /// `win32_popup`, `macos_popup`), so they go too.
    #[cfg(any(windows, target_os = "macos"))]
    fn keyboard_left(&mut self, idx: Option<usize>, event_loop: &ActiveEventLoop) {
        let above = idx.map_or(0, |idx| idx + 1);
        if self.popups[above..]
            .iter()
            .all(|p| p.kind == PopupKind::Popup)
        {
            self.dismiss_transient_popup(event_loop);
        }
    }

    /// Whether a dialog is open over the window at `idx` in the popup stack —
    /// the main window for `None`.
    fn under_dialog(&self, idx: Option<usize>) -> bool {
        let above = idx.map_or(0, |idx| idx + 1);
        self.popups[above..]
            .iter()
            .any(|p| p.kind == PopupKind::Dialog)
    }

    fn dismiss_via_escape(&mut self, event_loop: &ActiveEventLoop) {
        let mods = self.modifiers;
        self.dispatch(
            &Event::KeyDown {
                key: Key::Named(NamedKey::Escape),
                modifiers: mods,
            },
            event_loop,
        );
    }

    /// Paint `damage` of the main window and present it.
    ///
    /// Where the surface buffer still holds the last frame (softbuffer on X11
    /// and Windows, from the second frame on) only the damage is painted, in
    /// place, and only it is sent to the window system. A surface that never
    /// says what its buffer holds (macOS) gets the last frame kept in
    /// [`Self::retained`]: the damage is painted there and the whole of it
    /// copied over. Anything else — a full repaint, a buffer fresh from a
    /// resize — is painted whole, straight into the surface buffer.
    fn paint_main(&mut self, damage: &Damage) {
        crate::tasks::frame_painted();
        let content = self.root.bounds().into();
        let (origin_x, origin_y) = origin(content, self.scale, self.physical);
        let system_scale = self.os_scale();
        let (width, height) = (self.physical.width as i32, self.physical.height as i32);
        let Some(surface) = self.main_surface.as_mut() else {
            return;
        };
        let Some(mut surface_buf) = surface.frame() else {
            return;
        };
        let len = (width * height) as usize;
        if !damage.is_full() {
            self.retain_for = RETAIN_FRAMES;
        }
        let direct = surface_buf.age() == 1 && surface_buf.pixels().len() == len;
        if direct {
            // A buffer that comes back holding the last frame doesn't need
            // another copy kept: one fresh from a resize is painted whole.
            self.surface_keeps_frames = true;
            self.retained = None;
        }
        let retained = !direct && self.retained.as_ref().is_some_and(|r| r.len() == len);
        // Painting in part needs a whole last frame to paint over.
        let clips = ((direct || retained) && !damage.is_full()).then(|| {
            crate::damage::to_physical(damage, self.scale, (origin_x, origin_y), width, height)
        });
        if clips.is_none() {
            self.redraw.painting_whole(&mut *self.root);
        }
        let fonts = FontSet {
            sans: self.font.as_deref(),
            serif: self.serif_font.as_deref(),
            mono: self.mono_font.as_deref(),
        };
        let theme = self.themes.current();
        let (screen, display_dpi, bg) = (self.screen, self.display_dpi, &self.bg);
        let overlay = self.window_config.overlay.is_some();
        let root = &mut self.root;
        let redraw_root = self.redraw.root_handle();
        let mut paint = |pixels: &mut [u32], clip: Option<crate::damage::PhysRect>| {
            let mut painter =
                Painter::new(pixels, width, height, self.scale, origin_x, origin_y, fonts)
                    .with_screen(screen)
                    .with_display_dpi(display_dpi)
                    .with_redraw_root(redraw_root.clone());
            // `scale` above is saudade's logical→physical factor, which a UI
            // scale lifts above the display's own; widgets asking what the
            // *display* is set to want that one.
            painter.set_system_scale(system_scale);
            if let Some((x0, y0, x1, y1)) = clip {
                painter.set_clip_phys(x0, y0, x1 - x0, y1 - y0);
            }
            // A root that paints its own background covers the pattern anyway,
            // so only the letterbox around it is worth laying down — usually
            // nothing. An overlay shows nothing but what the root paints.
            if overlay {
                painter.fill(Color::TRANSPARENT);
            } else if root.paints_own_background() {
                painter.fill_pattern_around(
                    theme.background,
                    bg.pattern,
                    bg.ink(theme),
                    root.bounds(),
                );
            } else {
                painter.fill_pattern(theme.background, bg.pattern, bg.ink(theme));
            }
            crate::widget::paint_with_panes(root.as_mut(), &mut painter, theme);
        };
        let into_retained = clips.is_some() && retained;
        let target: &mut [u32] = match self.retained.as_mut() {
            Some(kept) if into_retained => kept,
            _ => surface_buf.pixels(),
        };
        match &clips {
            Some(clips) => clips.iter().for_each(|&clip| paint(target, Some(clip))),
            None => paint(target, None),
        }
        if crate::damage::checking() {
            let area = (0, 0, width, height);
            let whole = if clips.is_some() {
                let mut whole = vec![0; len];
                paint(&mut whole, None);
                crate::damage::report_stale(target, &whole, width, area, damage);
                whole
            } else {
                target.to_vec()
            };
            self.damage_check
                .presented(&whole, width, height, area, clips.as_deref());
        }
        if into_retained {
            if let Some(kept) = self.retained.as_ref() {
                surface_buf.pixels().copy_from_slice(kept);
            }
        } else if clips.is_none() && !self.surface_keeps_frames {
            if self.retain_for > 0 {
                // Painted whole into a surface that won't keep it, while
                // frames are being asked for in part: keep it here for the
                // next one to paint over.
                if damage.is_full() {
                    self.retain_for -= 1;
                }
                let kept = self.retained.get_or_insert_with(Vec::new);
                kept.clear();
                kept.extend_from_slice(surface_buf.pixels());
            } else {
                self.retained = None;
            }
        }
        // X11: the alpha visual is premultiplied, and only the painted part of
        // the window takes the pointer (see `x11::set_input_region`).
        #[cfg(all(unix, not(target_os = "macos")))]
        if overlay {
            let pixels = surface_buf.pixels();
            match &clips {
                // Painted over the last frame as it was presented: only what
                // was painted afresh needs premultiplying.
                Some(clips) if !into_retained => {
                    crate::painter::premultiply_rects(pixels, width, clips)
                }
                _ => crate::painter::premultiply(pixels),
            }
            let (w, h) = (self.physical.width as usize, self.physical.height as usize);
            let rects = crate::overlay::painted_region(pixels, w, h, 1.0);
            if self.input_region.as_ref() != Some(&rects) {
                if let Some(win) = &self.main_win {
                    crate::x11::set_input_region(win, &rects);
                }
                self.input_region = Some(rects);
            }
        }
        match &clips {
            Some(clips) => surface_buf.present_damaged(clips),
            None => surface_buf.present(),
        }
    }

    fn paint_popup(&mut self, idx: usize) {
        let Some(p) = self.popups.get_mut(idx) else {
            return;
        };
        let origin_x = -((p.anchor.x as f32 * p.scale).round() as i32);
        let origin_y = -((p.anchor.y as f32 * p.scale).round() as i32);
        // How far the pass may paint. Nominally the popup's footprint in
        // device pixels — but the window we got may be a shade larger than the
        // one we asked for: macOS sizes windows in *points* and rounds a
        // fractional content size up, so a popup requested at an odd number of
        // device pixels (139 logical at the 2.667 a Retina Mac draws at → 371)
        // comes back 372 wide.
        // Clipping to the request alone would leave that last column and row
        // untouched by everything below, showing whatever the buffer was
        // cleared to — on a surface without an alpha channel, a white hairline
        // down the right edge and along the bottom of every menu, just outside
        // its black border. Take whichever is bigger so the pass owns the whole
        // surface.
        let popup_phys_w =
            ((p.anchor.w as f32 * p.scale).round() as i32).max(p.physical.width as i32);
        let popup_phys_h =
            ((p.anchor.h as f32 * p.scale).round() as i32).max(p.physical.height as i32);
        let popup_id = p.id;
        let screen = self.screen;
        let system_scale = p.os_scale;
        let display_dpi = p.display_dpi;
        let transparent = p.transparent;
        let Some(mut surface_buf) = p.surface.frame() else {
            return;
        };
        let mut painter = Painter::new(
            surface_buf.pixels(),
            p.physical.width as i32,
            p.physical.height as i32,
            p.scale,
            origin_x,
            origin_y,
            FontSet {
                sans: self.font.as_deref(),
                serif: self.serif_font.as_deref(),
                mono: self.mono_font.as_deref(),
            },
        )
        .with_popup(popup_id)
        .with_screen(screen)
        .with_display_dpi(display_dpi);
        painter.set_system_scale(system_scale);
        let theme = self.themes.current();
        painter.set_clip_phys(0, 0, popup_phys_w, popup_phys_h);
        if transparent {
            // The window has a real alpha channel, so everything the panel
            // does not cover — the two corners inside the bend of its L-shaped
            // drop shadow, and the sliver the compositor's own rounding leaves
            // over — is simply see-through, and only the overlay pass has
            // anything to draw. Nothing under the popup is repainted at all,
            // which is both what makes a menu hanging off the window look
            // right and one less full render of the app per frame.
            painter.fill(Color::TRANSPARENT);
            self.root.paint_overlay(&mut painter, theme);
        } else {
            // No alpha to work with: fake it by redrawing the app underneath
            // the panel, which is what the popup would be seeing through to.
            // Only pixels the window itself covers are right — where the popup
            // hangs off the main window there is nothing to redraw, and the
            // fill shows instead.
            painter.fill(theme.background);
            self.root.paint(&mut painter, theme);
        }
        painter.clear_clip();
        surface_buf.present();
    }

    /// Recompute [`Self::screen`]: the usable area of the display the window is
    /// on, expressed in the root widget's logical coordinates — the same space
    /// a [`PopupRequest`] is in, i.e. measured from the window's inner top-left
    /// corner. Widgets that open a top-level window of their own read it back
    /// through [`Painter::screen_area`] to keep that window on screen.
    ///
    /// And [`Self::display_dpi`], the density of that display.
    fn refresh_screen(&mut self) {
        self.screen = self.compute_screen();
        let dpi = self.compute_display_dpi();
        if dpi != self.display_dpi {
            // A window dragged onto a display of another density at the same
            // scale factor has nothing else to repaint for, but anything drawn
            // to its real size has to be drawn again.
            self.display_dpi = dpi;
            self.needs_redraw = true;
        }
    }

    fn compute_display_dpi(&self) -> Option<f32> {
        display_dpi(&self.main_win.as_ref()?.current_monitor()?)
    }

    /// The scale factor the OS itself reports — [`Self::scale`] with the UI
    /// scale taken back out. What a native app on this display would see, and
    /// what [`Painter::system_scale`] hands to widgets.
    fn os_scale(&self) -> f32 {
        self.scale / self.ui_scale.max(0.01)
    }

    /// The scale to draw at on a display whose OS scale factor is `os_scale`,
    /// and the UI scale that implies — what the app or the environment pinned,
    /// else the ladder in [`ui_scale`](crate::ui_scale).
    ///
    /// The drawn scale is the primary of the two, pinned or derived: it is what
    /// the window is really drawn at and has to be exact. The UI scale falls out
    /// of it as the ratio to the platform's own unit, which is all it is ever
    /// used for — carrying a bound or an inset across the two.
    fn scales_for(&self, os_scale: f32) -> (f32, f32) {
        let os = os_scale.max(0.01);
        let scale = self
            .scale_pin
            .unwrap_or_else(|| crate::ui_scale::effective_for(os, self.reference_dpi))
            .max(0.01);
        (scale, scale / os)
    }

    /// `logical` saudade pixels in the platform's own logical unit — the one
    /// every *bound* handed to winit is counted in.
    ///
    /// Scale-factor-independent, so a minimum set in it survives a
    /// [`ScaleFactorChanged`](winit::event::WindowEvent::ScaleFactorChanged)
    /// without being re-set: both units are logical, and only the UI scale
    /// stands between them.
    fn to_platform(&self, logical: Size) -> LogicalSize<f64> {
        let ui = self.ui_scale as f64;
        LogicalSize::new(
            (logical.w as f64 * ui).max(1.0),
            (logical.h as f64 * ui).max(1.0),
        )
    }

    /// `logical` saudade pixels in physical ones, at the current scale.
    fn to_physical(&self, logical: Size) -> PhysicalSize<u32> {
        physical_at(logical, self.scale)
    }

    /// Size `win` to hold `logical` saudade pixels, carrying the configured
    /// minimum over into the platform's unit, and report the size it took.
    ///
    /// The size itself is asked for in physical pixels: this runs while a scale
    /// factor is changing under us, and a physical size means the same thing
    /// whichever of the two winit has adopted by now.
    fn fit_window(&self, win: &Window, logical: Size) -> PhysicalSize<u32> {
        if let Some(min) = self.window_config.min_size {
            win.set_min_inner_size(Some(self.to_platform(min)));
        }
        let want = self.to_physical(logical);
        // `None` means the platform will report the new size in a `Resized`
        // event instead; take the requested size until it does.
        win.request_inner_size(want).unwrap_or(want)
    }

    /// Adopt `os_scale` for the display the window is on now, along with the UI
    /// scale that display calls for, keeping the window's *logical* size where
    /// it was.
    ///
    /// The drawn scale is the half that normally moves: the UI scale between
    /// them is the platform's own ratio — 4/3 on Windows and X11, 3/2 on macOS
    /// — wherever the snap has no work to do, so crossing between a Retina
    /// screen and a 1x one moves the scale from 3 to 1.5 and leaves the ratio
    /// where it was. Only a factor the snap rounds can move it, so both are
    /// checked.
    ///
    /// A no-op when neither half has moved, which is not a redundant check: the
    /// macOS backend reports `ScaleFactorChanged` when a new window settles as
    /// well as when it changes display, and at startup that lands while our own
    /// resize request is still in flight. Re-deriving a logical size from a
    /// [`Self::physical`] that predates the request would preserve the wrong
    /// size and then undo the request — leaving the window at the platform
    /// size, a UI scale too small.
    ///
    /// The new size goes into `writer`, the handle winit hands out with the
    /// event, and *not* through [`Window::request_inner_size`]. On Windows the
    /// event is delivered from inside winit's `WM_DPICHANGED` handler, which
    /// sizes and places the window itself once this returns, keeping the
    /// pointer over the same spot of the title bar mid-drag (and which
    /// `win32_dpi.rs` helps put it on the right display).
    /// `request_inner_size` instead calls `SetWindowPos` right away, anchored
    /// at the top-left corner the window had *before* the change, and before
    /// winit has placed it. Mid-drag that can hand the window straight
    /// back to the display it is leaving, whose `WM_DPICHANGED` winit has to
    /// queue (we are still in the handler for the last one) and replay later,
    /// along with the `Resized` events of the meantime — by then all stale, so
    /// every replay preserved a size from the wrong scale and the window grew
    /// by the ratio between the displays on each round trip, until the surface
    /// was too big to allocate.
    fn adopt_scale(&mut self, os_scale: f32, writer: &mut InnerSizeWriter) {
        let Some(win) = self.main_win.clone() else {
            return;
        };
        let (scale, ui_scale) = self.scales_for(os_scale);
        if scale == self.scale && ui_scale == self.ui_scale {
            return;
        }
        // Whatever the window currently holds, in the unit the layout has been
        // working in — the size to preserve across the change.
        let old = self.scale.max(0.01);
        let logical = Size::new(
            (self.physical.width as f32 / old).round() as i32,
            (self.physical.height as f32 / old).round() as i32,
        );
        let ui_moved = ui_scale != self.ui_scale;
        self.ui_scale = ui_scale;
        self.scale = scale;
        // The minimum is held in the platform's own logical unit, which winit
        // carries across a scale factor change by itself. Only a move in the UI
        // scale between that unit and ours makes it a different bound — and on
        // Windows re-setting it is a `SetWindowPos` of its own, so it is left
        // alone otherwise.
        if ui_moved && let Some(min) = self.window_config.min_size {
            win.set_min_inner_size(Some(self.to_platform(min)));
        }
        if win.is_maximized() || win.fullscreen().is_some() {
            // A maximized or fullscreen window is as big as the display it
            // fills, whatever it held before. Asking for anything else
            // un-maximizes it on Windows, and would leave a fullscreen one
            // sized for the display it left, so it keeps the size the platform
            // (or, for fullscreen on Windows, the runtime) gives it.
            self.physical = win.inner_size();
        } else {
            self.physical = self.to_physical(logical);
            // `Err` means winit has already let go of the size it was going to
            // apply. Nothing to do then: the `Resized` that follows reports
            // whatever the window became, and puts `physical` right.
            let _ = writer.request_inner_size(self.physical);
        }
        if let Some(s) = self.main_surface.as_mut() {
            s.resize(self.physical);
        }
        relayout(&mut self.root, self.physical, self.scale, self.design_size);
        // The screen rect is in logical units, so a new scale rescales it even
        // when the display is the same one.
        self.refresh_screen();
    }

    /// Adopt `os_scale` for the dialog at `idx`, which is on a display of
    /// another density now — dragged there, most often. A dialog is drawn at
    /// the scale of the display it is on, not its parent's, so it is resized to
    /// hold its [`PopupRequest`] rect at that one.
    ///
    /// The size is written even when the drawn scale stays the same (a pinned
    /// one): winit's suggestion keeps the platform's logical size, which is the
    /// wrong size whenever the UI scale moves. It goes into `writer`, not
    /// through [`Window::request_inner_size`], for the reasons
    /// [`Self::adopt_scale`] gives.
    ///
    /// A [`PopupKind::Popup`] is left alone: it is drawn in the pixels of the
    /// window it hangs off.
    fn adopt_dialog_scale(&mut self, idx: usize, os_scale: f32, writer: &mut InnerSizeWriter) {
        let (scale, _) = self.scales_for(os_scale);
        let Some(p) = self.popups.get_mut(idx) else {
            return;
        };
        if p.kind != PopupKind::Dialog {
            return;
        }
        // Before winit gets to place the window itself, as for the main window.
        #[cfg(windows)]
        crate::win32_dpi::follow_dpi_change(&p.win);
        let size = physical_at(p.anchor.into(), scale);
        #[cfg(all(unix, not(target_os = "macos")))]
        pin_dialog_size(&p.win, size);
        // `Err` means winit has already let go of the size it was going to
        // apply; the `Resized` that follows reports what the window became.
        let _ = writer.request_inner_size(size);
        p.scale = scale;
        p.os_scale = os_scale;
        p.physical = size;
        p.surface.resize(size);
        p.needs_redraw = true;
        self.refresh_dialog_dpi(idx);
    }

    /// Re-read the density of the display the dialog at `idx` is on, and
    /// repaint it if that moved — as [`Self::refresh_screen`] does for the main
    /// window. A [`PopupKind::Popup`] keeps its parent's.
    fn refresh_dialog_dpi(&mut self, idx: usize) {
        let Some(p) = self.popups.get_mut(idx) else {
            return;
        };
        if p.kind != PopupKind::Dialog {
            return;
        }
        let dpi = p.win.current_monitor().as_ref().and_then(display_dpi);
        if dpi != p.display_dpi {
            p.display_dpi = dpi;
            p.needs_redraw = true;
        }
    }

    fn compute_screen(&self) -> Option<Rect> {
        let win = self.main_win.as_ref()?;
        let monitor = win.current_monitor()?;
        let inner = win.inner_position().ok()?;
        let origin = monitor.position();
        let size = monitor.size();
        let s = self.scale.max(0.01);
        let logical = |v: i32| (v as f32 / s).round() as i32;
        // The desktop reserves some of the display for its own furniture — the
        // macOS menu bar and Dock. A menu clamped over the Dock would hide its
        // own last row, and with it the arrow saying there is more.
        //
        // Those come back in the *platform's* logical unit (AppKit points),
        // which a UI scale above 1.0 makes smaller than one of ours, so they
        // need converting like any other borrowed measurement.
        let ui = self.ui_scale.max(0.01);
        let (left, top, right, bottom) = desktop_insets(win);
        let (left, top, right, bottom) = (
            (left as f32 / ui).round() as i32,
            (top as f32 / ui).round() as i32,
            (right as f32 / ui).round() as i32,
            (bottom as f32 / ui).round() as i32,
        );
        Some(Rect::new(
            logical(origin.x - inner.x) + left,
            logical(origin.y - inner.y) + top,
            logical(size.width as i32) - left - right,
            logical(size.height as i32) - top - bottom,
        ))
    }

    /// Re-anchor every override-redirect popup to follow the window above
    /// it in the stack (the main window for the outermost popup, the
    /// dialog above for a nested dropdown). Called when the main window —
    /// or a popup window — moves, since override-redirect popups are
    /// unmanaged top-levels that the WM doesn't drag along. Managed
    /// dialogs (`PopupKind::Dialog`) keep their own screen position. On
    /// macOS both are child windows that AppKit has moved already (see
    /// `macos_popup`), so this leaves a popup where it is.
    fn reposition_popup(&mut self) {
        let Some(main_win) = self.main_win.as_ref() else {
            return;
        };
        for idx in 0..self.popups.len() {
            let popup = &self.popups[idx];
            if popup.kind != PopupKind::Popup {
                continue;
            }
            // Outermost popup anchors to the main window; nested popups
            // anchor to the popup directly above them, in its pixels.
            let (parent_inner, parent_origin, parent_scale) = if idx == 0 {
                (main_win.inner_position(), Rect::new(0, 0, 0, 0), self.scale)
            } else {
                let parent = &self.popups[idx - 1];
                (parent.win.inner_position(), parent.anchor, parent.scale)
            };
            let Ok(inner) = parent_inner else { continue };
            let dx = (popup.anchor.x - parent_origin.x) as f32;
            let dy = (popup.anchor.y - parent_origin.y) as f32;
            let px = inner.x + (dx * parent_scale).round() as i32;
            let py = inner.y + (dy * parent_scale).round() as i32;
            popup.win.set_outer_position(PhysicalPosition::new(px, py));
        }
    }

    /// Re-point the popup at `idx` at a new anchor rect, reusing its window
    /// rather than tearing it down and opening another one — see the caller in
    /// [`Self::sync_popup`]. Returns whether the move went through; on failure
    /// the popup is left untouched for the caller to rebuild as before.
    ///
    /// The geometry is [`Self::reposition_popup`]'s, plus a resize: a different
    /// menu is a different size.
    fn move_popup(&mut self, idx: usize, rect: Rect) -> bool {
        // Outermost popup anchors to the main window; a nested one to the popup
        // directly above it.
        let parent_inner = if idx == 0 {
            let Some(main_win) = self.main_win.as_ref() else {
                return false;
            };
            main_win.inner_position()
        } else {
            self.popups[idx - 1].win.inner_position()
        };
        let Ok(inner) = parent_inner else {
            return false;
        };
        let (parent_origin, parent_scale) = if idx == 0 {
            (Rect::new(0, 0, 0, 0), self.scale)
        } else {
            let parent = &self.popups[idx - 1];
            (parent.anchor, parent.scale)
        };

        let dx = (rect.x - parent_origin.x) as f32;
        let dy = (rect.y - parent_origin.y) as f32;
        let px = inner.x + (dx * parent_scale).round() as i32;
        let py = inner.y + (dy * parent_scale).round() as i32;

        let p = &mut self.popups[idx];
        let size = physical_at(rect.into(), p.scale);
        p.win.set_outer_position(PhysicalPosition::new(px, py));
        // `None` means the platform will report the new size later, in a
        // `Resized` event — take the requested size for now, as opening a popup
        // does, so this frame is painted at the right size.
        let actual = p.win.request_inner_size(size).unwrap_or(size);
        p.physical = actual;
        p.surface.resize(actual);
        p.anchor = rect;
        // The cached pointer position pointed at a row of the menu we just
        // replaced, so it now means nothing. The platform sends a fresh motion
        // event if the pointer really is inside the panel at its new place.
        p.cursor = None;
        p.needs_redraw = true;
        true
    }

    /// Close the popup windows from `keep` up, topmost first: on Windows each
    /// one is owned by the window beneath it, and destroying an owner takes the
    /// windows it owns down with it, behind winit's back.
    fn close_popups_from(&mut self, keep: usize) {
        while self.popups.len() > keep {
            // Windows: the window beneath a dialog is enabled again before the
            // dialog goes, to take the activation back — see `win32_popup`.
            #[cfg(windows)]
            if let Some(p) = self.popups.last()
                && p.kind == PopupKind::Dialog
            {
                crate::win32_popup::enable_owner(&p.win);
            }
            self.popups.pop();
        }
    }

    fn sync_popup(&mut self, event_loop: &ActiveEventLoop) {
        let mut requests = Vec::new();
        self.root.collect_popups(&mut requests);

        // Keep the longest prefix of existing popup windows that still matches
        // the requested stack (same popup, anchor and kind). The first
        // mismatch — and everything above it — is torn down and rebuilt, so
        // opening a nested dropdown adds a window without disturbing the
        // dialog beneath it.
        let mut keep = self
            .popups
            .iter()
            .zip(requests.iter())
            .take_while(|(p, req)| p.id == req.id && p.anchor == req.rect && p.kind == req.kind)
            .count();

        // A menu walking along the bar — the cursor keys, or the pointer
        // dragged across the labels with the button held — asks for the same
        // kind of popup at a new anchor. Rebuilding the window for that would
        // destroy the one holding the keyboard, and the main window taking the
        // focus back mid-swap is indistinguishable from the user clicking
        // outside: the menu would fold itself away on the first step. Slide the
        // window we already have instead, which is what the swap looks like
        // anyway. Only the topmost popup qualifies, so nothing nested is left
        // anchored to a window that moved out from under it.
        if keep + 1 == self.popups.len()
            && keep < requests.len()
            && self.popups[keep].kind == PopupKind::Popup
            && requests[keep].kind == PopupKind::Popup
            && self.popups[keep].id == requests[keep].id
            && self.move_popup(keep, requests[keep].rect)
        {
            keep += 1;
        }

        self.close_popups_from(keep);
        for req in requests.into_iter().skip(keep) {
            // Nested popups anchor against the popup *above* them in the
            // stack (e.g. a dropdown opened inside a dialog tracks the
            // dialog's actual screen position, not the main window's —
            // otherwise the WM moving the dialog leaves the dropdown
            // floating over the parent window). The outermost popup keeps
            // anchoring to the main window.
            let parent = self.popups.last();
            match self.open_popup(req, parent, event_loop) {
                Some(p) => self.popups.push(p),
                // If a popup can't be created, stop — a child popup must not
                // outlive a missing parent.
                None => break,
            }
        }
    }

    fn open_popup(
        &self,
        request: PopupRequest,
        parent: Option<&PopupWindow>,
        event_loop: &ActiveEventLoop,
    ) -> Option<PopupWindow> {
        let main_win = self.main_win.as_ref()?;
        let context = self.context.as_ref()?;

        // A popup is drawn at the scale of the window it hangs off — the dialog
        // beneath it, or the main window — since it is placed in that window's
        // pixels. A dialog starts out at it too, until it is known where the
        // platform has put it.
        let (parent_scale, parent_os_scale, parent_dpi) = match parent {
            Some(p) => (p.scale, p.os_scale, p.display_dpi),
            None => (self.scale, self.os_scale(), self.display_dpi),
        };
        let rect = request.rect;
        let size = physical_at(rect.into(), parent_scale);
        // X11: the window a dialog belongs to — the dialog beneath it, or the
        // main window — as on Windows and macOS.
        #[cfg(all(unix, not(target_os = "macos")))]
        let owner = parent
            .filter(|p| p.kind == PopupKind::Dialog)
            .map_or(main_win.as_ref(), |p| p.win.as_ref());

        let mut attrs = WindowAttributes::default()
            .with_resizable(false)
            .with_inner_size(size)
            .with_visible(false)
            .with_theme(self.window_theme());

        match request.kind {
            PopupKind::Popup => {
                attrs = attrs
                    .with_title("saudade popup")
                    .with_decorations(false)
                    .with_transparent(true)
                    .with_window_level(WindowLevel::AlwaysOnTop);

                // macOS: no system drop shadow. A menu panel draws its own
                // sharp L-shape shadow, and the compositor's soft halo around
                // the window reads as a second, blurry frame outside the
                // popup's black border.
                #[cfg(target_os = "macos")]
                {
                    attrs = attrs.with_has_shadow(false)
                }

                // X11: take the WM completely out of the loop.
                // override-redirect makes this an unmanaged window — it
                // sits at the exact screen position requested, at the
                // exact requested size, and may extend past the main
                // window's bounds. The DropdownMenu type hint helps WMs
                // route it (e.g., place above the main window in
                // stacking order). These attributes are silently ignored
                // on other backends.
                #[cfg(all(unix, not(target_os = "macos")))]
                {
                    attrs = attrs
                        .with_override_redirect(true)
                        .with_x11_window_type(vec![XWindowType::DropdownMenu]);
                }

                // Windows: owned by the window it drops from, which keeps the
                // keyboard — see `win32_popup`.
                #[cfg(windows)]
                {
                    let owner = parent.map_or(main_win.as_ref(), |p| p.win.as_ref());
                    attrs = crate::win32_popup::attributes(attrs, owner);
                }

                // Absolute screen position = anchor window inner position
                // + popup offset, where the anchor is the parent popup
                // (for a nested popup) or the main window otherwise.
                // Popup rects are in *root* coords as they would be if the
                // parent were at its own anchor — translate by the parent
                // anchor's origin so the offset is parent-local. On X11
                // with override-redirect this is honored exactly. On
                // Wayland (no popup support yet) winit creates a top-level
                // window and the compositor places it on its own — the
                // position request is ignored.
                let anchor_inner = parent
                    .map(|p| p.win.inner_position())
                    .unwrap_or_else(|| main_win.inner_position());
                let parent_origin = parent.map(|p| p.anchor).unwrap_or(Rect::new(0, 0, 0, 0));
                if let Ok(inner) = anchor_inner {
                    let dx = (rect.x - parent_origin.x) as f32;
                    let dy = (rect.y - parent_origin.y) as f32;
                    let px = inner.x + (dx * parent_scale).round() as i32;
                    let py = inner.y + (dy * parent_scale).round() as i32;
                    attrs = attrs.with_position(PhysicalPosition::new(px, py));
                }
            }
            PopupKind::Dialog => {
                // A real managed top-level dialog: server-side
                // decorations (title bar + close button only), fixed
                // size (already set via `with_resizable(false)`), no
                // minimize / maximize controls, centered over the window
                // it belongs to. The Dialog window-type hint keeps it
                // visually grouped with the main window. The dialog's
                // caption rides along on the PopupRequest so it ends up as
                // the OS window title.
                attrs = attrs
                    .with_title(request.title.as_deref().unwrap_or("Dialog"))
                    .with_decorations(true)
                    .with_enabled_buttons(WindowButtons::CLOSE);

                // Pin min == max so the WM advertises a fixed size — see
                // `pin_dialog_size` — and create it where it goes rather
                // than wherever the WM would put a new window: see `x11`.
                #[cfg(all(unix, not(target_os = "macos")))]
                {
                    attrs = attrs
                        .with_x11_window_type(vec![XWindowType::Dialog])
                        .with_min_inner_size(size)
                        .with_max_inner_size(size);
                    if let Some(at) = crate::x11::centered_over(owner, size) {
                        attrs = attrs.with_position(at);
                    }
                }

                // Windows: owned by the window it belongs to — the dialog
                // beneath it, or the main window — as a native dialog is. See
                // `win32_popup`.
                #[cfg(windows)]
                {
                    let owner = parent
                        .filter(|p| p.kind == PopupKind::Dialog)
                        .map_or(main_win.as_ref(), |p| p.win.as_ref());
                    attrs = crate::win32_popup::owned_by(attrs, owner);
                }
            }
        }

        let win = event_loop.create_window(attrs).ok()?;
        // A dialog is a decorated top-level of its own, so it carries its own
        // title-bar / taskbar icon — and would otherwise show the platform
        // default beside a main window showing the app's.
        if let Some(image) = self.window_config.icon.as_ref()
            && request.kind == PopupKind::Dialog
        {
            crate::icon::set_window_icon(&win, image);
        }
        #[cfg(windows)]
        match request.kind {
            // A dialog can be dragged to another display, like the main window,
            // and has a title bar of its own to click a dropdown away with.
            PopupKind::Dialog => {
                crate::win32_dpi::watch_dpi_changes(&win);
                crate::win32_popup::dismiss_popups_on_frame_click(&win);
                // Before its scale is read below: this can take it to another
                // display.
                crate::win32_popup::center_on_owner(&win);
            }
            PopupKind::Popup => crate::win32_popup::never_activate(&win),
        }
        // X11: transient for the window it belongs to, in a frame that only
        // moves and closes it — see `x11`.
        #[cfg(all(unix, not(target_os = "macos")))]
        if request.kind == PopupKind::Dialog {
            crate::x11::make_dialog(&win, owner);
        }
        // macOS: a child window of the window it belongs to — see
        // `macos_popup`. That is the one a popup drops from, and for a dialog
        // the dialog beneath it or the main window, as on Windows.
        #[cfg(target_os = "macos")]
        let owner = match request.kind {
            PopupKind::Popup => parent.map_or(main_win.as_ref(), |p| p.win.as_ref()),
            PopupKind::Dialog => parent
                .filter(|p| p.kind == PopupKind::Dialog)
                .map_or(main_win.as_ref(), |p| p.win.as_ref()),
        };
        // Over that window rather than wherever winit centers it, and before
        // its scale is read below: this can take it to another display.
        #[cfg(target_os = "macos")]
        if request.kind == PopupKind::Dialog {
            crate::macos_popup::center_over(&win, owner);
        }
        // The platform placed the dialog, and may have put it on a display of
        // another density than its parent's: draw it at that display's scale,
        // as the main window would be there. Still hidden, so the resize this
        // takes is never seen.
        let (scale, os_scale, display_dpi) = match request.kind {
            PopupKind::Popup => (parent_scale, parent_os_scale, parent_dpi),
            PopupKind::Dialog => {
                let os_scale = win.scale_factor() as f32;
                let dpi = win.current_monitor().as_ref().and_then(display_dpi);
                (self.scales_for(os_scale).0, os_scale, dpi)
            }
        };
        let mut requested = None;
        let size = physical_at(rect.into(), scale);
        // Windows: the window is created on the primary display and only then
        // moved where it belongs — to its anchor by winit, or over its owner
        // above, for a dialog. On a display of another density winit has
        // given it a size of its own for that one, in the platform's logical
        // unit, which a popup drawn at its parent's scale overflows.
        let resized_by_winit = cfg!(windows) && win.inner_size() != size;
        if scale != parent_scale || resized_by_winit {
            #[cfg(all(unix, not(target_os = "macos")))]
            pin_dialog_size(&win, size);
            // `None` means the platform will report the new size later, in a
            // `Resized` event — take the requested size until it does.
            requested = Some(win.request_inner_size(size).unwrap_or(size));
        }
        // Centered again at the size it has now, frame included.
        if request.kind == PopupKind::Dialog {
            #[cfg(windows)]
            crate::win32_popup::center_on_owner(&win);
            #[cfg(target_os = "macos")]
            crate::macos_popup::center_over(&win, owner);
            #[cfg(all(unix, not(target_os = "macos")))]
            if requested.is_some()
                && let Some(at) = crate::x11::centered_over(owner, size)
            {
                win.set_outer_position(at);
            }
        }
        // Before the first `set_visible` below, while the window is still
        // off-screen: the behavior applies to the animation that showing it
        // would otherwise play.
        #[cfg(target_os = "macos")]
        if request.kind == PopupKind::Popup {
            suppress_show_animation(&win);
        }
        let win = Rc::new(win);
        let id = win.id();
        let actual = requested.unwrap_or_else(|| win.inner_size());
        // A menu panel never fills its window: the L-shaped drop shadow leaves
        // the two corners inside its bend uncovered, and the compositor may
        // round the window up a pixel past the footprint we asked for. Ask for
        // a straight-alpha surface so those pixels can be genuinely
        // transparent. macOS gives us one through a Core Animation layer of
        // our own (see `macos_layer`), Windows through a layered window (see
        // `win32_layered`); X11 says no, and falls back to repainting the app
        // underneath the panel, which is right for as long as the popup stays
        // over the window. A dialog is a real, opaque window and wants none
        // of this.
        let want = if request.kind == PopupKind::Popup {
            Alpha::Straight
        } else {
            Alpha::Opaque
        };
        let surface = Surface::new(context, win.clone(), actual, want)?;
        let transparent = surface.honors_alpha();
        // macOS: made a child window of its owner, which shows it — a popup as
        // a window that won't take the keyboard, which `set_visible` would
        // otherwise hand it.
        #[cfg(target_os = "macos")]
        match request.kind {
            PopupKind::Popup => crate::macos_popup::attach_popup(&win, owner),
            PopupKind::Dialog => crate::macos_popup::attach_dialog(&win, owner),
        }
        win.set_visible(true);
        // Windows: now that the dialog holds the activation, the window beneath
        // it is disabled for as long as it is open, as a native modal dialog's
        // owner is — see `win32_popup`.
        #[cfg(windows)]
        if request.kind == PopupKind::Dialog {
            crate::win32_popup::disable_owner(&win);
        }

        Some(PopupWindow {
            win,
            win_id: id,
            surface,
            anchor: rect,
            kind: request.kind,
            id: request.id,
            transparent,
            physical: actual,
            scale,
            os_scale,
            display_dpi,
            cursor: None,
            last_pointer: None,
            cursor_icon: Cursor::Default,
            was_focused: false,
            focused: false,
            needs_redraw: true,
        })
    }
}

/// A separate top-level / popup window dedicated to drawing a widget's
/// popup. Lives only while the requesting widget keeps reporting a
/// `PopupRequest`.
struct PopupWindow {
    win: Rc<Window>,
    win_id: WindowId,
    surface: Surface,
    anchor: Rect,
    kind: PopupKind,
    /// Which popup the window is for: what keeps it open from one event to
    /// the next, and what its painter tells the widgets — see [`PopupId`].
    id: PopupId,
    /// Whether this window's surface carries a real alpha channel, so the
    /// parts of it the panel does not cover can be transparent rather than
    /// painted over with a redraw of whatever is behind the window.
    transparent: bool,
    physical: PhysicalSize<u32>,
    /// Logical→physical scale this window is drawn at — see the same field on
    /// [`AppHandler`]. A [`PopupKind::Popup`] takes it from the window it hangs
    /// off; a [`PopupKind::Dialog`] from the display it is on, which need not
    /// be its parent's.
    scale: f32,
    /// The scale factor the OS reports for this window's display, behind
    /// [`Self::scale`] — what [`Painter::system_scale`] hands to widgets.
    os_scale: f32,
    /// The density of this window's display — [`Painter::display_dpi`].
    /// Follows [`Self::scale`]: a popup's is its parent's.
    display_dpi: Option<f32>,
    cursor: Option<Point>,
    /// The pointer position winit last reported for this window — see the same
    /// field on [`AppHandler`].
    last_pointer: Option<PhysicalPosition<f64>>,
    /// Pointer shape currently applied to this popup window — see the same
    /// field on [`AppHandler`].
    cursor_icon: Cursor,
    /// Whether this window has ever held the keyboard. winit reports a fresh
    /// popup as unfocused before focusing it, and that first loss must not be
    /// read as the user clicking away — see the `Focused` arm in
    /// [`AppHandler::handle_popup_event`].
    was_focused: bool,
    /// Whether it has the keyboard, by its last `Focused` event.
    focused: bool,
    needs_redraw: bool,
}

/// The logical-pixel margins the desktop keeps for itself along each edge of
/// the display a window is on — `(left, top, right, bottom)`. A window may be
/// dragged over them, but nothing the app *places* should land there.
///
/// macOS reports them (the menu bar, and the Dock along whichever edge it
/// lives on) as the difference between an `NSScreen`'s full frame and its
/// visible frame. X11 has `_NET_WORKAREA` and Windows `SPI_GETWORKAREA`, but
/// winit surfaces neither, so those return zeroes and a popup near the bottom
/// of the screen may sit under a panel or the taskbar.
#[cfg(target_os = "macos")]
fn desktop_insets(win: &Window) -> (i32, i32, i32, i32) {
    let Some(screen) = ns_window(win).and_then(|window| window.screen()) else {
        return (0, 0, 0, 0);
    };
    let full = screen.frame();
    let visible = screen.visibleFrame();
    // `NSRect`s are in points — logical pixels — with y growing upwards, so the
    // *top* inset is the gap above the visible frame's far edge. Both frames
    // describe the same screen, so the differences are the four margins.
    let round = |v: f64| v.round().max(0.0) as i32;
    (
        round(visible.origin.x - full.origin.x),
        round((full.origin.y + full.size.height) - (visible.origin.y + visible.size.height)),
        round((full.origin.x + full.size.width) - (visible.origin.x + visible.size.width)),
        round(visible.origin.y - full.origin.y),
    )
}

#[cfg(not(target_os = "macos"))]
fn desktop_insets(_win: &Window) -> (i32, i32, i32, i32) {
    (0, 0, 0, 0)
}

/// How many device pixels `monitor` fits to the inch, going by the physical
/// size it reports for itself — [`Painter::display_dpi`].
///
/// macOS has the size in millimetres from the display's EDID, zero where there
/// is none. winit's pixel size is the framebuffer's, points times
/// `backingScaleFactor`, which is what a device pixel is on a Mac whatever the
/// panel underneath runs at.
#[cfg(target_os = "macos")]
fn display_dpi(monitor: &MonitorHandle) -> Option<f32> {
    use winit::platform::macos::MonitorHandleExtMacOS;
    let mm = objc2_core_graphics::CGDisplayScreenSize(monitor.native_id()).width;
    let px = monitor.size().width;
    (mm > 0.0 && px > 0).then(|| (px as f64 * 25.4 / mm) as f32)
}

/// Windows works the same figure out from the EDID itself: the raw DPI, which
/// unlike the effective one has no scaling setting in it.
#[cfg(windows)]
fn display_dpi(monitor: &MonitorHandle) -> Option<f32> {
    use windows_sys::Win32::Graphics::Gdi::HMONITOR;
    use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_RAW_DPI};
    use winit::platform::windows::MonitorHandleExtWindows;
    let (mut x, mut y) = (0, 0);
    // SAFETY: the handle is one winit has just looked up for a live window, and
    // both out-pointers are locals. A display that reports no size, or one
    // mirrored onto another, fails rather than answering.
    let hr =
        unsafe { GetDpiForMonitor(monitor.hmonitor() as HMONITOR, MDT_RAW_DPI, &mut x, &mut y) };
    (hr == 0 && x > 0).then_some(x as f32)
}

/// X11 has the sizes in RandR, which winit reads a scale factor off and keeps
/// to itself — see `x11::display_dpi`.
#[cfg(all(unix, not(target_os = "macos")))]
fn display_dpi(monitor: &MonitorHandle) -> Option<f32> {
    crate::x11::display_dpi(monitor)
}

#[cfg(not(any(unix, windows)))]
fn display_dpi(_monitor: &MonitorHandle) -> Option<f32> {
    None
}

/// The `NSWindow` behind a winit window, or `None` if its view can't be
/// reached.
#[cfg(target_os = "macos")]
pub(crate) fn ns_window(win: &Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    use objc2_app_kit::NSView;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let RawWindowHandle::AppKit(handle) = win.window_handle().ok()?.as_raw() else {
        return None;
    };
    // SAFETY: winit owns this `NSView` for as long as the window lives, which
    // is past the end of this borrow — `win` is still holding it.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    view.window()
}

/// Take a macOS popup window out of the system's window choreography: a menu
/// must be on screen the instant it is asked for, not faded in over a few
/// frames. winit has no API for `NSWindow.animationBehavior`, so it is set on
/// the window itself — before it is first shown, since that is the appearance
/// being suppressed. A window whose view we can't reach is left alone.
#[cfg(target_os = "macos")]
fn suppress_show_animation(win: &Window) {
    if let Some(window) = ns_window(win) {
        window.setAnimationBehavior(objc2_app_kit::NSWindowAnimationBehavior::None);
    }
}

/// Where `win`'s top-left corner sits on the desktop, in the platform's logical
/// coordinates (see [`EventCtx::window_position`]). `None` where the platform
/// won't say.
fn logical_position(win: &Window) -> Option<Point> {
    let pos = win.outer_position().ok()?;
    let logical: LogicalPosition<f64> = pos.to_logical(win.scale_factor());
    Some(Point::new(
        logical.x.round() as i32,
        logical.y.round() as i32,
    ))
}

/// Have the input method behind a macOS window drop whatever it is composing.
/// winit forgets the composition it shows when the input method is turned
/// off, but the system's text input context for the view keeps it, and would
/// carry on with it — a dead key's accent, a half-typed Japanese word — once
/// the input method is turned on again.
#[cfg(target_os = "macos")]
fn discard_composition(win: &Window) {
    use objc2_app_kit::NSView;
    use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

    let Ok(handle) = win.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    // SAFETY: winit owns this `NSView` for as long as the window lives, which
    // is past the end of this borrow — `win` is still holding it.
    let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
    if let Some(context) = view.inputContext() {
        context.discardMarkedText();
    }
}

/// What winit's theme stands for in saudade's terms.
fn appearance_of(theme: winit::window::Theme) -> Appearance {
    match theme {
        winit::window::Theme::Light => Appearance::Light,
        winit::window::Theme::Dark => Appearance::Dark,
    }
}

fn popup_position_to_widget(pos: PhysicalPosition<f64>, popup: &PopupWindow) -> Point {
    let s = popup.scale.max(0.01) as f64;
    let lx = pos.x / s;
    let ly = pos.y / s;
    Point::new((lx as i32) + popup.anchor.x, (ly as i32) + popup.anchor.y)
}

/// The key to report for `KeyDown` / `KeyUp` — the layout-resolved key with
/// *modifiers* stripped (Shift, Ctrl, and, crucially on macOS, Alt/Option).
///
/// We deliberately do not use `key.logical_key` here: on macOS winit folds the
/// Option modifier into the character, so `Option+F` arrives as `'ƒ'` and
/// `Option+O` as `'ø'`, which never match an ASCII menu mnemonic — only dead
/// keys like `Option+E` happen to fall back to their base letter. winit's
/// `key_without_modifiers()` resolves the key through the *active* keyboard
/// layout (so German QWERTZ still reports `z`/`y` correctly) while discarding
/// the modifier-composition, which is exactly what mnemonics and hotkeys want.
///
/// Text insertion is unaffected: that path uses `key.text` via the `Char`
/// event, which still carries the composed character. The trait is only
/// available on the desktop backends, so non-desktop targets fall back to
/// `logical_key` (their previous behaviour).
#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "redox",
))]
fn map_base_key(key: &winit::event::KeyEvent) -> Option<Key> {
    use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
    map_key(&key.key_without_modifiers())
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    target_os = "freebsd",
    target_os = "dragonfly",
    target_os = "netbsd",
    target_os = "openbsd",
    target_os = "redox",
)))]
fn map_base_key(key: &winit::event::KeyEvent) -> Option<Key> {
    map_key(&key.logical_key)
}

fn map_key(key: &WKey) -> Option<Key> {
    match key {
        WKey::Named(named) => map_named(*named).map(Key::Named),
        WKey::Character(s) => s.chars().next().map(Key::Char),
        _ => None,
    }
}

fn map_named(named: WNamedKey) -> Option<NamedKey> {
    Some(match named {
        WNamedKey::Enter => NamedKey::Enter,
        WNamedKey::Backspace => NamedKey::Backspace,
        WNamedKey::Delete => NamedKey::Delete,
        WNamedKey::Tab => NamedKey::Tab,
        WNamedKey::Escape => NamedKey::Escape,
        WNamedKey::Space => NamedKey::Space,
        WNamedKey::ArrowLeft => NamedKey::Left,
        WNamedKey::ArrowRight => NamedKey::Right,
        WNamedKey::ArrowUp => NamedKey::Up,
        WNamedKey::ArrowDown => NamedKey::Down,
        WNamedKey::Home => NamedKey::Home,
        WNamedKey::End => NamedKey::End,
        WNamedKey::PageUp => NamedKey::PageUp,
        WNamedKey::PageDown => NamedKey::PageDown,
        WNamedKey::F1 => NamedKey::F1,
        WNamedKey::F2 => NamedKey::F2,
        WNamedKey::F3 => NamedKey::F3,
        WNamedKey::F4 => NamedKey::F4,
        WNamedKey::F5 => NamedKey::F5,
        WNamedKey::F6 => NamedKey::F6,
        WNamedKey::F7 => NamedKey::F7,
        WNamedKey::F8 => NamedKey::F8,
        WNamedKey::F9 => NamedKey::F9,
        WNamedKey::F10 => NamedKey::F10,
        WNamedKey::F11 => NamedKey::F11,
        WNamedKey::F12 => NamedKey::F12,
        WNamedKey::F13 => NamedKey::F13,
        WNamedKey::F14 => NamedKey::F14,
        WNamedKey::F15 => NamedKey::F15,
        WNamedKey::F16 => NamedKey::F16,
        WNamedKey::F17 => NamedKey::F17,
        WNamedKey::F18 => NamedKey::F18,
        WNamedKey::F19 => NamedKey::F19,
        WNamedKey::F20 => NamedKey::F20,
        WNamedKey::F21 => NamedKey::F21,
        WNamedKey::F22 => NamedKey::F22,
        WNamedKey::F23 => NamedKey::F23,
        WNamedKey::F24 => NamedKey::F24,
        WNamedKey::ContextMenu => NamedKey::ContextMenu,
        _ => return None,
    })
}

fn map_button(button: WinitMouseButton) -> Option<MouseButton> {
    match button {
        WinitMouseButton::Left => Some(MouseButton::Left),
        WinitMouseButton::Right => Some(MouseButton::Right),
        WinitMouseButton::Middle => Some(MouseButton::Middle),
        _ => None,
    }
}

/// Map a saudade [`Cursor`] onto winit's [`CursorIcon`]. Both vocabularies are
/// CSS-derived, so every saudade variant has a direct winit equivalent (the one
/// rename is [`Cursor::Hand`] → [`CursorIcon::Pointer`]).
fn winit_cursor(cursor: Cursor) -> CursorIcon {
    match cursor {
        Cursor::Default => CursorIcon::Default,
        Cursor::Hand => CursorIcon::Pointer,
        Cursor::Text => CursorIcon::Text,
        Cursor::VerticalText => CursorIcon::VerticalText,
        Cursor::Crosshair => CursorIcon::Crosshair,
        Cursor::Move => CursorIcon::Move,
        Cursor::Grab => CursorIcon::Grab,
        Cursor::Grabbing => CursorIcon::Grabbing,
        Cursor::NotAllowed => CursorIcon::NotAllowed,
        Cursor::NoDrop => CursorIcon::NoDrop,
        Cursor::Copy => CursorIcon::Copy,
        Cursor::Alias => CursorIcon::Alias,
        Cursor::ContextMenu => CursorIcon::ContextMenu,
        Cursor::Help => CursorIcon::Help,
        Cursor::Progress => CursorIcon::Progress,
        Cursor::Wait => CursorIcon::Wait,
        Cursor::Cell => CursorIcon::Cell,
        Cursor::ZoomIn => CursorIcon::ZoomIn,
        Cursor::ZoomOut => CursorIcon::ZoomOut,
        Cursor::AllScroll => CursorIcon::AllScroll,
        Cursor::ColResize => CursorIcon::ColResize,
        Cursor::RowResize => CursorIcon::RowResize,
        Cursor::EwResize => CursorIcon::EwResize,
        Cursor::NsResize => CursorIcon::NsResize,
        Cursor::NeswResize => CursorIcon::NeswResize,
        Cursor::NwseResize => CursorIcon::NwseResize,
    }
}

/// Apply the pointer shape a [`PointerMove`](Event::PointerMove) dispatch asked
/// for to `win`, tracking the last shape in `current` so an unchanged hover
/// doesn't re-issue the request (winit's cursor is a sticky window attribute).
/// `requested` is `None` when no widget under the pointer asked for one, which
/// resolves to the arrow.
fn reconcile_cursor(win: &Window, current: &mut Cursor, requested: Option<Cursor>) {
    let want = requested.unwrap_or(Cursor::Default);
    if *current != want {
        *current = want;
        win.set_cursor(winit_cursor(want));
    }
}

/// Translate a winit scroll delta into saudade's `(delta_x, delta_y)` in
/// document lines, positive toward the content's end. winit reports positive
/// values as scrolling *up/left* (revealing earlier content), the opposite of
/// our convention, so we negate. Discrete wheel notches scale by
/// [`WHEEL_LINES_PER_DETENT`]; trackpad pixel deltas (physical pixels) are taken
/// back to logical pixels by `scale` and divided into lines.
fn scroll_delta_lines(delta: MouseScrollDelta, scale: f32) -> (f32, f32) {
    match delta {
        MouseScrollDelta::LineDelta(x, y) => {
            (-x * WHEEL_LINES_PER_DETENT, -y * WHEEL_LINES_PER_DETENT)
        }
        MouseScrollDelta::PixelDelta(p) => {
            let per_line = scale.max(0.01) * SCROLL_PIXELS_PER_LINE;
            (-(p.x as f32) / per_line, -(p.y as f32) / per_line)
        }
    }
}

/// `logical` saudade pixels in physical ones, at `scale`.
fn physical_at(logical: Size, scale: f32) -> PhysicalSize<u32> {
    PhysicalSize::new(
        ((logical.w as f32) * scale).round().max(1.0) as u32,
        ((logical.h as f32) * scale).round().max(1.0) as u32,
    )
}

/// X11: pin a dialog's minimum and maximum size to `size`, so the WM advertises
/// a fixed size. `with_resizable(false)` alone is unreliable on many X11 WMs;
/// equal min/max inner-size hints (`WM_NORMAL_HINTS`) are honored far more
/// consistently — mirroring the Wayland backend's `set_min/max_size`.
///
/// Elsewhere `with_resizable(false)` already does it, and on Windows a pinned
/// size would get in the way: winit applies a new bound by resizing the window
/// on the spot, which in the middle of a drag onto a display of another density
/// is at the position the window is leaving.
#[cfg(all(unix, not(target_os = "macos")))]
fn pin_dialog_size(win: &Window, size: PhysicalSize<u32>) {
    win.set_min_inner_size(Some(size));
    win.set_max_inner_size(Some(size));
}

fn origin(logical: Size, scale: f32, physical: PhysicalSize<u32>) -> (i32, i32) {
    let content_w = (logical.w as f32 * scale).round() as i32;
    let content_h = (logical.h as f32 * scale).round() as i32;
    let ox = ((physical.width as i32 - content_w) / 2).max(0);
    let oy = ((physical.height as i32 - content_h) / 2).max(0);
    (ox, oy)
}

fn relayout(
    root: &mut Box<dyn Widget>,
    physical: PhysicalSize<u32>,
    scale: f32,
    _design_size: Size,
) {
    let s = scale.max(0.01);
    let logical_w = (physical.width as f32 / s).round() as i32;
    let logical_h = (physical.height as f32 / s).round() as i32;
    root.layout(Rect::new(0, 0, logical_w.max(1), logical_h.max(1)));
}

/// A rect in the widget tree's logical pixels, in the physical pixels of a
/// window whose content is drawn at `scale` from `(origin_x, origin_y)` — the
/// inverse of [`physical_to_logical`], for telling the platform where
/// something is.
fn physical_rect(rect: Rect, scale: f32, origin_x: i32, origin_y: i32) -> Rect {
    let at = |v: i32| (v as f32 * scale).round() as i32;
    Rect::new(
        origin_x + at(rect.x),
        origin_y + at(rect.y),
        at(rect.w),
        at(rect.h),
    )
}

fn physical_to_logical(
    pos: PhysicalPosition<f64>,
    scale: f32,
    origin_x: i32,
    origin_y: i32,
) -> Point {
    let s = scale.max(0.01) as f64;
    let x = ((pos.x - origin_x as f64) / s).floor() as i32;
    let y = ((pos.y - origin_y as f64) / s).floor() as i32;
    Point::new(x, y)
}

impl From<Rect> for Size {
    fn from(r: Rect) -> Size {
        Size::new(r.w, r.h)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release() -> Event {
        Event::PointerUp {
            pos: Point::new(1, 2),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
        }
    }

    #[test]
    fn a_release_right_after_its_press_waits_for_the_press_to_show() {
        let (mut q, t) = (QuickRelease::default(), Instant::now());
        let ms = Duration::from_millis;
        q.press(t);
        assert!(q.release(release(), t + ms(3)).is_none(), "held back");
        assert_eq!(q.due(), Some(t + MIN_PRESS));
        assert!(q.take_due(t + ms(30)).is_none(), "not yet");
        assert!(q.take_due(t + MIN_PRESS).is_some(), "now it is due");
        assert!(q.due().is_none() && q.take().is_none(), "and gone");
    }

    #[test]
    fn a_release_after_a_press_that_showed_goes_ahead() {
        let (mut q, t) = (QuickRelease::default(), Instant::now());
        q.press(t);
        assert!(q.release(release(), t + MIN_PRESS).is_some());
        assert!(q.due().is_none());
        // So does one with no press before it, as after a press elsewhere.
        assert!(q.release(release(), t).is_some());
    }

    #[test]
    fn a_held_release_gives_way_to_the_next_event() {
        let (mut q, t) = (QuickRelease::default(), Instant::now());
        q.press(t);
        assert!(q.release(release(), t).is_none());
        // The caller takes it out ahead of whatever arrived, due or not.
        assert!(q.take().is_some());
        assert!(q.take_due(t + MIN_PRESS).is_none());
    }

    const O: Option<Key> = Some(Key::Char('o'));
    const F: Option<Key> = Some(Key::Char('f'));

    #[test]
    fn nothing_is_swallowed_by_default() {
        let s = KeySwallow::default();
        assert!(!s.drops_press(O));
        assert!(!s.drops_press(None));
    }

    #[test]
    fn a_swallowed_press_drops_text_autorepeat_and_release() {
        let mut s = KeySwallow::default();
        // A handler fired on the press of 'o' and asked to swallow it.
        s.begin(O);
        // Its trailing text and any autorepeat of the same key are dropped …
        assert!(
            s.drops_press(O),
            "autorepeat of the swallowed key is dropped"
        );
        // … and so is the release, which then re-arms the key.
        assert!(s.ends_on_release(O));
        assert!(!s.drops_press(O), "after release the key is live again");
        assert!(!s.ends_on_release(O));
    }

    #[test]
    fn other_keys_pass_through_a_swallow() {
        let mut s = KeySwallow::default();
        s.begin(O);
        // A different key pressed/released meanwhile is untouched …
        assert!(!s.drops_press(F));
        assert!(!s.ends_on_release(F), "an unrelated release isn't consumed");
        // … and doesn't disturb the key still being swallowed.
        assert!(s.ends_on_release(O));
    }

    #[test]
    fn an_unmapped_key_never_matches() {
        let mut s = KeySwallow::default();
        s.begin(None);
        // `None` (a key that didn't map) must not collapse into a match — that
        // would swallow every other unmapped event.
        assert!(!s.drops_press(None));
        assert!(!s.ends_on_release(None));
    }

    #[test]
    fn no_buttons_held_by_default() {
        assert!(!PointerButtons::default().any_held());
    }

    #[test]
    fn a_held_button_marks_the_grab_active_until_released() {
        let mut b = PointerButtons::default();
        b.press();
        assert!(b.any_held(), "a held button means an OS grab is in effect");
        b.release();
        assert!(!b.any_held(), "the grab ends once the button is released");
    }

    #[test]
    fn the_grab_persists_until_the_last_of_several_buttons_is_up() {
        // X11's implicit grab lives until *all* buttons are released, so a chord
        // (e.g. left held while right taps) must keep the grab active.
        let mut b = PointerButtons::default();
        b.press();
        b.press();
        b.release();
        assert!(b.any_held(), "one button still down keeps the grab alive");
        b.release();
        assert!(!b.any_held());
    }

    #[test]
    fn an_extra_release_cannot_drive_the_count_negative() {
        // A release whose press was delivered elsewhere (e.g. to a popup window
        // that was torn down) must not underflow the count and wedge the grab
        // on forever.
        let mut b = PointerButtons::default();
        b.release();
        assert!(!b.any_held());
        b.press();
        assert!(
            b.any_held(),
            "the count still tracks a real press afterward"
        );
    }
}
