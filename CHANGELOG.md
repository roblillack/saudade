# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).
While pre-1.0, the minor version is bumped for breaking changes.

<!-- next-header -->

## [Unreleased] - ReleaseDate

### Added

- The hooks of `Decorator` take the decorator as `this` rather than `self`, so
  that calling a hook of the widget inside — which is often a decorator, too,
  as every bound control is — isn't ambiguous; and `Decorator` is among the
  names at the root of the crate. (#201)
- `Dropdown::with_choices_from` lists choices of the app's own values from a
  model, with the value bound chosen wherever it is in the list. A `Dropdown`
  given an index before the item for it — as a bound one `with_items_from` a
  model is, when both change at once — selects it once the item is there,
  rather than never. (#200)
- Enter ends the edit of a bound `TextInput` or `NumberInput`, as the focus
  leaving it does: `on_commit` runs, and the field shows the model again. A
  field whose draft the default button empties is empty for the next entry,
  rather than keeping the last one's text. (#192)
- A bound `Choice` that shows no choice, for a value that isn't among them,
  shows the first one when the model changes to it, rather than still none.
  (#193)
- `focused_edits()`, `dialogs::any_open()` and `dialogs::top_title()` are
  followed by the closures that read them, as `hint()` is: an `enabled_when`
  that also reads a `Shared` no longer misses their changes. (#194)
- `Form::row` keeps a control that has no use for more width — a dropdown, a
  number, a button group, a color button — as wide as it is, and stretches
  the others, as do `row_top` and `unlabeled`: `Widget::stretches` says
  which, `true` unless a control of the app's own says otherwise. (#195)
- `Form` has no `row_natural` and `row_with`: `row` leaves a control as wide
  as it is by itself, and `row_parts` says how wide each control of a row is
  — `[Part::fill(slider), Part::natural(number)]`, or
  `[Part::natural(field)]` for a text field that keeps its size. (#196)
- A `Typed` `NumberInput` or `Slider` has the control's `with_*` methods —
  `typed::<u16>().with_unit("s").with_step(5)` — taking numbers in its own
  type, so `typed` can come anywhere before `bind`. (#197)
- `Button::on_click` and `MenuItem::action` take a handler that returns
  something, and drop it: `|_, cx| cx.show_info(…)` needs no braces. (#198)
- `ScrollView::reveal(rect)` is public, and `Label::with_chars` and
  `with_lines` fit a label whose text changes to more room than its first
  text needs. The crud and preferences examples size their lists with
  `List::fit`. (#189)
- Time, threads, hints and closing: `sleep(duration)` is a future a task
  awaits to wait, which `MockBackend::advance` lets a test move on;
  `channel()` hands values from any thread to a task awaiting
  `Receiver::recv`, the sender waking the app; `WidgetExt::with_hint` says
  a hint while the pointer is over a widget, and `hint()` is the one said,
  for a status bar; and `App::on_close` is asked before the window closes as
  the user closes it, and can keep it open. The notepad example's close
  button asks about unsaved changes. (#188)
- `Form::row_parts(label, parts)` puts several controls beside one caption,
  each a `Part` that fills, keeps its natural width or has a fixed one.
  `MockBackend::find(root, caption, read)` reads the control a caption
  names — the first of its type after a form row's caption, or a checkbox
  or button with that label — through `Widget::as_any`, which the built-in
  controls implement; `FocusLabel::text` is a caption as it shows. (#187)
- Edit menus that follow the focus: `MenuItem::edit(EditCommand::Cut)` is
  an Edit menu's item with its standard label and accelerator, handed to
  the widget with the keyboard focus (`EventCtx::request_edit`,
  `Widget::edit`, which containers pass on) and enabled while that one can
  carry it out (`Widget::edit_commands`). `focused_edits()` says what the
  focused widget can do, and whether it takes text. `TextInput`,
  `NumberInput` and `TextEditor` carry out the commands as their shortcuts
  would; `ModifierScheme::primary_modifiers` gives the modifiers those are
  pressed with. The notepad example's Edit menu uses them. (#186)
- `ColorButton::optional(title)` binds an `Option<Color>`, showing an unset
  color as white struck through; `ColorButton` is generic over a
  `ColorValue`. A `Choice` made by `Dropdown::with_choices` or
  `ButtonGroup::with_choices` shows no choice for a value that isn't among
  them, rather than the last one shown, and `Choice::with_none` says how
  for a control of the app's own. `ButtonGroup::with_choices` takes
  `GroupButton`s, with icons, as well as labels. (#185)
- `Tracked<T>`, state of the app's own that follows its `Revision` by
  itself: a `RefCell` whose `borrow` tracks the revision and whose
  `borrow_mut` touches it once the value was changed through it, so no read
  can forget to track and no change to touch. `with_revision` shares one
  revision between a controller's fields; `TrackedMut::untouched` and
  `touch` let a poll say whether it found anything. `WidgetExt::repaint_on(&revision)`
  repaints a widget whenever a revision is touched. (#184)
- `ValueWidget::bind_on(&state, get, set)`, `WidgetExt::enabled_on(&state,
  predicate)` and `visible_on(&state, predicate)`: `bind_fn`, `enabled_when`
  and `visible_when` with the closures handed a clone of `state` — an `Rc`
  of the app's model, a tuple of the model and an id — so one clone serves
  both directions of a binding, without a `clone!` for each closure. The
  circle drawer's buttons are enabled from the history with `enabled_when`.
  (#183)
- `Shared::map(f)`, a closure that reads `f` of the value each time it
  runs and holds a handle of its own: `.enabled_when(selected.map(Option::is_some))`,
  `Label::from(clock.map(|c| format!("{} s", c.duration)))`, a menu item's
  `with_enabled(editor.map(TextEditor::can_undo))`, without a `clone!` to
  move a handle in. The examples read their models with it. (#182)
- Tests without coordinates: `MockBackend::click(root, label)` clicks a
  button or a checkbox by its label, in the topmost dialog if one is open;
  `MockBackend::focus(root, caption)` presses the Alt and the letter a
  caption's `&` marks; `MockBackend::type_text` types a keystroke at a time;
  and `click_on(root, &widget)` and `click_at(root, pos)` click a widget a
  test holds, or a point. A `Checkbox` reports its label through
  `Widget::button_label`, as a `Button` does. (#176)
- `task(&state, flow)`, a handler that spawns the task `flow` makes of a
  clone of `state` each time it runs — a menu item starting a flow of
  dialogs without a `clone!` for the closure and another for the task — and
  `spawn_with(&state, flow)` for inside other handlers. `Updating` and
  `Choice` deref to the widget inside, so `field.text()` reads a bound field's text, and
  `Revision::count` says how often a revision was touched. The notepad
  example's File menu uses `task`. (#175)
- A kit for controls of the app's own: `Handlers<V>` keeps the handlers a
  control's `on_edit` adds and `emit`s the user's changes to them (`clear`
  for a setter that replaces them);
  `ColorSwatches`, the Color dialog's grid of colors, is a public control —
  `with_columns`, and `with_other_cell` for a color that isn't among them —
  that binds to a `Color`; and the `Widget` and `Decorator` docs show a
  widget with methods of its own built on another, with nothing forwarded by
  hand. (#174)
- Windows that change shape with the model: `WidgetExt::visible_when`
  hides a widget while a predicate says so, its row or column closing up
  around it (`Widget::is_visible`), and `Form::visible_group` does it for
  rows, captions and all; `ScrollView::vertical` scrolls a widget taller than
  its room — with a scroll bar only then, the wheel left to a list or an
  editor under the pointer until it can't scroll further — and brings the
  focused control into view; `Rebuild::new(key, build)` builds a part of the
  window anew whenever `key` changes, ending an edit in the widget going
  away; `Form::section` heads a group of rows, `Form::row_fill` gives a row
  the height the others leave, and `Form::with_label_width` sets the
  caption column's width; and `EventCtx::request_layout` lays the window
  out again. `Row` and `Column` tell a child when the pointer moves off it,
  a scroll bar takes a wheel turn only when it scrolls, and a boxed widget
  is a widget. (#173)
- Lists as models: `List::bind_selection(&selected)` keeps a list's
  selection in a `Shared<Option<K>>` — the user picking a row writes its key,
  a handler setting it selects the row, and a row that goes takes its key
  with it — `List::fit(chars, rows)` sizes a list in characters and rows,
  `List::navigate` and `TextInput::drives(&list)` let a search field move
  through a list with the arrows, and `Dropdown::with_items_from` lists a
  dropdown's items from a model. Moving through a list with the arrows from
  outside it tells its `on_select` handler, as the list's own keys do. (#172)
- Controls take the model's types: `NumberInput::with_scale` shows a value multiplied, a fraction
  as a percentage, and `Dropdown::with_choices` and
  `ButtonGroup::with_choices` choose a value of the app's own, an enum, as a
  `Choice` that binds to it. (#171)
- `WidgetExt::on_commit`, which hears the user finish an edit of a bound
  control anywhere in the widget — the focus leaving the field, the slider
  let go, the list closed, a checkbox clicked — to close an undo step there;
  and `DialogFrameBuilder::with_preview(model, apply, revert)`, which applies
  a dialog's model as it opens and changes, and takes it back if the dialog
  is cancelled. (#170)
- `Revision`, a mark that state kept outside a `Shared` has changed: a model
  of the app's own tracks it where it is read and touches it where it
  changes, and the closures following it (`update_with`, `Label::from`,
  `enabled_when`, `repaint_on_change`, bindings) run again after whatever
  changed it. `ValueWidget::bind_fn(get, set)` binds a control to such a
  model; `bind` and `bind_with` are it for a `Shared` one. (#169)
- The Color dialog, after the Windows 3.1 common dialog: a grid of the basic
  colors — and of the app's own, with `ColorDialog::with_custom_colors` — a
  sample of the color picked, and its red, green and blue as sliders,
  numbers and a hex code. `EventCtx::show_color(title, initial)` and
  `dialogs::show_color` open it, and hand the color picked to `on_accept`;
  `show_dialog` takes a `ColorDialog`. `ColorButton` is a button whose face
  is a color: pressing it opens the dialog, and it binds to a model's color
  like any other control.
- `Widget::takes_key(key, modifiers)`: a focused widget takes a key itself,
  ahead of the accelerators around it. A `TextEditor` takes Enter for a new
  line instead of pressing a dialog's default button — not when read-only.
  Containers and wrappers answer for the child they have focused.
- `MockBackend::keystroke(root, key, modifiers)` presses a key as the live
  runtime hands it on: the key press, the text it types, and the release,
  the rest dropped once a widget swallows the press.

- Tasks: `spawn(async { … })` runs a flow of several steps — save the changes?
  → where to? → that failed — as one `async` block on the UI thread, in
  between events, instead of a chain of handlers. Every dialog handle is a
  future: a `DialogHandle` resolves to how the dialog closed, and a
  `ChoiceHandle`, `ModalHandle` or `PromptHandle` to `Some` of what it
  produced when it was accepted — the choice, the `DialogFrame`'s value, the
  text, the file's path — and `None` otherwise. `close_window()` closes the
  window without a handler's context, and `next_frame()` resolves once the
  window is painted again, for a task to let a dialog disappear before work
  that takes a while. `MockBackend` runs the tasks an event or a render wakes.
  The notepad example asks whether to save the changes before New, Open and
  Exit this way, and the new preferences example shows a Preferences dialog
  built from the parts above.

- `&` mnemonics on `Button` and `Checkbox`: `Button::fit("&Delete")` shows
  *Delete* with the **D** underlined, and Alt+D presses it wherever the focus
  is; `Checkbox::fit("&Completed")` takes the focus and toggles on Alt+C.
  `MockBackend::click_dialog_button` finds a button by its label with or
  without the `&`.
- `Button::with_room_for(label)`: a fitted button leaves room for a longer
  label it will show later ("Attach…" that becomes "Attached: 3…").
- `Button::is_focused`, `Checkbox::set_on_toggle` and `Checkbox::label`.
- A `Dropdown` opens and closes its list with F4, Alt+Down and Alt+Up too, as
  a Windows combo box does.

- `Button::from(closure)`, a button showing what the closure returns, and
  showing it anew once a `Shared` value the closure read has changed, like
  `Label::from`. (#163)
- `WidgetExt::watch(&model, on_change)`, which runs `on_change`
  after each event in which `model` changed: for a dialog that previews a
  model live, without repeating the side effect in every bound control's
  handler. (#162)
- `Widget::set_enabled`, whose default passes it on to every child, so a
  `Row`, a `Column`, a `Form` or a whole dialog body is enabled and disabled
  with everything in it; the built-in controls apply it to themselves, and a
  `FocusLabel` greys out and ignores its mnemonic while disabled, and a
  `Label` greys out.
  `WidgetExt::enabled_when(predicate)` keeps any widget's enabled state in step
  with a model, and `Form::enabled_group(predicate, |form| …)` does it for the rows the closure adds to the form,
  captions and all. (#161)
- `TextInput::with_select_all`, `Form::row_top` for
  top-aligned labels beside tall controls, and automatic clearing of
  `DialogFrame` inline validation errors when the user edits dialog content.
  (#160)
- Two-way bindings to a `Shared` model through `ValueWidget`, the trait of a
  control that edits one value: `TextInput` and `TextEditor` (`String`),
  `Checkbox` (`bool`), `Slider` (`i32`), `NumberInput` (`f64`), and `Dropdown`
  and `ButtonGroup` (`usize`). `bind(&model, |m| &mut m.field)` binds a field
  of the control's type — `bind(&value, |v| v)` a model that is the value
  itself — and `bind_with(&model, get, set)` any other: an `f32` or `u16`, an
  enum, text that has to parse. A bound control shows the model, writes what
  the user changes back, and shows the model anew when something else changes
  it, but not while the user is busy with it (typing, dragging, an open list).
  An app's own control implements `value`, `set_value`, `on_edit(|cx,
  value| …)` and, if it has one, `is_editing`, and binds the same way. (#159,
  #164)
- Form-ready widget polish: `Checkbox::fit`, `NumberInput::fit`,
  `ButtonGroup::fit` / `fit_horizontal` / `fit_vertical`, `Bevel::horizontal`,
  `TextInput::with_password` / `set_password` / `is_password` (bullet masking
  with Copy/Cut blocked), and `FileDialog::with_default_extension`. (#158)
- `List::on_select` / `set_on_select` and `List::on_activate` /
  `set_on_activate` callbacks for selection changes and row activations
  (double-click or Enter). (#157)
- `EventCtx::request_accept_with(value)`, which accepts the dialog the event
  is in with a value for its `DialogFrame<T>` to hand on, and
  `EventCtx::set_dialog_error(msg)`, which shows a message in the frame's
  error line: for a dialog whose content's own handlers — a list's
  activation, a button of its own — decide. (#155)
- `Form`: two-column form layout widget that aligns `&`-marked `FocusLabel`
  captions on the left with typed controls on the right (`row`,
  `unlabeled`, wrapped `note`, `full_width`, `with_field_width`),
  and propagates nested
  `FocusLabel` mnemonics through `Column` / `Row`. (#154)
- Single-line text prompts: `EventCtx::show_prompt(title, label, initial)` and
  `EventCtx::show_prompt_parsed(title, label, initial, parse)` (and their
  `dialogs::` siblings) open a pre-selected text field under a `FocusLabel`
  caption, and return a `PromptHandle<T>` — `String`, or what `parse` makes
  of the text — with `trimmed`, `non_empty(msg)`, `validate(|s| …)`,
  `with_ok_label`, `with_cancel_label`, and `on_accept(|cx, value| …)`, which
  hears the value. A check that fails shows its message in the prompt and
  keeps it open. (#153)
- `FocusLabel::fit(text)`: sizes a mnemonic label to its visible text on `fit`.
  (#153)
- Dialogs from anywhere: `EventCtx::show_info`, `show_warning`, `show_error`,
  `show_message`, `show_confirm`, `show_choice`, `show_modal(title, body)`,
  `show_dialog(title, frame)`, `show_open` and `show_save` — and the
  `saudade::dialogs` functions of the same names, for code that isn't a
  handler — open a message box, a confirmation, a dialog of the app's own or a
  file dialog in a stack the `App` keeps over the root widget. An app no longer
  needs a `Shared<Dialog>`, `Shared<Modal>` or `Shared<FileDialog>` overlay, or
  a handle on one passed to every widget that opens it. Each hands back a
  handle with `on_cancel`, `on_close(outcome)`, `with_size`, `is_open` and
  `close`. `show_choice` asks the user to choose: a `ChoiceHandle<C>` with a
  button for each `with_choice(value, label)` and Cancel, whose
  `on_accept(cx, value)` hears the choice — "Save", "Don't Save", "Cancel" in
  one handler and a `match` — and `with_cancel_label`, `without_cancel`,
  `with_icon` and `with_default_button`; `show_confirm` is the one-choice box
  (a `ConfirmHandle`, `ChoiceHandle<()>`). `with_details(widget)`, on the
  handle of a message box or a box to choose in, shows any widget under the
  message — a `Form` of labels, say — the box growing to fit it and Tab
  reaching its controls. `Label::with_wrap_width(w)` makes a fit label wrap
  at `w` — for a paragraph of notes among them. `show_modal` and `show_dialog`
  return a `ModalHandle<T = ()>` whose `on_accept(cx, value)` hears what a
  `DialogFrame<T>` produced, and `show_open(dialog)` and
  `show_save(dialog, name)` one whose `on_accept(cx, path)` hears the file
  chosen; the message boxes return a `DialogHandle`, which the others deref
  and convert into.
  `dialogs::any_open`, `dialogs::top_title` and `EventCtx::has_dialog` report
  whether a dialog is open or queued and the topmost dialog's title. A dialog
  opened from a dialog is that dialog's own — over it, centered on it, and
  cancelled when it closes (or closed without running its handlers when the
  parent is closed via `DialogHandle::close`), as an overlay in its content
  was; a box asked for while another is on top waits its turn; ticks and
  other events that aren't input reach the root and every dialog; closing the
  window cancels the dialogs top-down. Asking for a dialog on another thread
  than the running app's panics in debug builds. `MockBackend` keeps the same
  stack over the tree it is handed, lists open dialogs — their titles,
  messages, buttons and windows' rectangles — with `MockBackend::dialogs`,
  and drives them with `click_dialog_button`,
  `cancel_dialog` and `close_dialog`. The `dialogs`, `notepad`,
  `flight_booker` and `circle_drawer` examples open their dialogs this way.
  (#151)
- `DialogFrame<T = ()>`: dialog content above an error line and a bar of
  buttons. `DialogFrame::ok_cancel(content)` has OK and Cancel (`on_ok`
  checks the content first), `DialogFrame::close(content)` a single Close,
  and `DialogFrame::submit(content, |cx| -> Result<T, String>)` OK and Cancel
  with OK producing the `T` that `show_dialog(…).on_accept` receives. Each
  hands back a `DialogFrameBuilder`, which `show_dialog` takes as it is:
  `with_ok_label`, `with_cancel_label`, `without_cancel`, `with_ok_enabled`,
  `with_left_button` (a button that leaves the dialog open),
  `with_left_action` (one that does something and closes it, `"Delete"`),
  `with_left_widget`, `with_error_line`, `with_padding`, `with_spacing`, and
  `build`. OK and Cancel are as wide as each other, and an `Err(msg)` from a
  check shows in the error line, wrapped, until the user edits the content;
  `DialogFrame::set_error` shows one from outside. (#151)
- `CloseOutcome` (`Accepted`, `Cancelled`, `Dismissed`),
  `EventCtx::request_accept` and `EventCtx::request_cancel`, and
  `Modal::on_accept`, `Modal::set_on_accept`, `Modal::on_cancel`,
  `Modal::set_on_cancel`, `Modal::on_close` and `Modal::set_on_close`: let
  modals and confirmation boxes distinguish OK/accept from Cancel/Escape and
  plain dismissal without extra flags. (#151)
- `FileDialog::with_title`, `FileDialog::set_title` and
  `FileDialog::with_remembered_directory(key)`, plus `Clone` for `FileDialog`
  presets that share their last accepted directory across calls. (#151)
- `Widget::button_label` (implemented by `Button`) so `MockBackend` can
  locate and click dialog buttons by label. (#151)

- Overlay windows: `WindowConfig::with_overlay(Stacking::Normal)` (or
  `Stacking::Below`, `Stacking::Above`) makes the main window a borderless,
  see-through layer over the whole display, for sticky notes and desktop
  widgets. A `Normal` one stacks like any window, but can't be moved or
  resized — on Wayland a maximized toplevel without decorations, in the
  taskbar and the Alt-Tab switcher like any window — and the other two are
  kept under or over the windows. Only what the widget tree paints shows, and
  a click anywhere its pixels are fully transparent goes through to whatever
  is beneath. On Wayland `Below` and `Above` are a `zwlr_layer_shell_v1`
  surface in the `bottom` or `top` layer that takes the keyboard when clicked,
  with menus and dropdowns as `xdg_popup`s of it; a compositor without layer
  shell gets a borderless fullscreen toplevel. On X11, Windows and macOS it is
  an undecorated, transparent window over the primary display, kept below or
  above the other windows, with an X11 input shape cut to the painted pixels.
  The `overlay` example shows it. (#123)
- Panes: `Widget::collect_panes` and `Widget::paint_pane` let the root show
  parts of the window — the notes of a sticky-note overlay, say — each on a
  surface of its own. On Wayland each is a subsurface, which the compositor
  moves and stacks without anything being drawn again, and which is handed
  over again only when its pixels change; an overlay with panes leaves its own
  display-sized surface bare. Elsewhere they are painted into the window.
  (#123)
- Panes repaint only what changed: on Wayland a repaint draws again just the
  part of each pane its damage covers, leaving the panes it misses alone, and
  elsewhere the panes it misses aren't painted at all. A pane that moves,
  comes, goes or changes places needs no repaint asked for: the runtime sees
  it after the event, and on Wayland only moves its surface.
  `SAUDADE_CHECK_DAMAGE` checks the panes repainted in part too. (#146)
- `TextEditor` options for an editor that is all text, like a sticky note:
  `with_word_wrap` wraps lines at the field's width, with the arrows,
  Home / End, Page Up / Down, the wheel and the scrollbar going by the lines
  on screen; `with_font_family` sets the text in another family than
  monospace; `with_paper`, `with_text_color`, `with_frame(false)`,
  `with_padding` and `with_vertical_scrollbar(false)` pare the field down to
  bare text on whatever is behind it. Each has a `set_` twin. `on_change`
  hears about every edit the user makes, and `revision()` counts every
  change to the text, `set_text` included. (#144)
- `Event::WindowFocus { focused }`, broadcast to every widget when the app
  gets the keyboard or loses it to another app or window — not when it
  passes between the app's own windows, a menu, a dialog. (#145)
- `Label::from(closure)`, a label showing what the closure returns, and
  showing it anew once a `Shared` value the closure read has changed: the
  short way to say `Label::fit(…).update_with(…)`. (#143)
- `Canvas`, a widget the app draws: a `Drawing` of its own — a closure that
  paints, or a type with `paint` and `event` — in the rectangle a row or
  column gives it, optionally in a sunken frame, clipped to it. The circle
  drawer draws its circles on one. (#143)
- `List::with_items_from(closure)`, a list filled with the keyed rows the
  closure makes of a model, and filled anew once a `Shared` value the
  closure read has changed, keeping its selection by key;
  `List::selected_key` and `set_selected_key` read and set it. `ListItem`
  converts from a `String` or `&str`. The CRUD example's list shows its
  database this way, and no longer keeps a projection of it by hand. (#143)
- `WidgetExt::with_context_menu`, which gives any widget a right-click
  menu: on a right-press inside it, a closure says what the menu holds there,
  and the menu takes the pointer and the keyboard until it closes, without
  the widget forwarding its hooks. `on_close` hears it close. It wraps the
  widget in a `WithContextMenu`. (#141)
- `WidgetExt::repaint_on_change`, which repaints a widget once a `Shared`
  value it read while it painted has changed — for a widget of the app's own
  that paints a model other widgets change. (#140)
- `Label::fit(text)` and `Button::fit(label)`, as big as what they show,
  measured with the fonts and the theme the window paints with as it opens;
  `Label::with_sunken_frame`, a label in a sunken frame, the way a read-only
  field shows a value. They size themselves in `Widget::fit`, which the runtime calls on
  every widget before the window opens, children first, so rows and columns
  — whose `add` now gives a child the size it fits to — and a window that
  fits its root take the sizes too. `MockBackend` fits a tree before it lays
  it out. (#138)
- `TextInput::fit(chars)` and `Dropdown::fit()`, as tall as a line of text
  and as wide as `chars` digits or the widest item, and `Slider::fit(min,
  max)`, a standard slider, for rows and columns to place. A `Modal` fits
  its content as it is shown, so these and `Label::fit` work in a dialog
  too. (#138)
- `WindowConfig::with_size(w, h)`, and `MockBackend::sized_for`, which sizes
  an offscreen window the way the runtime sizes a window. (#137)
- `Row` and `Column` take `with_spacing`, `with_padding` and `with_align`
  (`Align::Stretch`, `Start`, `Center`, `End`), and `add`, which gives a child
  the size it was built with — `Rect::sized(w, h)` says just that. Until it is
  laid out, a row or column is as big as its children need, so rows and
  columns nest and a window can be made as big as its root. (#136)
- `Widget::focus_last`, `focus_next` and `focus_count`, through which Tab
  steps through containers nested in containers. (#136)
- `Painter::stroke_ellipse`, the anti-aliased outline of the ellipse
  `fill_ellipse` fills, drawn inside its rect like `stroke_rect`. (#135)
- `Timer`, which calls a handler every interval while it runs — with the
  time that really passed since it last fired — and sleeps in between. The
  handler can `stop` it, and a shared handle `start` it again. (#134)
- `WidgetExt::update_with`, which hands a widget to a closure after an
  event, wherever in the tree the event went: for a button enabled while a
  shared model says so, or anything else that shows state it can't hear
  change. The closure runs again only once a `Shared` value it read has
  changed, or the widget itself got an event. It wraps the widget in an
  `Updating`. (#133)
- `decorator::Decorator`, for a widget that wraps another: it names the
  widget it wraps and writes only the hooks it changes, every other one passed
  on, and every `Decorator` is a `Widget`. (#132)
- `WidgetExt::shared`, which puts a widget behind a `Shared<W>` — a widget
  itself — for the handlers that change it, and `shared(value)`, which does
  the same for a model. A `Shared` hands its value only to a closure, `with`
  to read it and `update` to change it, so no borrow outlives the call; a
  change that finds the value busy, such as a handler changing the widget
  whose event it runs in, is made as soon as the value is free.
  `clone!(a, b, move |…| …)` clones the handles a closure needs under their
  own names. (#131)
- Repainting only what changed. `EventCtx::request_paint_rect` tells the
  runtime that a change stays inside a rectangle; the window is then repainted
  only there — the widget tree painted clipped to the damage, the built-in
  containers skipping the children that lie outside it — and only that part
  is handed to the window system (`present_with_damage` on X11
  and Windows, `damage_buffer` on Wayland). `request_paint` still repaints
  everything. The Wayland backend keeps its buffers from frame to frame to
  make this possible, each tracking what changed since it was last drawn; on
  macOS, whose surface can't say what its buffer still holds, the last frame
  is kept and copied over. (#128)
- `Damage`, what a dispatch asked to have repainted: `EventCtx::damage`,
  `DispatchOutcome::damage`, and `MockBackend::repaint`, which repaints the
  damaged part of a snapshot the way the runtime does — compare it with a
  fresh `render` to test that a widget's damage covers what it changed. (#128)
- `Painter::visible`, whether any of a rectangle lies inside the clip, for a
  widget to skip costly preparation (an offscreen render, a long layout) that
  would be clipped away. (#128)
- `Widget::paint_bounds`, where a widget paints if that reaches past its
  bounds — a focus ring, a shadow — and `Painter::should_paint`, whether a
  child's paint bounds lie in the part of the window being repainted, for a
  widget that holds children to skip the rest as the built-in containers do.
  (#128)
- `SAUDADE_CHECK_DAMAGE=1` repaints every partial frame again in full,
  offscreen, and reports any pixel that differs on stderr (`verbose` also
  reports the frames that matched). It also keeps the last frame of every
  window and reports any pixel that changed outside the damage the window
  system was told about. (#128)
- `MockBackend::with_damage_check`, on by default when `SAUDADE_CHECK_DAMAGE`
  is set: every `dispatch` after the first `render` checks that the event's
  damage covers what it changed, and panics if not. Run an app's UI tests with
  `SAUDADE_CHECK_DAMAGE=1 cargo test` to find widgets that rely on a repaint
  they no longer get. (#128)
- `Rect::intersects`, `Rect::intersection`, `Rect::union` and
  `Damage::intersects`. (#128)
- `Redraw`, a widget's handle to ask for its own repaint from anywhere — a
  setter, another widget's handler, a menu item, a timer: `request` repaints
  the widget where it is and where it last was, `request_rect` part of it,
  `request_full` the whole window. A request marks the widget and its
  ancestors; after the event the runtime walks down only the marked branches
  and repaints what they asked for. Every built-in widget has one and its
  setters use it — `set_enabled`, `set_items`, `set_text`, `set_selected` —
  so a handler that changes other widgets needn't ask for a repaint. Clones
  share the handle: a handler can hold the handle of a widget of the app's
  own and ask for its repaint. (#126)
- `Widget::for_each_child` and `Widget::redraw_handle`. The runtime finds
  the widgets' `Redraw` handles through `redraw_handle`, walking the tree
  with `for_each_child`, which every container implements. A widget the
  runtime can't reach — inside a widget of the app's own without
  `for_each_child` — still repaints only what it asked for where that says
  where: a `Redraw::request_rect`, or a built-in widget, which notes where
  it was painted. One that moved, or a `Redraw::request` of a widget of the
  app's own, repaints the whole window. So a widget of the app's own needs
  no more than a `Redraw` it asks with `request_rect`, and one that holds
  others needn't implement `for_each_child`. (#126)
- `Widget::on_update`, called after every event on the widgets whose handle
  is `Redraw::polling()`: for a widget that shows state it can't hear change
  — a model other widgets share — to compare and ask for the repaint that
  needs. (#126)
- `App::repaint_after_handlers` (and `MockBackend::with_repaint_after_handlers`)
  repaints the whole window after every handler of the app's a widget runs,
  as saudade did before widgets could ask for less: for an app whose own
  widgets don't ask for the repaints its handlers' changes need. The built-in
  widgets report their handlers with `EventCtx::note_handler_ran`, which
  widgets of an app's own can call too. (#126)
- `Widget` for `Rc<RefCell<W>>`: a widget shared with the handlers that
  change it goes into the tree as a clone of its `Rc`, every hook passed on
  to the widget inside. The `Shared…` wrappers the examples spelled out for
  each widget type are gone. (#126)
- `Hash` for `Point`, `Size`, `Rect`, `Color` and `BevelStyle`. (#126)
- `ScrollBar::set_content_rect`, where the host draws what the bar scrolls:
  a scroll then repaints only the bar and that rectangle instead of the whole
  window. `List`, `TextEditor` and `Dropdown` set it for their own bars.
  (#126)

### Changed

- **Breaking:** `Form`'s `push_*` methods are gone. `enabled_group` and
  `visible_group` take a closure that gets the form and hands it back with
  the group's rows added (`|form| form.row(…).unlabeled(…)`), and a form
  built in a loop is reassigned: `form = form.row(…)`. (#181)
- Numeric controls edit any number type: `ValueWidget::typed::<N>()` makes
  a `NumberInput` or a `Slider` edit a `u16`, a `u8` or an `f32` — any
  `Number` — as a `Typed` control that binds to such a field with `bind`,
  `bind_with` or `bind_fn`, and takes its range in `N`. It replaces
  `bind_num`. **Breaking:** `NumberInput::with_range` and `set_range` take
  a `RangeInclusive` (`with_range(0.0..=200.0)`). `NumberFormat` holds a
  unit, range, step, precision and scale as a constant several fields share
  with `NumberInput::with_format`. (#180)
- One wrapper keeps a widget in step with a model: `update_with`,
  `enabled_when`, `visible_when`, `watch`, `on_commit`,
  `repaint_on_change` and the bindings all return an `Updating<W>`, and
  called on one they add to it rather than wrap it again, so a bound,
  enabled and committing field is an `Updating<TextInput>`, not an
  `Updating<Updating<Committing<…>>>`. `Shown`, `Committing`, `Repainting`
  and `Watching` are gone. (#179)
- The temperature example binds both fields to the temperature with
  `bind_with`, and the flight booker binds its dropdown and fields to a
  draft of the booking, the dropdown choosing a kind of flight rather than
  an index, with the return field and the Book button enabled from it.
  (#177)

- Enter presses the focused button rather than the default one: tab to
  Cancel and Enter cancels. While a button has the focus in a window or
  dialog with a default button, it shows as the default in that one's place,
  and the default button shows as such again once the focus leaves the
  buttons. Each dialog settles its own default.
- A `Dialog` measures its message as it is shown, and asks for its window at
  once, rather than at the next paint; until then it took no keys. (#151)
- A `Modal` bigger than the window it opens over is put at that window's
  corner rather than at the root's. (#151)
- `FileDialog` remembers the directory of the last accepted file for owned
  instances and cloned presets. (#151)
- `Row::accepts_accelerators` now reports whether any child accepts
  accelerators, so default buttons inside a `Row` receive Enter from sibling
  inputs. (#151)
- **Breaking:** popups are told apart by a `PopupId` rather than by their
  rectangle. `PopupRequest` has an `id`, is `#[non_exhaustive]`, and is made
  with `PopupRequest::popup(id, rect)` or `PopupRequest::dialog(id, rect,
  title)`. The runtime keeps a popup's window for as long as it is asked for
  with the same id, and paints it with a painter whose `popup_id()` is that
  id: a widget paints its popup's body only in the pass whose id is its own.
  `Painter::with_popup_anchor` and `Painter::popup_anchor` are gone;
  `Painter::new(…).with_popup(id)` paints a popup's window. A widget takes an
  id with `PopupId::new()`; a `Modal` takes a fresh one each time it opens.
- **Breaking:** `WindowConfig::new` takes only the title and opens the
  window as big as its root widget; `with_size(w, h)` gives it a size of its
  own, and `WindowConfig::size` is an `Option`. The other settings are named
  like it: `with_resizable`, `with_min_size`, `with_icon`, `with_fullscreen`,
  `with_app_id` and `with_position`. (#137)
- **Breaking:** `Modal::show(title, content)` opens the dialog as big as its
  content, the way a window fits its root, and takes the content as any
  widget rather than a `Box`; `show_sized(title, size, content)` gives a
  dialog a size of its own, for content that fills whatever room it gets.
  The circle drawer's dialog is a column instead of placed widgets. (#137)
- **Breaking:** Every builder that sets a value is named `with_*` now:
  `App::with_repaint_after_handlers`, `Button::with_default`,
  `Checkbox::with_checked`, and `WindowChrome::with_active(false)` for what
  was `inactive()`. (#142)
- `TextInput::set_text` leaves the field alone — caret, selection and all —
  when the text is what it shows already, so a field can pull its text from
  a model with `update_with`. (#139)
- **Breaking:** `TextInput`, `TextEditor` and `Button` repaint only
  themselves for changes that show nowhere else: typing, the caret blinking,
  moving the caret, selecting, scrolling, a button sinking and rising. A
  blink of `TextEditor`'s caret repaints only the caret's line. A widget
  that hands events to one of them and changes something of its own on the
  way — moves its own focus, say — used to be repainted along with it and
  now has to ask with `request_paint` itself. A widget whose `paint` updates
  state (polls a model, re-places children) shows the update only where the
  window is repainted. (#128)
- **Breaking:** `List`, `Dropdown`, `Checkbox` and `ScrollBar` repaint only
  what changed, too. A `List` repaints the rows selected, deselected or left
  by the focus ring, or all of itself when it scrolls; a `Dropdown` its field
  for a new selection and its popup for a new highlight or scroll, both as it
  opens and closes; a `Checkbox` its box; a `ScrollBar` itself for an arrow
  sinking and rising. A scroll of a `ScrollBar` without a content rectangle
  still repaints the whole window. (#126)
- **Breaking:** moving the focus repaints only the widget that loses it and
  the one that takes it, not the whole window: `Container`, `Column` and
  `Row` repaint their `paint_bounds`, so a widget that paints its focus
  outside its bounds has to say so there (`Checkbox` now does), and the
  built-in widgets repaint themselves when told they gained or lost it, for
  a container of an app's own that doesn't. `Container::focus_child`,
  `Column::focus_child` and `Row::focus_child` repaint them too. (#126)
- **Breaking:** an event that reaches a handler — `Button::on_click`,
  `TextInput::on_change`, `Checkbox::on_toggle`, `Dropdown::on_change`, a
  `List` activation, a menu item — no longer repaints the whole window. What
  the handler changed repaints itself: built-in widgets through their setters
  (see `Redraw`), and widgets of the app's own have to ask, or the app turns
  on `App::repaint_after_handlers`. `SAUDADE_CHECK_DAMAGE=1` reports what a
  repaint missed. (#126)
- **Breaking:** handlers get the widget they belong to first:
  `Button::on_click(|button, ctx| …)`, and likewise `Checkbox::on_toggle`,
  `Dropdown`, `TextInput`, `Slider`, `NumberInput` and `ButtonGroup`'s
  `on_change`, and `SpinButton::on_step`, the value they had as their last
  argument. A handler can change its own widget there, which it couldn't
  through the `Rc` the tree holds it in: that is borrowed while the handler
  runs. (#126)
- **Breaking:** the fields that change what a widget shows are private, so
  that changing them repaints it; use the setters: `Label` (`set_text`,
  `set_size`, `set_color`, `set_background`, `set_rect`), `Button`
  (`set_label`, `set_icon`, `set_default`, `set_rect`), `Bevel`
  (`set_style`, `set_rect`), `Image` (`pixels_mut`, `set_position`),
  `TextInput` and `TextEditor` (`set_rect`, `TextEditor::set_font_size`),
  `Container` (`set_size`, `set_background`, `set_border`), `Column` and
  `Row` (`set_background`). None of them can be built with a struct
  expression any more; use their constructors. (#126)
- `Painter::fill_pattern` and `fill_pattern_around` honour the clip. (#128)

### Performance

- Shapes and SVG images wholly outside the clip are no longer rasterized,
  and those partly outside only where they show: `fill_ellipse`,
  `fill_polygon`, `line` and `draw_svg` cost next to nothing when clipped
  away. (#128)
- Text above or below the clip is skipped a glyph row at a time instead of
  testing every pixel of it, `List` skips its rows outside the clip, and
  `Container`, `Column` and `Row` skip their children outside it: repainting
  a small part of a window full of text no longer costs nearly as much as
  painting all of it. (#128)
- A Wayland buffer that fell behind by several frames merges what it missed
  into at most four rectangles before repainting them, instead of painting
  the widget tree once per rectangle, up to sixteen times. (#128)
- On macOS the last frame is copied for the next to paint over in part only
  while frames are asked for in part, not after every frame painted whole.
  (#128)
- `fill_rect` and the other solid fills write a row at a time: about four
  times faster in unoptimized builds. (#125)
- The Wayland backend no longer lays down the window background pattern under
  a root that paints its own background, as the winit backends already
  didn't — one pass over the whole buffer less per frame. (#125)

### Fixed

- A dialog opened over one of its own size, at the same place, no longer
  paints both bodies into both windows; and a message box taking the place of
  one of its size, such as the next one waiting, gets a window and a title of
  its own rather than keeping the last one's. The one-pixel offset that kept
  stacked dialogs apart is gone.
- Enter in a multi-line editor in a dialog starts a new line, rather than
  pressing the dialog's OK.
- A button's or a checkbox's mnemonic swallows the rest of its keystroke, as
  a caption's does.

- Tab and Shift+Tab in a dialog with a form of several rows focus one
  control: no longer one more row's controls beside it at each press.
- A mnemonic focuses the first control of its row, as Tab into the row
  would, also when Tab has been to a later one in that row before.

- Tab reaches every control behind a `Shared<W>`: `Shared` now passes on
  `focus_next`, `focus_last` and `focus_count`, so the second control of a
  `Form` row (`row_parts`, a `Row` of fields) and every button of a
  `DialogFrame`'s bar are Tab stops of their own, and Shift+Tab into them
  lands on the last.
- A `&` mnemonic inside a `Column` or `Container` works while the focus is
  elsewhere — on a dialog's OK button, say — as it did inside a `Row`, and
  brings the focus back to a field that had it before.
- Enter in a `Dropdown` list opened from the keyboard inside a `Form` or a
  nested row picks from the list rather than pressing the dialog's default
  button: a `Row`, `Column` or `Container` holds the pointer while its focused
  child does.
- A dialog opened with `show_dialog` or `show_modal` draws its content in an
  opaque dialog window (on Wayland, and wherever a window has no alpha), and
  in `MockBackend::place_dialog`.
- `MockBackend::new` keeps the dialogs asked for before it, so a test can
  build and show a dialog before it makes the backend.
- `FileDialog::with_directory` is the fallback for a remembered directory
  (`with_remembered_directory`) whichever of the two is called first.

- The keyboard focus finds its way through nested rows, columns and
  containers: a click into a widget deep inside routes the keys there, and Tab
  steps through every focusable widget in the window rather than only those of
  the outermost container. A row or container that loses the focus takes it
  from its focused child, as a column did. (#136)
- `Bevel` and `Image` follow `layout`, so they move with the rest of a
  `Container` laid out away from the origin. (#136)
- A popup opened from the keyboard — a `Dropdown` dropped open with Space,
  say — now gets the clicks on it, and a click elsewhere closes it. A
  container used to route clicks to a child's popup only when a press had set
  off the child's capture, so such clicks went to whatever lay underneath.
  It now also routes them to its focused child while that child's
  `captures_pointer` says it holds the pointer. (#124)

## [0.10.0] - 2026-11-25

### Added

- Input methods: dead keys, and Chinese, Japanese and Korean IMEs.
  `EventCtx::set_ime_area` is how the focused widget says it takes text, and
  where its caret is; the runtime then lets the platform's input method at
  the keyboard — winit's on macOS, Windows and X11, `zwp_text_input_v3` on
  Wayland — anchors its candidate window at the caret, and turns it off once
  the focus has moved on. Composed text arrives as `Event::Ime`: an
  `Ime::Preedit` to show at the caret while it is being composed, an
  `Ime::Commit` to insert. `TextInput`, `NumberInput` and `TextEditor` take
  it, showing the composition underlined at the caret; `MockBackend`'s
  `DispatchOutcome::ime_area` and `MockBackend::ime_area` / `probe_ime` let
  a test see whether the input method would be on. (#121)
- Native menu bars. `App::with_menu_bar` takes the app's main `MenuBar`
  rather than the widget tree: on macOS it becomes the system menu bar at the
  top of the screen, built from `NSMenu`s, and the root gets the whole
  window; on Windows, X11 and Wayland the runtime puts it in the window above
  the root, as the app's own `Column` would have. On a Mac each item mirrors
  its `MenuItem` — title without the `&`, accelerator as its key equivalent
  (⌘ for `primary`), `with_enabled` and `with_checked` read live — and its
  callback runs with an `EventCtx` like any event's. The application menu
  (About, Settings…, Services, Hide, Quit) and a Window menu come with it;
  Quit closes the window as its close button does unless the app has a Quit
  item of its own. While a dialog or popup of saudade's is open the app's
  items are disabled, so ⌘C or ⌘V reach the dialog, and a disabled item lets
  its key go on to the focused widget, as an in-window accelerator does.
  (#120)
- `MenuItem::with_role` and `MenuRole` (`About`, `Preferences`, `Quit`): on a
  Mac an item with a role moves into the application menu, as "About
  <App>", "Settings…" (⌘,) and "Quit <App>" (⌘Q), taking the separators it
  would leave dangling with it. Elsewhere a role changes nothing. (#120)
- `MenuBar::with_app_name`, the program's name in the macOS application menu
  — the executable's file name otherwise, for a program not run from a
  bundle. (#120)
- `MenuBar::above(root)`: the bar across the top of a window above `root`, as
  `App::with_menu_bar` puts it everywhere but macOS — to render such an app
  offscreen with `MockBackend`, or to keep the bar in the window on a Mac.
  (#120)
- `WindowConfig::position` opens the window at a given spot on the desktop,
  and `EventCtx::window_position` tells where it is now, so an app can put
  its window back where the user left it. Both are in the platform's logical
  coordinates; Wayland has neither. (#118)
- `EventCtx::request_tick_at` and `request_tick_after`: a timer. The runtime
  sleeps until the earliest deadline any widget asked for and dispatches one
  `Event::Tick` then, so a caret can blink, an autosave wait out a pause in
  the typing or a clock step once a second without the ~60 Hz tick stream of
  `wants_ticks` keeping the process awake. `MockBackend`'s
  `DispatchOutcome::tick_at` reports the deadline a dispatch asked for. (#117)
- `Waker`, from `App::waker`: wakes the event loop from another thread, or
  from a callback the operating system makes into the program, and has it
  dispatch an `Event::Tick` to the widget tree. (#117)
- `NamedKey::ContextMenu`, the Menu key of PC keyboards, for opening a
  context menu from the keyboard. (#116)
- `Font::metrics` (and `FontMetrics`) gives a face's ascent, descent and line
  gap at a size, to put text on a baseline and space lines the way the font
  wants. (#114)
- `Font::system` hands out the system font the runtime draws a family in,
  loaded once and shared, so an app can measure text outside a paint pass —
  laying out a document while handling a key, say — with the very advances it
  will be drawn with. (#114)
- `SavedClip`, the state `Painter::push_clip` hands back, is exported, so a
  widget that pushes a clip in one method and pops it in another can keep it
  in a field. (#113)
- `Painter::fill_polygon`, `fill_polygon_rings`, `line` and `fill_ellipse`
  draw anti-aliased shapes at run time — slanted and curved edges, at any
  angle and scale — with the rasterizer `include_svg!` images are filled with.
  (#112)
- The platform's keys for the far ends in `TextEditor` and `TextInput`. On
  macOS ⌘← / ⌘→ jump to the start / end of the line, and in a `TextEditor`
  ⌘↑ / ⌘↓ to the start / end of the text; elsewhere Ctrl+Home / Ctrl+End
  reach the ends of a `TextEditor`'s text. Shift extends the selection, as
  with any move. `ModifierScheme::arrow_jump_held` and `text_end_held` tell
  a widget of your own which applies. (#108)
- `Theme::scroll_track`, the ink of the checkerboard in a scrollbar's
  track. It defaults to black, as before; a theme that sets it to its
  `highlight` gets the paler track of later Windows. (#107)
- `TextEditor::with_unfocused_caret(false)` and
  `with_unfocused_selection(false)` (or their `set_` counterparts) hide the
  wedge an editor without the focus draws at its caret, and its selection,
  for windows where only the focused editor should show them, as on
  Windows. A hidden selection is kept and shows again with the focus. (#105)
- `TextEditor` opens an editing menu on a right-click, as a Windows edit
  control does: Undo, Cut, Copy, Paste, Delete and Select All, greyed where
  they don't apply. `TextEditor::with_context_menu(false)` (or
  `set_context_menu`) turns it off. (#103)
- Horizontal scrolling in `TextEditor`. The view now follows the caret
  sideways along a line wider than the field, and a trackpad's horizontal
  scroll moves it. `TextEditor::with_horizontal_scrollbar(true)` (or
  `set_horizontal_scrollbar`) adds a scrollbar along the bottom edge, with a
  blank square in the corner where it meets the vertical one. (#101)
- Undo and redo in `TextEditor`: Ctrl+Z takes back the last edit and
  Ctrl+Shift+Z (or Ctrl+Y) restores it, with ⌘ in Ctrl's place on macOS —
  where ⌘Y is left alone. `undo()`, `redo()`, `can_undo()` and `can_redo()`
  do the same for an Edit menu. A run of typing, of Backspaces or of Deletes
  is one step; the history holds a thousand steps and is forgotten by
  `set_text`. The notepad example's Undo and Redo items now work. (#100)
- `TextEditor::delete`, `has_selection` and `is_empty`, the rest of what an
  Edit menu needs: Delete removes the selection without going through the
  clipboard, and the two queries tell the menu which items to grey. (#102)
- `TextEditor::with_read_only` / `set_read_only` / `is_read_only`: a
  read-only editor shows text the user can select, copy and scroll but not
  change — for output and log boxes. It still takes the focus and keeps its
  caret; `set_text` keeps working. Its paper is tinted a touch towards the
  theme's `face`, to tell it from an editable box. (#99)
- On a Wayland compositor that leaves decorating windows to the program —
  GNOME's Mutter, and any without `zxdg_decoration_manager_v1` — saudade draws
  the Canoe-style title bar, frame and drop shadow that `render_framed` puts
  around screenshots, around its windows and dialogs. They move, resize,
  minimize, maximize and close the window, and bring up the compositor's window
  menu. `SAUDADE_DECORATIONS=client` draws them where the compositor would draw
  its own. (#111)

### Changed

- `Event` has a new variant, `Event::Ime`, which a `match` without a
  catch-all has to handle; `Event::is_keyboard` counts it, so containers
  route it to the focused widget like `Char`. After a key, a click or a drop
  the runtime — and `MockBackend::dispatch` — now sends the focused widget
  the composition in progress as an `Ime::Preedit` (an empty one when there
  is none) to learn whether it still takes text: a widget that doesn't care
  ignores it. (#121)
- `MenuItem::Action` has a `role` field. Code that builds the variant
  directly rather than through `MenuItem::action` has to give it one
  (`role: None`). (#120)
- A `Column` nested in another container passes a focus change from its
  parent on to its focused child, so that child shows the focus going and
  coming back rather than keeping its caret while, say, a menu of the parent's
  owns the keyboard. (#120)
- The notepad example hands its menu bar to `App::with_menu_bar`, gives its
  items the usual shortcuts and greys Cut and Copy without a selection.
  (#120)
- The root widget's `on_cancel` now also runs when something other than the
  window's close button ends the app — ⌘Q in the default macOS application
  menu, a logout — so an app always gets a last chance to save. (#119)
- `WindowConfig` has a new public field, `position`, so code that builds one
  as a struct literal must now set it; `WindowConfig::new` is unaffected.
  (#118)
- `NamedKey` has a new variant, `ContextMenu`, which a `match` without a
  catch-all has to handle. (#116)
- `render_framed` centers the window title on the title bar and sets it in
  bold, as Canoe does. (#111)

### Fixed

- Dead keys compose in text fields on macOS: ⌥E then E types `é`, as does
  the German layout's `´` then E, where they typed nothing or a plain `e`.
  winit only runs the Mac's text input for a window that allows an input
  method, which saudade's never did. (#121)
- On macOS, text typed with the Option key reaches the widgets: ⌥L for `@`,
  ⌥5 for `[` on a German keyboard and the like were dropped, Option counting
  as a command modifier. `Modifiers::suppresses_text` says which modifiers
  make a keystroke a command on the platform at hand. (#115)
- A quick click shows. A tap on a trackpad set to tap-to-click reports its
  press and release together, so both reached the widgets before a frame
  was painted in between: a `Button` ran its action without ever looking
  pressed. A release that follows its press by less than 60 ms is now held
  back until the press has been on screen that long (macOS, Windows, X11).
  (#110)
- With a menu open, Alt and another menu's letter now switch to that menu,
  as they open it from a closed bar. An open menu used to keep every letter
  for its own items, so Alt+E did nothing under File, or fired whichever
  File item had an E for a mnemonic. (#109)
- A child's popup closed from the keyboard — Escape on an open `Dropdown` or
  context menu inside a `Container`, `Row` or `Column` — left that container
  holding the pointer for it. Until the pointer next moved, a menu bar's
  accelerators and a default button's Enter stayed switched off, and the
  first press went to the closed popup's owner instead of where it landed.
  (#104)
- `TextEditor::cut` and `paste` — and the new `delete`, `undo` and `redo` —
  left the view where it was, so an edit made from an Edit menu or its
  accelerator could put the caret out of sight: paste a long text and the
  editor kept showing its top. They now scroll to the caret, as the same
  edits made from the keyboard always did. (#106)
- `TextEditor` painted a line wider than the field straight across its right
  border, the scrollbar and whatever lay beyond. Text is now clipped to the
  inside of the field. (#101)

## [0.9.0] - 2026-11-16

### Added

- Drag feedback: `EventCtx::modifiers()` reports the held modifier keys, and
  the runtime re-hovers when they change, so a drag's cursor follows them.
  `EventCtx::start_drag_offering` and `EventCtx::accept_drop_as` let a drag
  offer, and a drop target pick, copy, move or ask (negotiated with the
  compositor on Wayland); `EventCtx::is_dragging_out()` tells a widget's own
  drag from another application's. (#98)
- `WindowConfig::app_id` names the program to the desktop: it becomes the
  Wayland app_id and both halves of the X11 `WM_CLASS`, which docks, task bars
  and compositors match to the program's `<app_id>.desktop` file for its name
  and icon. Left unset, both stay the executable's file name. (#94)
- `EventCtx::set_window_title` changes the main window's title while the
  program runs, say to name the document it shows; `MockBackend::window_title`
  reads it back in a test. (#94)

### Changed

- Text is rasterized with ab_glyph in place of fontdue, and a system font's
  faces are parsed on first use, cutting font memory from some 90 MB to about
  the size of the font files. Installed fonts are found through an index in the
  user's cache directory, so start-up no longer rescans every font file. (#97)
- `WindowConfig` has a new public field, `app_id`, so code that builds one as
  a struct literal must now set it; `WindowConfig::new` is unaffected.

## [0.8.2] - 2026-11-08

### Fixed

- Wayland: the window's app_id is now the executable's file name, as X11
  already had for `WM_CLASS`, in place of `saudade.` and its title made lower
  case with anything but ASCII letters and digits turned into `-`. Docks, task
  bars and compositors look for `<app_id>.desktop` to find a program's name and
  icon, so a binary installed beside a `.desktop` file of its own name now
  finds its icon there. (#93)

## [0.8.1] - 2026-11-01

### Fixed

- Windows: opening a `MenuBar` menu with its Alt shortcut while the pointer
  rests over another menu's label no longer opens that other menu instead.
  (#92)

## [0.8.0] - 2026-10-31

### Added

- Dark mode! Every app now paints with one of two themes, whichever matches
  the system's light or dark appearance, and switches over live when the user
  flips it. The dark one is the new `Theme::windows_31_dark()`: the same
  chrome — black outlines, bevels lit from the top left — on a charcoal
  workspace, with dark-gray faces and light text. `App::with_dark_theme`
  brings an app's own. The appearance comes from winit on macOS and Windows,
  and from the freedesktop settings portal's `color-scheme` on X11 and
  Wayland, read by a minimal D-Bus client of saudade's own rather than a new
  dependency; without a portal, an app stays light. `SAUDADE_THEME=dark` or
  `light` overrides the system, title bars included where the platform draws
  them; `auto` follows it. (#70)
- `Color::mix` blends two colors, for shades that should follow the theme
  rather than be pinned. (#70)
- `ListItem::with_svg_glyph` shows a one-color mark in the row's text color.
  The `..` row of `FileDialog` and the `filer` example uses it, so its arrow
  turns white on the selection band and stays visible on the dark theme. (#70)
- `SpinButton`: a pair of arrow buttons, vertical (up / down) or horizontal
  (left / right), that report steps for their owner to apply — a click is one,
  holding an arrow repeats it at the scrollbar arrows' pace, and the wheel
  steps once per notch. (#90)
- `NumberInput`: a text field for a number, with spin buttons along its right
  edge. It takes nothing but a number in its range, with no more decimals than
  its precision. The arrows, Up / Down, Page Up / Page Down and the wheel move
  it from one multiple of its step to the next. Taking the focus selects the
  number, so typing replaces it, and an optional unit (`"mm"`, `"%"`) shows in
  grey inside the field. (#90)
- `ButtonGroup`: a row or column of joined buttons, one of them selected at a
  time — a radio choice. Each button (a `GroupButton`) shows a label, an icon,
  or both; the selected one stays pushed in with a stippled face. The
  `page_layout` example picks its orientation with one, next to `NumberInput`s
  for its margins, scale and copies. (#90)
- `Painter::wrap_text` and `wrap_text_styled` break text into the lines it
  takes to fit a width, the way a `Label` wraps. (#89)
- Drops of links and of images out of a web browser, on Windows, Wayland and
  X11: `DragData` gains `urls` and `files` next to `paths`. (#91)
- Windows and X11: drags report where they are, and windows get `DragMove`s.
  (#91)

### Changed

- `App::with_theme` now sets the theme for light mode only. An app that
  customizes it gets the stock dark theme in dark mode unless it passes one
  to `App::with_dark_theme` as well; passing the same theme to both keeps one
  look whatever the system says. (#70)
- Text inputs, text editors, lists and dropdowns fill their fields with
  `theme.background` rather than a fixed white. The drop shadow under menus
  and dropdown lists, the default ink of the window background pattern, and
  the progress bar's fill now derive from the theme, so they come out the same
  on the light theme and suit the dark one. (#70)
- The examples take their colors from the theme, so they all go dark with the
  system — except `svg`, whose comparison is drawn for a white workspace.
  (#70)
- `Dialog` word-wraps its message to the width of the box and grows in height
  to fit it, so a long message no longer needs `\n`s to fit, and one of
  several lines no longer leaves extra space above the buttons. Since that
  takes a font, the box measures itself on the first paint after it is shown
  and opens its window then. (#89)
- `Label` keeps the spaces inside a line, may break a line after a hyphen or
  dash joining two words, and breaks a word too wide for the box — after a `/`
  or `\` if it has one — instead of cutting it off. (#89)
- Windows and X11: the drag cursor follows `EventCtx::accept_drop`, as on
  Wayland, and a drag released where no widget accepted it is not dropped.
  (#91)
- `DragData` has two new public fields, so code that builds one from a struct
  literal needs `..DragData::default()`. (#91)
- Windows: a dialog is now owned by the window it belongs to, like a native
  one. It opens centered over that window rather than wherever Windows puts a
  new window, stays above it, has no taskbar button of its own, and shows up
  when that window is shared in a video call. (#72)
- macOS: a dialog is now a child window of the window it opens over. It opens
  centered over that window rather than in the middle of the screen, stays
  above it when that window is clicked, moves and is minimized along with it,
  and shows up when that window is shared in a video call. It also keeps the
  keyboard for as long as it is open, as a modal one does: clicking the window
  beneath no longer makes that window active while its keystrokes went to the
  dialog. (#78)
- X11: a dialog is now modal and transient for the window it opens over, and
  opens centered over it. Its frame only moves and closes it (WSLg still lets
  its edges resize it). (#84)

### Fixed

- macOS: `TextInput` and `TextEditor` take ⌘C / ⌘X / ⌘V / ⌘A for Copy, Cut,
  Paste and Select All, and ⌥←/→ to move by word, instead of the Ctrl chords.
  Both now follow a `ModifierScheme`, which `with_scheme` pins. (#88)
- `TextInput` and `TextEditor` no longer select the character just typed, for
  the next keystroke to replace, when the selection is empty: after
  `select_all()` on empty text, or after Shift+arrowing away from the caret and
  back. Backspace in that state no longer panics either. (#86)
- Wayland: a dialog opened over another one is now transient for that one, not
  for the main window, so it opens over it. (#85)
- Wayland: keys typed into the window beneath an open dialog no longer reach
  the dialog, where the compositor lets that window take the keyboard. (#85)
- `Painter::display_dpi` answers on X11, off RandR, so `examples/credit_card`
  draws a card at its real 85.60 mm there. (#84)
- X11: keys typed into the window beneath an open dialog no longer reach the
  dialog, where the window manager lets that window take the keyboard. (#84)
- The Wayland backend draws the UI at the size the other backends do. It laid
  its widgets out in raw surface coordinates, so the 96→72 dpi alignment (see
  "How big a logical pixel is") was missing there and a window came out a third
  smaller than the same program under X11. The scale now follows the factor the
  compositor presents the surface at, and a window keeps its logical size when
  that moves. (#76)
- `App::with_ui_scale`, `SAUDADE_UI_SCALE` and `SAUDADE_UI_DPI` work on
  Wayland, having been silently ignored there. (#76)
- Wayland windows are rasterized at the scale they are presented at, through
  `wp_viewporter`, rather than at the integer buffer scale above it: a display
  presented at 125% is drawn at 1.667x and goes to the glass 1:1, instead of
  being drawn at 2.667x for the compositor to rescale by 0.625 — which undid
  the painter's snapping, the grid every edge landed on no longer being the
  panel's. Compositors without the protocol keep the integer path. (#76)
- `Painter::display_dpi` answers on Wayland, off the physical size and current
  mode `wl_output` reports, so `examples/credit_card` draws a card at its real
  85.60 mm there rather than falling back to a nominal 72 logical pixels to the
  inch. (#76)
- Windows: opening a menu or dropdown no longer deactivates the window it drops
  from, and sharing that window in a video call now shows its open menus and
  dropdowns. A popup is now an owned `WS_POPUP` window that never activates,
  like a native menu, instead of an application window of its own. (#71)
- macOS: opening a menu or dropdown no longer takes the keyboard from the
  window it drops from, whose title bar stays active; an open one moves along
  with that window; and sharing that window in a video call now shows it. A
  popup is now a child window of that window that never becomes key, like a
  native menu, instead of a window of its own lying on top: the window server
  carries it along, and ScreenCaptureKit's single-window capture, which Chrome
  shares a window with, takes it in. A click on that window's title bar closes
  it. (#77)
- Windows: a menu or dropdown opened from a window on a display of another
  scale than the primary one is no longer cut off at its right and bottom
  edges. (#73)
- Windows: a click is no longer ignored when the pointer has just come back
  into a window at the very spot it left it — after a menu that opened under
  the pointer closes again, for instance. (#74)
- `examples/scaling` opens its slider at the scale the window is really drawn
  at. It read that once, on the first paint — which on Wayland comes before the
  compositor has reported a scale at all. (#76)
- The `circle_drawer` example's right-click menu now takes the keyboard:
  Escape, the arrow keys and Enter did nothing. `ContextMenu`'s docs now say
  that a widget owning one forwards `accepts_accelerators` to it too. (#75)
- Menus, dropdown lists and context menus no longer show a strip of window
  background along their right and bottom edges, or a square of it out over the
  desktop when they hang off their window. Popup windows are now transparent
  where the menu doesn't cover them on macOS, Windows and Wayland. X11 still
  repaints the app underneath, now up to the popup's edge. (#52)
- Windows: the window beneath an open dialog can no longer be activated while
  the keys typed into it went to the dialog. It is disabled for as long as the
  dialog is open, as the owner of a native modal dialog is, so the keyboard and
  the active title bar stay with the dialog, and a click on that window closes a
  dropdown open in the dialog. (#82)
- With a dialog open over another one, Escape or the close button of the one
  on top closes just that one, rather than both. A `Modal` now consumes the
  Escape it closes on, and a key still held as a window takes the keyboard is
  no longer taken for a fresh press there (Windows, X11). (#83)

## [0.7.0] - 2026-10-24

### Added

- Fullscreen windows! `EventCtx::set_fullscreen` makes the main window fill
  the display it is on — borderless, over the title bar and the taskbar, menu
  bar or panels — or puts it back where it was, at the size it had;
  `toggle_fullscreen` flips it, and `is_fullscreen` reports the current state,
  including a switch the user made through the platform. The new size arrives
  through `layout` like any resize. `WindowConfig::fullscreen` opens a window
  fullscreen. Windows and X11 switch in place, macOS moves the window into its
  own fullscreen space, and on Wayland saudade restores the windowed size the
  compositor needn't suggest. (#62)
- `WindowConfig::icon(SvgImage)` gives a program the icon the desktop shows for
  it. One `include_svg!` mark goes to every place that wants one: the Windows
  title bar (`ICON_SMALL`) and taskbar / Alt-Tab switcher (`ICON_BIG`), both
  rasterized at the window's own DPI, so a 150% display gets a 24-pixel icon
  drawn as 24 pixels rather than a 16-pixel one stretched; `_NET_WM_ICON` on
  X11; `xdg_toplevel_icon_v1` on Wayland, at the sizes the compositor asks for
  (with a 16→128 ladder for compositors that name none, and nothing at all for
  those without the protocol, where the app_id's desktop-entry file is the only
  icon there is); and the dock tile on macOS, whose windows have no icon of
  their own. Dialog windows get it too, so one doesn't sit beside the main
  window wearing the system default. Vectors rather than a bitmap precisely
  because that list spans 16 px to 512: every size is rasterized from the
  geometry, so none of them is a resample. `SvgImage::rasterize_rgba(size)`
  is that rasterization on its own, for anything else that wants an image
  rather than a draw call. (#56)
- Function keys. `NamedKey` gains `F1` to `F24`, which every backend now
  reports as `KeyDown` / `KeyUp` instead of dropping them, and accelerators
  take them like any other key: `with_accel("F5")`, `"Shift+F5"`,
  `"Ctrl+F1"`, labelled the same way in the menu. `Accel::new` builds a
  chord without the command modifier, such as F5 alone. A `match` over
  `NamedKey` without a catch-all arm needs the new variants. (#63)
- `Button::with_icon` leads a push button's label with a compile-time-baked
  `SvgImage`, or shows the icon alone when the label is empty. The icon is
  drawn tinted in the label's color, so it engraves along with the label on a
  disabled button. (#61)
- Two overrides of the scale a window draws at: `SAUDADE_UI_SCALE`, and
  `App::with_ui_scale`, set it outright, and `SAUDADE_UI_DPI` moves the
  reference density every scale is derived against (72 dpi, see _Changed_).
  Both variables accept `auto` and win over the program's own choice, so a UI
  can be tried at another size without a rebuild. The Wayland backend
  implements neither: it renders at the integer buffer scale the compositor
  asks for. (#53)
- `Painter::crisp(rect, |p, frame| …)` runs a frame recipe in device pixels,
  against a `Frame` (`depth`, `ring`, `inside`) that scales and rounds each
  boundary on the way to the buffer — the mechanism behind the crisp-chrome
  fix under _Fixed_, for custom chrome. `Painter::chrome_unit` is the scale
  rounded to a whole pixel, for a lone thin line. `Painter::draw_resampled`
  renders content at a scale of its own and area-averages it into a fixed
  on-screen box, which is what a DPI preview pane wants from a slider. (#53)
- Merged widget frames. Two widgets that share a border, such as a list or
  editor field and its scrollbar, now draw it as one line on HiDPI screens
  instead of two lines a device pixel apart. A frame marks the shared edge as
  merged (`Merged`, `Painter::crisp_merged`, merged variants of the frame
  primitives, and `Painter::push_clip_frame` to clip to the frame's interior).
  `List`, `TextEditor` and the scrollbar thumb use it. (#54)
- `Painter::display_dpi`, the display's physical density where the display
  reports its size (macOS and Windows). (#54)
- `Checkbox::set_rect` moves a checkbox after construction, as `Slider`,
  `Dropdown`, `ProgressBar` and `ScrollBar` already allow — for a layout that
  reflows, e.g. a control pinned to the bottom edge of a resizable window.
  (#53)
- Two examples: `fonts`, a specimen sheet of every font face at a range of
  sizes, and `credit_card`, which draws a bank card at its real size using
  `Painter::display_dpi`. (#54)
- Screenshots of several windows at once: `mock::Desktop` arranges framed
  windows (`MockBackend::place_window`) and open dialogs
  (`MockBackend::place_dialog`) on one desktop, and `WindowChrome::inactive`
  draws a window without the focus. (#65)
- The README shows a screenshot of every example, rendered by the new
  `screenshots` example. (#65)

### Changed

- A logical pixel now targets 72 dpi rather than 96, whatever resolution or
  density the display runs at. That is closer to the screens the Windows 3.1
  metrics were designed for. Windows, X11 and macOS now draw at 4/3 of the
  scale factor they report: 1.333x at 100%, 2x at 150%, 2.667x on a Retina
  Mac. `SAUDADE_UI_DPI=96` restores the old size. Wayland, which renders at
  the compositor's integer buffer scale, is unaffected. (#54)
- Fonts and widgets are adapted to the new size. The theme's `font_size`
  drops from 13 to 11. Push buttons set their labels in bold
  (`Theme::button_style`, drawn with the new `Painter::text_centered_styled`).
  Chrome lines and bevels are a whole number of device pixels thick at every
  scale (`Frame::bevel_ring`). A `List`'s selection band spans the full field
  width. (#54)
- Rounded corners and bevel corners look better at high scales. From 1.75x,
  push buttons and slider thumbs round their corners along a real curve.
  Before, the 1.0x design's missing corner pixel was enlarged into a square
  notch. Below 1.75x the corners are unchanged. Where a bevel's light and dark
  sides meet, at the top-right and bottom-left, they now split the corner
  along a diagonal. Before, the dark side took the whole corner, which looked
  like a staircase from 1.5x up. A `Dropdown`'s arrow button now uses the
  scrollbar arrows' square-cornered chrome instead of a push button's. Custom
  chrome can draw the same shapes with `Frame::rounded_band`,
  `Painter::fill_rounded_band`, `Painter::fill_ring_near` and
  `Painter::fill_ring_far`. (#58)
- The folder icon in `FileDialog` and the `filer` example is slightly
  improved. (#55)

### Removed

- `Painter::wants_1x_crispness`, whose `[0.9, 1.5)` range described a narrower
  fix than the one that replaced it: `Painter::crisp` is unconditional, so a
  widget no longer branches on the scale at all. Custom chrome that gated a
  `Painter::physical` pass on it becomes one `crisp` call. (#53)

### Fixed

- Dragging a window between two Windows displays of different densities no
  longer resizes it in a loop until the app crashes. winit 0.30 sends a window
  back to the display it is leaving whenever the density changes mid-move
  (rust-windowing/winit#4600, fixed on winit `master` but in no 0.30 release),
  and resizing the window from inside the scale change — as the runtime did —
  turned that into a runaway in which every round trip grew it by the ratio
  between the displays, until softbuffer could no longer allocate its surface.
  The runtime now hands its size to winit with the event instead, and places
  the window at the rect Windows suggests before winit gets to place it. A
  crossing is now one scale change each way, whether the window is dragged or
  moved with Win+Shift+Arrow, and a maximized window stays maximized. (#57)
- A dialog that opens on a display of another density than the main window's
  is now drawn at that display's scale. `Painter::system_scale` and
  `Painter::display_dpi` report the dialog's own display while it paints. (#60)
- Button frames, bevels, focus rings and etched dividers are crisp at a
  fractional scale. Each chrome line used to snap on its own, from its own
  position in the window: at 2.33x a frame came out heavier along one edge than
  the opposite one and different again on the button beside it, and a dotted
  focus ring degenerated into a smear of two- and three-pixel dots. Every frame
  primitive — `stroke_rect`, `raised_bevel`, `sunken_bevel`, `button`,
  `light_button`, `focus_rect`, `etched_h_line` — now draws in device pixels off
  a `Frame` that rounds each boundary's _depth_ rather than each line's
  thickness, so a ring is the same thickness on all four sides and the same on
  every widget at that scale, and nothing accumulates. Chrome at 1.0x, below
  1.5x and at integer scales is byte-for-byte unchanged; 1.5x moves, and so does
  `etched_h_line` below it, it having had no crisp pass before. (#53)
- The mouse wheel and trackpad scroll inside dialogs again, such as the file
  list of a `FileDialog`. On Windows, macOS and X11, wheel events over a
  dialog's window were dropped. Wayland was unaffected. (#64)

## [0.6.1] - 2026-08-25

### Fixed

- Walking a `MenuBar` from one menu to the next — the Left / Right cursor keys,
  or the pointer dragged across the labels with the button held — no longer
  closes the menu on the first step. A menu moving along the bar asks for a
  popup window at a new anchor, and that used to tear the open window down and
  build another one: the keyboard went back to the main window in between, and
  0.6.0's new "a menu folds away when the focus leaves it" rule could not tell
  that apart from the user clicking outside. The window is now moved and
  resized in place instead, so the walk never gives the focus up at all.
- Raised the `winit` floor to 0.30.12 so a macOS build cannot resolve a version
  that aborts on startup. Earlier 0.30.x releases leave
  `objc2/relax-sign-encoding` off, and on macOS 26 `NSScreen.screens` hands back
  a Swift-native array whose `countByEnumeratingWithState:` returns `Int` where
  objc2-foundation declares `NSUInteger`; objc2 0.5's debug-only encoding check
  turns that mismatch into a panic inside winit's `extern "C"` app delegate,
  which cannot unwind, so a debug binary died with `SIGABRT` before showing a
  window. The Core Text font path added in 0.6.0 is what pulls the Swift-backed
  AppKit machinery into the process, so 0.6.0 is where a stale lockfile started
  to bite.

## [0.6.0] - 2026-08-25

### Added

- `ContextMenu` — a right-click menu, anchored at a point rather than hanging
  off a bar label. It is the same panel a `MenuBar` drops open, built from the
  same `MenuItem`s and drawn by the same code, so mnemonics, accelerator hints,
  checkmarks, separators and `with_enabled` predicates all behave identically,
  and it gets its own borderless window so it is never clipped by the widget it
  belongs to — a menu right-clicked near a window border hangs off the edge
  rather than being folded back inside it. What bounds it is the _screen_: the
  panel flips rather than crossing an edge of the display, and a menu taller
  than the display is capped to it and scrolls — with the wheel, the arrow keys,
  or a click on either end's arrow. Items are usually built per opening
  (`set_items` then `open_at`); `open_within` bounds the panel by a rect of the
  caller's choosing instead. Apps that had hand-rolled a context menu can drop
  it; the `circle_drawer` example did. (#47)
- On macOS the _system_ fonts now come from Core Text rather than from a font
  file picked out of a database. `Font::load_sans` and `load_monospace` ask for
  the interface font and the user's fixed-pitch font by role, `load_serif` by
  family name, and glyphs are rasterized by the same text stack every other app
  on the desktop draws with. Three things follow: San Francisco can finally be
  emphasized (Core Text instantiates the weight axis a font database cannot see,
  so a heading is a real bold rather than a fallback to regular); text is
  antialiased the way the rest of the desktop is; and a character the interface
  font has no glyph for — an emoji, a CJK ideograph — is drawn by whichever
  installed face does have it instead of silently dropped.

  Fonts an app supplies as bytes (`Font::from_sans_bytes` and the
  `with_*_bytes` builders) stay on the portable fontdue path on every platform,
  so a bundled face renders identically everywhere and snapshot tests are
  unaffected.

  The DPI arrives as a scale matrix rather than as a bigger point size. macOS
  re-picks San Francisco's optical variant on every size change, so asking for a
  26-pixel font on a Retina screen would quietly switch a 13-point label to
  display metrics — around 10% narrower than the same app on a 1x screen. Asking
  instead for 13 points magnified 2x keeps the variant a native app would use,
  keeps advances exactly proportional to the DPI, and keeps a layout the same on
  every display. (#48)

- `Widget::paints_own_background` lets a root widget tell the runtime it fills
  every pixel of its own bounds. The window background pattern is then laid
  down only in the letterbox around those bounds instead of across the whole
  surface, where the widget tree would immediately cover it again. `Container`
  answers yes when it was given a background color; anything else has to opt in
  (and must mean it — the skipped pixels keep whatever the surface buffer held,
  which on most platforms is neither the last frame nor blank). (#49)
- `Painter::screen_area` tells a widget where the display is, in the root
  widget's own coordinates — what a widget placing its own top-level window
  needs, since a popup is not bounded by the app's window and the display is the
  only thing that is. It excludes the space the desktop reserves for itself
  (on macOS the menu bar and the Dock, via `NSScreen.visibleFrame`; X11 and
  Windows report no reservation, which winit does not surface). The runtime works
  it out once per window move / resize / DPI change rather than per frame.
  `MockBackend::with_screen_area` fakes one so the placement is testable
  offscreen; an ordinary offscreen render reports `None`, meaning unbounded.
  (#47)

### Changed

- The candidate font families are now chosen per platform, each chain leading
  with the host's own UI font so an app looks like it belongs on the desktop it
  was opened on: Segoe UI / Tahoma / MS Sans Serif on Windows, the San Francisco
  lineage down through Helvetica Neue and Lucida Grande on macOS, Cantarell /
  Ubuntu / Noto Sans on everything else, each ending in the near-universal
  DejaVu and Liberation faces. Previously one Windows-flavored list served every
  platform, which on macOS meant the Microsoft faces bundled in
  `/System/Library/Fonts/Supplemental` rather than anything Apple ships.
  A variable-weight system font (macOS's San Francisco) offers no bold face to
  load, so it is listed first but passed over until it can carry emphasis — see
  the bold-preference rule above. (#48)
- The arrow glyphs on the scrollbar's end buttons grew from a 5×3 triangle to
  the classic 7×4 one, so they read as arrows rather than as specks — at 1.0x
  the mark is now four rows deep and spans most of the 16px button. We're now
  way closer to the Windows 95 style regarding the button's content—but that's
  fine as the scrollbar thiumb itself is also not 100% resembling the 3.1 style.
  Nothing around them moved: the buttons, the track and the thumb keep their
  metrics, and the wider triangle is still centered in the button at every
  scale. (#51)
- `Painter::fill_pattern` no longer walks the window pixel by pixel. Every
  background pattern repeats after a handful of rows, so only the first period
  is computed and the rest of the surface is filled by copying whole rows —
  around 9x faster on a 2x HiDPI window (2.75 ms → 0.32 ms for 1800×1240),
  which had made the backdrop cost more per frame than the entire widget tree.
  The output is unchanged, pixel for pixel, at every scale and origin. (#49)

### Fixed

- A menu or dropdown now folds away when the keyboard moves out of it: clicking
  the window's title bar (on the way to dragging it), switching to another app,
  or activating another window of this one. A menu is a modal gesture belonging
  to the click that opened it, and every desktop's own menus end it there. Only
  a `PopupKind::Popup` is treated as transient — a dialog window stays put — and
  the dismissal goes through Escape, which the widget owning the popup consumes,
  so a dropdown open inside a dialog closes without taking the dialog with it.
  X11 popups are override-redirect and never hold focus, so nothing there
  changes. (#47)
- On macOS a popup window — every `MenuBar` drop-down, `Dropdown` list and
  `ContextMenu` panel — no longer arrives with the system's window chrome around
  it. `NSWindow`'s drop shadow is off, so the soft grey halo that read as a
  second, blurry frame outside the popup's black border is gone; and its
  `animationBehavior` is `None`, so a menu is on screen the instant it is asked
  for instead of fading in. Real dialog windows (`PopupKind::Dialog`) keep both.
  (#47)
- Bold and italic text now actually renders in the host's bold and italic
  faces. Two things stood in the way. A font _collection_ (`.ttc`) packs
  several faces into one file and fontdb reports which one it matched, but that
  index was dropped on the way to fontdue, so every emphasis face of a
  collection — which on macOS is most of them, Helvetica included — rasterized
  as its regular face. And the family search took the first candidate with a
  usable regular face, even when that family shipped no bold at all: on macOS
  that is Microsoft Sans Serif, one line above Tahoma, which does have a real
  bold. The family chain now prefers a family that can do bold, falling back to
  a regular-only one only when no candidate offers better. (#48)
- `ScrollBar` now honors its `line_step` when scrolled by wheel or trackpad,
  not just by the arrow buttons. A line has always been `line_step` document
  units everywhere else in the bar; the wheel path added raw line counts to
  `value`, so a bar whose unit is a _pixel_ of content — the shape a pane with
  unequal row heights needs — crept a single pixel per line instead of a row.
  The sub-step remainder is now banked in document units too, so a
  high-resolution trackpad still moves such a bar smoothly rather than a whole
  row at a time. Bars that count rows (`line_step` left at its default 1) are
  unaffected. (#50)

## [0.5.0] - 2026-06-10

### Added

- Menu items can be disabled. `MenuItem::with_enabled` attaches a predicate
  that is evaluated live on every paint and every attempt to fire, so a menu
  built once tracks changing application state (typically read through an
  `Rc<RefCell<…>>`). A disabled item renders greyed, shows no hover band, is
  skipped by arrow-key navigation and mnemonics, and never fires — by mouse,
  keyboard, or accelerator. (#46)
- Menu items can show a checkmark. `MenuItem::with_checked` attaches a
  predicate, also read live each paint, that draws a tick in the item's left
  gutter while true — for toggles and radio-style groups. The glyph is the
  same one `Checkbox` uses, tinted to the item's current text color, and it
  rides inside the existing label inset, so the layout never shifts between
  checked and unchecked. The mark is display-only: a checked item still fires
  its callback normally when picked. (#46)
- Menu accelerators are now live, not just decorative. `MenuItem::with_accel`
  takes the new `Accel` type (or its conventional string form: `"Ctrl+R"`,
  `"Ctrl+Shift+Enter"`), and pressing a matching chord while the bar is closed
  fires the item directly. `Accel` names its modifiers as platform-independent
  _roles_ (`AccelMods`): `Accel::primary('r')` means ⌘R on macOS and Ctrl+R
  everywhere else, resolved through a `ModifierScheme` both when matching
  input and when rendering the right-aligned hint. The scheme defaults to the
  build platform's; `MenuBar::with_scheme` pins it, e.g. for snapshot tests
  that must not drift between hosts. A chord whose only matches are disabled
  items falls through unconsumed, keeping its ordinary meaning in the focused
  widget (Ctrl+Left stays word-jump in an editor); while a menu is open it owns
  the keyboard, so chords wait. Breaking: `MenuItem::Action`'s `accel` field is
  now `Option<Accel>` instead of `Option<String>` — `with_accel("Ctrl+R")`
  call sites keep compiling via `From<&str>`, which panics on a malformed
  chord so a typo fails loudly at first use. (#46)
- Text can now be drawn in three font families — **sans-serif**, **serif**, and
  **monospace** — each in **bold**, _italic_, and **_bold-italic_**, all using
  the host's real installed faces rather than a synthesized smear or shear of the
  regular one. Two new enums name the axes: `FontFamily` (`Sans` / `Serif` /
  `Mono`) and `FontStyle` (`Regular` / `Bold` / `Italic` / `BoldItalic`). Draw
  with `Painter::text_styled(.., family, style)` and measure with
  `Painter::measure_text_styled(.., family, style)`; the existing `text` /
  `measure_text` stay sans-serif regular, so nothing already on screen moves. (#44)
- `Font::load_sans` (renamed from `load_system`), `Font::load_serif`, and
  `Font::load_monospace` load the three families, walking — for the serif — the
  classic Win 3.1 / Office serif families (Times New Roman, Georgia, …) down to
  modern Linux replacements. Each loader now also loads the bold, italic, and
  bold-italic faces of the chosen family alongside the regular one. Because real
  bold / italic / serif faces carry their own advance widths, measuring in the
  same family and style the text is drawn keeps word-wrap pixel-accurate. A
  family the host ships without a given face falls back to the nearest _real_
  face it does have (ultimately the regular face), and the loader verifies
  fontdb's match actually carries the requested weight/slant so a regular face is
  never passed off as bold or italic. (#44)
- For deterministic, font-bundling snapshot tests, `Font::from_sans_bytes`
  (renamed from `from_bytes`) gains `with_bold_bytes`, `with_italic_bytes`, and
  `with_bold_italic_bytes` builders to attach the emphasis faces from in-memory
  buffers, and `MockBackend` gains `with_serif_font` alongside `with_sans_font`
  (renamed from `with_font`) / `with_mono_font`.
- `Painter::blit_argb` blits a block of pre-composited, opaque ARGB pixels in
  one call — the bulk path for drawing a decoded or composed image, where a
  grid of per-pixel `pixel()` calls is the bottleneck. Each source pixel still
  snaps to the same physical block `pixel()` would produce and the physical
  clip rect is honored, but the logical→physical snap runs once per row and
  column instead of twice per pixel and the clip is resolved once for the whole
  blit. Alpha is ignored: the source is assumed already flattened to opaque, so
  no per-pixel blending happens. (#45)

### Changed

- **Breaking:** `Painter::new` and `Painter::with_popup_anchor` now take a single
  `FontSet { sans, serif, mono }` in place of the two separate `Option<&Font>`
  arguments. A backend builds one `FontSet` from the fonts it owns; offscreen
  painters with no text pass `FontSet::default()`. This replaces three
  same-typed positional font arguments (easy to transpose) with one named bundle
  and makes room for the serif family. (#44)
- **Breaking renames:** `Font::load_system` → `Font::load_sans`,
  `Font::from_bytes` → `Font::from_sans_bytes`, and `MockBackend::with_font` →
  `MockBackend::with_sans_font`, so each name states the family it loads. (#44)
- **Breaking:** the monospace-specific painter methods `mono_text`,
  `measure_mono_text`, and `mono_cumulative_widths` are removed in favor of the
  general family+style API: draw with `text_styled(.., FontFamily::Mono,
FontStyle::Regular)`, measure with `measure_text_styled(.., FontFamily::Mono,
FontStyle::Regular)`, and get caret offsets with the new
  `Painter::cumulative_widths(text, size, family, style)`. `Font::cumulative_widths`
  likewise gains a `FontStyle` argument. (#44)

### Fixed

- `TextEditor` and `List` no longer jump their scroll position back to the
  caret / selected row when the window merely gains or loses focus. Their
  `layout` re-synced the scrollbar range _and_ scrolled the caret/selection into
  view, but a layout pass also fires for reasons unrelated to editing — on
  Wayland the compositor sends a `configure` (hence a relayout) on every
  activation change — so a wheel-scrolled view snapped back the instant focus
  changed (visible in the `notepad` example as the caret jumping to the first
  line). `layout` now only re-clamps the scroll range to the new viewport;
  edits, keyboard navigation, and selection changes still scroll the
  caret/selection into view as before. (#43)

## [0.4.0] - 2026-06-08

### Added

- `ScrollBar` arrow buttons now behave like real push buttons. Clicking one
  sinks it — a single dark top/left shadow line, no highlight, the arrow glyph
  nudged 1px down-right — and _holding_ it auto-repeats the line-step scroll at
  a keyboard-style cadence (a ~300ms initial delay, then every 50ms) for as long
  as the button stays pressed with the pointer over it; sliding off pauses the
  repeat and pops the button back out, sliding back resumes it. (#41)
- `EventCtx::request_tick` asks the runtime to deliver another `Event::Tick`
  without any ancestor having to forward the request — the _push_ counterpart to
  `Widget::wants_ticks`. Like `request_paint`, it rides the shared `EventCtx`
  straight back to the runtime, so a widget buried under custom wrapper widgets
  can drive a transient animation on its own. It is one-shot: a widget that
  needs a stream re-requests on each tick. The scrollbar's hold-to-repeat uses
  it, which is why it works even inside a wrapper that doesn't forward
  `wants_ticks` (such as the `filer` example's `FileBrowser`). (#41)
- `FocusLabel` is a caption that carries a keyboard mnemonic and moves focus to
  the field beside it. Mark the accelerator with `&` exactly like a menu label
  (`"Last &name:"` underlines the **n** and binds **Alt+N**); pressing it
  transfers focus to the next focusable widget added to the same parent — the
  classic "buddy label" convention. The accelerator reaches the label even while
  a sibling holds focus, via a new `EventCtx::request_focus_next` request that
  `Container`, `Column`, and `Row` resolve. See the new `focus_form` example.
  (#39)
- `MockBackend::render_framed` now paints the window background pattern behind
  the content for regular (resizable / fixed) windows, matching the live
  backend's main surface; dialogs stay plain, as they do on screen. The pattern
  defaults to the live default (a `superlight` forward-diagonal hatch) and is
  overridable with the new `MockBackend::with_background_pattern`. (#38)
- `List` gained optional multi-selection, off by default so existing
  single-selection lists are unchanged. Enable it with `List::with_multi_select`
  / `set_multi_select`: Ctrl/Cmd+click toggles a row, Shift+click and Shift+Arrow
  select a contiguous range, and `selected_indices` / `set_selected_indices` read
  and set the whole set. A plain press on an already-selected row defers
  collapsing the selection until release, so a wrapper can drag the whole group
  out — the `picker` and `filer` examples now do. To carry the click modifiers,
  `Event::PointerDown` and `Event::PointerUp` now include a `modifiers` field.
  (#37)
- Widgets can request the mouse-pointer shape while handling a pointer event
  via `EventCtx::set_cursor`, choosing from the new `Cursor` enum (arrow, hand,
  I-beam, resize handles, …). The runtime applies it after each move on both
  backends (`wp_cursor_shape` on Wayland, `CursorIcon` on X11/Windows/macOS) and
  falls back to the arrow when no widget asks. `TextInput` / `TextEditor` show
  the I-beam over their text; every other widget keeps the default arrow. (#42)
- `WindowConfig::min_size` sets the smallest inner size a resizable window may
  be dragged to (in logical pixels). The window manager enforces the bound, so
  layouts never see sizes below it. (#36)

### Fixed

- On Wayland, the mouse pointer could keep a stale shape when entering a window
  or surface. Wayland leaves the pointer image undefined on `wl_pointer.enter`
  and makes the client set it, but the runtime deduplicated against the last
  shape it had shown and so skipped re-establishing the arrow on entry. It now
  forces the cursor shape on every enter (plain motion still dedups). (#42)
- On X11, dragging a `ScrollBar` / `Slider` thumb (or any captured press) no
  longer stops the moment the pointer leaves the window. winit reports the
  cursor crossing the window edge as a `CursorLeft` even while X11's implicit
  pointer grab keeps motion flowing during a held button, so the runtime took it
  for a real leave and ended the drag. It now ignores that leave while a button
  is held and a widget is capturing the pointer, so the drag keeps tracking
  up/down motion until release — matching the Wayland backend, whose compositor
  sends no leave during its implicit grab. (#40)

## [0.3.0] - 2026-06-07

### Fixed

- The `filer` example no longer confuses scrolling with dragging a file out.
  The drag-out gesture armed on a press anywhere inside the list bounds — which
  include the scrollbar pinned to the right edge — so grabbing the thumb both
  scrolled and armed a drag, and the drag won on the next move (yanking a file
  out instead of scrolling). It now yields the scrollbar strip via the new
  `List::scrollbar_hit`. Relatedly, `ScrollBar` and `Slider` now end an
  in-progress thumb drag on `PointerLeave`: with no OS pointer grab, a drag
  interrupted by the pointer leaving the window (as an outbound drag-and-drop
  does by revoking pointer focus) left a stale drag flag set, so the thumb
  chased the cursor when it returned. (#35)
- `TextEditor` is no longer pathologically slow to repaint with large or
  long-lined documents. Each frame rebuilt every visible row's caret-offset
  table by re-measuring every prefix of the line (O(n²)) and re-rasterized every
  glyph from scratch — including ones scrolled off the right edge — and the
  runtime repaints the whole tree on every scroll notch and resize step. The
  font now caches rasterized glyphs (in a bounded LRU) and per-glyph advances,
  the caret table is built in one O(n) pass over those advances, and
  `Font::draw_phys` stops at the clip's right edge. Output is snapshot-identical;
  the worst case is ~100× faster. (#34)
- `include_svg!` now maps every contour through its `abs_transform` (the full
  ancestor chain, viewBox→viewport origin offset and scale included), while still
  framing the baked image by the SVG's declared viewport (the box resvg renders
  into). This fixes SVGs that previously baked mis-scaled or off-frame — a viewBox
  with a non-zero origin or an `<svg>` whose width/height differ from the viewBox
  — without disturbing artwork that is deliberately padded inside its viewBox
  (the scrollbar, dropdown, dialog, and checkbox marks). (#27, #31)
- Firing a menu item by its keyboard mnemonic no longer leaks the letter into
  whatever the item opens. Picking File → Open with Alt+F, O previously typed an
  "o" into the dialog's freshly focused File name field; the menu now swallows
  the keystroke through its release. (#30)

### Added

- `FileDialog`: a modern, single-pane Open / Save file picker (built on `Modal`)
  with the current path along the top, one combined list of folders and files,
  a "File name" field, and a "File types" filter dropdown — the flat layout
  modern KDE / Windows pickers use. Section labels carry Alt+L / Alt+N / Alt+T
  accelerators. Glob-based `FileFilter`s drive the filter. The `notepad` example
  now uses it for File → Open and File → Save As. (#26)
- Window-chrome screenshots: `MockBackend::render_framed` wraps a rendered
  client area in Canoe's default desktop style — a teal background, a soft drop
  shadow, a navy active title bar, and a window frame. Choose the frame via
  `WindowChrome::resizable` / `fixed` / `dialog` (`WindowFrame`), which mirror
  Canoe's three window paints and differ in their window controls and border;
  `with_desktop_background` / `with_margin` tweak the backdrop. Windows are
  always drawn active. See the new `chrome` example. (#33)
- `include_svg!` now honors `clip-path`: clip regions are intersected with the
  drawn geometry at build time (via `i_overlay`), so clipped artwork bakes
  correctly instead of being dropped. `i_overlay` is a compile-time-only
  dependency of `saudade-macros` and never reaches a shipped binary. (#27)
- `include_svg!` takes an optional `crop` argument —
  `include_svg!("logo.svg", crop)` — that frames the baked image by the tight
  bounding box of the drawn geometry instead of the SVG's declared viewport,
  dropping any padding so the mark fills its target rect. The default is still
  viewport framing (matching resvg). (#31)
- `include_svg!` now approximates linear and radial gradient paint instead of
  dropping it: each gradient bakes into a stack of flat-color bands (strips for
  linear, nested disks for radial) clipped to the painted shape. Gradient fills
  and strokes are no longer reported as unsupported. (#27)
- File drag-and-drop: drop files from the OS onto a window. New `Event::DragEnter`
  / `DragMove` / `DragLeave` / `Drop` events carry a `DragData` of file paths,
  and a drop target opts in by calling `EventCtx::accept_drop()` while handling
  `DragEnter` / `DragMove`. Works on macOS, Windows, X11, and Wayland. See the
  `dnd` example. (#23)
- Dragging files _out_ of a window (drag source), Wayland only:
  `EventCtx::start_drag()` begins an OS `text/uri-list` drag from a widget's
  press-and-drag gesture, with an icon that follows the cursor and shows a green
  checkmark over a target that accepts the drop or a red cross elsewhere. The
  winit backends (macOS, Windows, X11) expose no API to initiate a drag, so it
  is a no-op there. See the `filer` example. (#23)
- `Dropdown` popups now scroll: a list longer than 12 rows caps the popup height
  and grows a vertical scrollbar — mouse wheel, draggable thumb, Page Up/Down,
  and scroll-the-selection-into-view all work — so a long list (e.g. the full
  set of keyboard layouts) stays usable instead of opening a popup taller than
  the screen. (#28)
- `ScrollBar::end_drag()` to abandon an in-progress thumb drag, for hosts that
  can be torn down mid-drag (such as a dropdown popup that closes on focus
  loss). (#28)
- `ListItem::with_svg_icon`: list rows can now show a compile-time-baked
  `SvgImage` (from `include_svg!`), drawn crisply at any DPI, alongside the
  existing raster `ListIcon`. (#32)
- `EventCtx::swallow_key_until_release()`: a handler that fully acts on a key
  press can ask the runtime to discard the rest of it — the trailing `Char`,
  autorepeat, and the release. (#30)
- `Painter::light_button()` (a lighter chrome frame: square outline, single
  top/left highlight, 2px bottom/right shadow) and `Painter::fill_checker()` (a
  two-tone DPI-aware checkerboard fill). (#29)

### Changed

- The folder / file / up-arrow icons in the file dialog and the `filer` example
  are now real SVG assets (`assets/icons/*.svg`) baked via `include_svg!` and
  shared between the two, instead of hand-coded pixel buffers. (#32)
- `ScrollBar` chrome now matches Win 3.1 more closely: the arrow buttons and
  thumb use the lighter `light_button` frame (square outline, one highlight line
  instead of two), the track gains a thin black outline that collapses into the
  button/thumb frames where they meet, the arrow glyphs sit centered on the
  button face with the classic margin instead of filling it edge to edge, and
  the empty track shows the classic black-on-gray "newsprint"
  checkerboard instead of a flat gray fill. (#29)
- Adjacent `ScrollBar` outlines no longer double up into a 2px band where they
  meet — each shared edge collapses to a single 1px line: a thumb slid flush
  against an arrow button shares that button's edge, and a scrollbar embedded in
  a `List` or `TextEditor` shares its outer edge with the field's border. (#29)

## [0.2.0] - 2026-06-06

### Added

- Compile-time SVG support: the `include_svg!` macro bakes an SVG into
  flattened polygons at build time and expands to a `const SvgImage`, so no SVG
  parser is linked into the binary. The parsing weight (usvg + kurbo) is
  confined to the new `saudade-macros` proc-macro crate and runs only at compile
  time. (#22)
- `Modal::on_cancel()` to run a handler when a modal is dismissed; `App` now
  also invokes `on_cancel()` for top-level windows. (#18, #19)
- `Container::layout()` for custom child layout. (#17)
- Nested popups — a popup opened from within another popup. (#11)
- Painting at physical size, with a dedicated code path for crisper rendering at
  1.25× scale. (#13)
- The system scale factor is now readable on Wayland. (#16)

### Changed

- Reworked the dialog architecture. (#21)
- Refreshed checkbox and dropdown styling. (#24, #25)

### Fixed

- Buttons now activate on key release rather than on key press. (#14)
- Corrected button autorepeat behavior. (#20)
- FreeBSD: load fonts from `/usr/local/share/fonts`. (#12)

## [0.1.0] - 2026-06-01

Initial release.

<!-- next-url -->
[Unreleased]: https://github.com/roblillack/saudade/compare/v0.10.0...HEAD
[0.10.0]: https://github.com/roblillack/saudade/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/roblillack/saudade/compare/v0.8.2...v0.9.0
[0.8.2]: https://github.com/roblillack/saudade/compare/v0.8.1...v0.8.2
[0.8.1]: https://github.com/roblillack/saudade/compare/v0.8.0...v0.8.1
[0.8.0]: https://github.com/roblillack/saudade/compare/v0.7.0...v0.8.0

[0.7.0]: https://github.com/roblillack/saudade/compare/v0.6.1...v0.7.0
[0.6.1]: https://github.com/roblillack/saudade/compare/v0.6.0...v0.6.1
[0.6.0]: https://github.com/roblillack/saudade/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/roblillack/saudade/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/roblillack/saudade/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/roblillack/saudade/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/roblillack/saudade/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/roblillack/saudade/releases/tag/v0.1.0
