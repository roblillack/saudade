//! Two-way [`Shared`] model bindings for standard input widgets.
//!
//! Each widget's `bind` method initializes the control from a [`Shared<M>`],
//! writes user edits back into the model, and refreshes the control whenever
//! another widget updates the model — skipping refreshes while a text/number
//! field holds focus or a slider is being dragged so interactive editing is
//! never clobbered.
//!
//! ```
//! # use saudade::*;
//! #[derive(Clone, Copy)]
//! struct Rgb { r: u8, g: u8, b: u8 }
//!
//! let color = shared(Rgb { r: 32, g: 128, b: 224 });
//! let form = Form::new()
//!     .row("&Red:", Slider::fit(0, 255).bind(&color, |c| c.r as i32, |c, v| c.r = v as u8))
//!     .row("&Green:", Slider::fit(0, 255).bind(&color, |c| c.g as i32, |c, v| c.g = v as u8))
//!     .row("&Blue:", Slider::fit(0, 255).bind(&color, |c| c.b as i32, |c, v| c.b = v as u8));
//! # let _ = form;
//! ```

use std::cell::RefCell;
use std::rc::Rc;

use crate::shared::Shared;
use crate::widget::Widget;
use crate::widget_ext::{Updating, WidgetExt};
use crate::widgets::{ButtonGroup, Checkbox, Dropdown, NumberInput, Slider, TextInput};

impl TextInput {
    /// Two-way bind this text field to a field inside `model`.
    ///
    /// Sets the initial text from `get`, writes user edits back via `set`, and
    /// pulls updates from `model` whenever it changes while this input does not
    /// hold keyboard focus (and once focus leaves). Any previously installed
    /// [`on_change`](Self::on_change) handler is preserved and invoked after
    /// `model` is updated.
    pub fn bind<M, G, S>(mut self, model: &Shared<M>, mut get: G, set: S) -> Updating<Self>
    where
        M: 'static,
        G: FnMut(&M) -> String + 'static,
        S: FnMut(&mut M, String) + 'static,
    {
        let initial = model.with(|m| get(m));
        let set = Rc::new(RefCell::new(set));
        let write_model = model.clone();
        let read_model = model.clone();
        let mut prev = self.take_on_change();
        self.with_text(initial)
            .on_change(move |w, cx, text| {
                let text_owned = text.to_owned();
                let set = set.clone();
                write_model.update(move |m| (set.borrow_mut())(m, text_owned));
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, text);
                }
            })
            .update_with(move |input, _| {
                let target = read_model.with(|m| get(m));
                if !input.is_focused() && input.text() != target {
                    input.set_text(&target);
                }
            })
    }

    /// Shorthand for [`bind`](Self::bind) when `model` is a `Shared<String>`.
    pub fn bind_value(self, model: &Shared<String>) -> Updating<Self> {
        self.bind(model, Clone::clone, |m, v| *m = v)
    }

    /// Two-way bind this text field to a `String` field inside `model` using a
    /// single mutable projector (`|m| &mut m.field`). Preserves any previously
    /// installed [`on_change`](Self::on_change) handler.
    pub fn bind_field<M, P>(mut self, model: &Shared<M>, project: P) -> Updating<Self>
    where
        M: 'static,
        P: Fn(&mut M) -> &mut String + 'static,
    {
        let project = Rc::new(project);
        let initial = model.read_through(|m| project(m).clone());
        let write_model = model.clone();
        let read_model = model.clone();
        let write_proj = project.clone();
        let mut prev = self.take_on_change();
        self.with_text(initial)
            .on_change(move |w, cx, text| {
                let text_owned = text.to_owned();
                let proj = write_proj.clone();
                write_model.update(move |m| *proj(m) = text_owned);
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, text);
                }
            })
            .update_with(move |input, _| {
                let target = read_model.read_through(|m| project(m).clone());
                if !input.is_focused() && input.text() != target {
                    input.set_text(&target);
                }
            })
    }

    /// Two-way bind this text field to a formatted/parsed value inside `model`
    /// (e.g. a hex color or numeric string).
    ///
    /// While the user types, `parse` is called on every edit; `Some(value)`
    /// writes back via `set`, while `None` leaves `model` untouched so
    /// incomplete intermediate input isn't clobbered. Whenever `model` changes
    /// from elsewhere (or once focus leaves), `format` refreshes the displayed
    /// text. Any previously installed [`on_change`](Self::on_change) handler is
    /// preserved and invoked after the update attempt.
    pub fn bind_parsed<M, V, F, P, S>(
        mut self,
        model: &Shared<M>,
        mut format: F,
        mut parse: P,
        set: S,
    ) -> Updating<Self>
    where
        M: 'static,
        V: 'static,
        F: FnMut(&M) -> String + 'static,
        P: FnMut(&str) -> Option<V> + 'static,
        S: FnMut(&mut M, V) + 'static,
    {
        let initial = model.with(|m| format(m));
        let set = Rc::new(RefCell::new(set));
        let write_model = model.clone();
        let read_model = model.clone();
        let mut prev = self.take_on_change();
        self.with_text(initial)
            .on_change(move |w, cx, text| {
                if let Some(value) = parse(text) {
                    let set = set.clone();
                    write_model.update(move |m| (set.borrow_mut())(m, value));
                }
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, text);
                }
            })
            .update_with(move |input, _| {
                let target = read_model.with(|m| format(m));
                if !input.is_focused() && input.text() != target {
                    input.set_text(&target);
                }
            })
    }
}

impl Checkbox {
    /// Two-way bind this checkbox to a `bool` field inside `model`. Preserves
    /// any previously installed [`on_toggle`](Self::on_toggle) handler.
    pub fn bind<M, G, S>(mut self, model: &Shared<M>, mut get: G, set: S) -> Updating<Self>
    where
        M: 'static,
        G: FnMut(&M) -> bool + 'static,
        S: FnMut(&mut M, bool) + 'static,
    {
        let initial = model.with(|m| get(m));
        let set = Rc::new(RefCell::new(set));
        let write_model = model.clone();
        let read_model = model.clone();
        let mut prev = self.take_on_toggle();
        self.with_checked(initial)
            .on_toggle(move |w, cx, checked| {
                let set = set.clone();
                write_model.update(move |m| (set.borrow_mut())(m, checked));
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, checked);
                }
            })
            .update_with(move |check, _| {
                let target = read_model.with(|m| get(m));
                check.set_checked(target);
            })
    }

    /// Shorthand for [`bind`](Self::bind) when `model` is a `Shared<bool>`.
    pub fn bind_value(self, model: &Shared<bool>) -> Updating<Self> {
        self.bind(model, |v| *v, |m, v| *m = v)
    }

    /// Two-way bind this checkbox to a `bool` field inside `model` using a
    /// single mutable projector (`|m| &mut m.field`). Preserves any previously
    /// installed [`on_toggle`](Self::on_toggle) handler.
    pub fn bind_field<M, P>(mut self, model: &Shared<M>, project: P) -> Updating<Self>
    where
        M: 'static,
        P: Fn(&mut M) -> &mut bool + 'static,
    {
        let project = Rc::new(project);
        let initial = model.read_through(|m| *project(m));
        let write_model = model.clone();
        let read_model = model.clone();
        let write_proj = project.clone();
        let mut prev = self.take_on_toggle();
        self.with_checked(initial)
            .on_toggle(move |w, cx, checked| {
                let proj = write_proj.clone();
                write_model.update(move |m| *proj(m) = checked);
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, checked);
                }
            })
            .update_with(move |check, _| {
                let target = read_model.read_through(|m| *project(m));
                check.set_checked(target);
            })
    }
}

impl Slider {
    /// Two-way bind this slider to an `i32` field inside `model`. Skips
    /// pulling updates from `model` while the thumb is being dragged, and
    /// preserves any previously installed [`on_change`](Self::on_change)
    /// handler.
    pub fn bind<M, G, S>(mut self, model: &Shared<M>, mut get: G, set: S) -> Updating<Self>
    where
        M: 'static,
        G: FnMut(&M) -> i32 + 'static,
        S: FnMut(&mut M, i32) + 'static,
    {
        let initial = model.with(|m| get(m));
        let set = Rc::new(RefCell::new(set));
        let write_model = model.clone();
        let read_model = model.clone();
        let mut prev = self.take_on_change();
        self.with_value(initial)
            .on_change(move |w, cx, value| {
                let set = set.clone();
                write_model.update(move |m| (set.borrow_mut())(m, value));
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, value);
                }
            })
            .update_with(move |slider, _| {
                let target = read_model.with(|m| get(m));
                if !slider.captures_pointer() && slider.value() != target {
                    slider.set_value(target);
                }
            })
    }

    /// Shorthand for [`bind`](Self::bind) when `model` is a `Shared<i32>`.
    pub fn bind_value(self, model: &Shared<i32>) -> Updating<Self> {
        self.bind(model, |v| *v, |m, v| *m = v)
    }

    /// Two-way bind this slider to an `i32` field inside `model` using a
    /// single mutable projector (`|m| &mut m.field`). Preserves any previously
    /// installed [`on_change`](Self::on_change) handler.
    pub fn bind_field<M, P>(mut self, model: &Shared<M>, project: P) -> Updating<Self>
    where
        M: 'static,
        P: Fn(&mut M) -> &mut i32 + 'static,
    {
        let project = Rc::new(project);
        let initial = model.read_through(|m| *project(m));
        let write_model = model.clone();
        let read_model = model.clone();
        let write_proj = project.clone();
        let mut prev = self.take_on_change();
        self.with_value(initial)
            .on_change(move |w, cx, value| {
                let proj = write_proj.clone();
                write_model.update(move |m| *proj(m) = value);
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, value);
                }
            })
            .update_with(move |slider, _| {
                let target = read_model.read_through(|m| *project(m));
                if !slider.captures_pointer() && slider.value() != target {
                    slider.set_value(target);
                }
            })
    }
}

impl NumberInput {
    /// Two-way bind this number input to an `f64` field inside `model`. Skips
    /// pulling updates from `model` while focused so in-progress typing isn't
    /// overwritten, then syncs once focus leaves. Preserves any previously
    /// installed [`on_change`](Self::on_change) handler.
    pub fn bind<M, G, S>(mut self, model: &Shared<M>, mut get: G, set: S) -> Updating<Self>
    where
        M: 'static,
        G: FnMut(&M) -> f64 + 'static,
        S: FnMut(&mut M, f64) + 'static,
    {
        let initial = model.with(|m| get(m));
        let set = Rc::new(RefCell::new(set));
        let write_model = model.clone();
        let read_model = model.clone();
        let mut prev = self.take_on_change();
        self.with_value(initial)
            .on_change(move |w, cx, value| {
                let set = set.clone();
                write_model.update(move |m| (set.borrow_mut())(m, value));
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, value);
                }
            })
            .update_with(move |input, _| {
                let target = read_model.with(|m| get(m));
                if !input.is_focused() && input.value() != target {
                    input.set_value(target);
                }
            })
    }

    /// Shorthand for [`bind`](Self::bind) when `model` is a `Shared<f64>`.
    pub fn bind_value(self, model: &Shared<f64>) -> Updating<Self> {
        self.bind(model, |v| *v, |m, v| *m = v)
    }

    /// Two-way bind this number input to an `f64` field inside `model` using a
    /// single mutable projector (`|m| &mut m.field`). Preserves any previously
    /// installed [`on_change`](Self::on_change) handler.
    pub fn bind_field<M, P>(mut self, model: &Shared<M>, project: P) -> Updating<Self>
    where
        M: 'static,
        P: Fn(&mut M) -> &mut f64 + 'static,
    {
        let project = Rc::new(project);
        let initial = model.read_through(|m| *project(m));
        let write_model = model.clone();
        let read_model = model.clone();
        let write_proj = project.clone();
        let mut prev = self.take_on_change();
        self.with_value(initial)
            .on_change(move |w, cx, value| {
                let proj = write_proj.clone();
                write_model.update(move |m| *proj(m) = value);
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, value);
                }
            })
            .update_with(move |input, _| {
                let target = read_model.read_through(|m| *project(m));
                if !input.is_focused() && input.value() != target {
                    input.set_value(target);
                }
            })
    }
}

impl Dropdown {
    /// Two-way bind this dropdown's selected index to a `usize` field inside
    /// `model`. Skips pulling updates while the dropdown popup is open, and
    /// preserves any previously installed [`on_change`](Self::on_change)
    /// handler.
    pub fn bind<M, G, S>(mut self, model: &Shared<M>, mut get: G, set: S) -> Updating<Self>
    where
        M: 'static,
        G: FnMut(&M) -> usize + 'static,
        S: FnMut(&mut M, usize) + 'static,
    {
        let initial = model.with(|m| get(m));
        let set = Rc::new(RefCell::new(set));
        let write_model = model.clone();
        let read_model = model.clone();
        let mut prev = self.take_on_change();
        self.with_selected(initial)
            .on_change(move |w, cx, idx| {
                let set = set.clone();
                write_model.update(move |m| (set.borrow_mut())(m, idx));
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, idx);
                }
            })
            .update_with(move |dd, _| {
                let target = read_model.with(|m| get(m));
                if !dd.is_open() && dd.selected_index() != Some(target) {
                    dd.set_selected(Some(target));
                }
            })
    }

    /// Shorthand for [`bind`](Self::bind) when `model` is a `Shared<usize>`.
    pub fn bind_value(self, model: &Shared<usize>) -> Updating<Self> {
        self.bind(model, |v| *v, |m, v| *m = v)
    }

    /// Two-way bind this dropdown's selected index to a `usize` field inside
    /// `model` using a single mutable projector (`|m| &mut m.field`). Skips
    /// pulling updates while the dropdown popup is open, and preserves any
    /// previously installed [`on_change`](Self::on_change) handler.
    pub fn bind_field<M, P>(mut self, model: &Shared<M>, project: P) -> Updating<Self>
    where
        M: 'static,
        P: Fn(&mut M) -> &mut usize + 'static,
    {
        let project = Rc::new(project);
        let initial = model.read_through(|m| *project(m));
        let write_model = model.clone();
        let read_model = model.clone();
        let write_proj = project.clone();
        let mut prev = self.take_on_change();
        self.with_selected(initial)
            .on_change(move |w, cx, idx| {
                let proj = write_proj.clone();
                write_model.update(move |m| *proj(m) = idx);
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, idx);
                }
            })
            .update_with(move |dd, _| {
                let target = read_model.read_through(|m| *project(m));
                if !dd.is_open() && dd.selected_index() != Some(target) {
                    dd.set_selected(Some(target));
                }
            })
    }
}

impl ButtonGroup {
    /// Two-way bind this button group's selected index to a `usize` field
    /// inside `model`. Preserves any previously installed
    /// [`on_change`](Self::on_change) handler.
    pub fn bind<M, G, S>(mut self, model: &Shared<M>, mut get: G, set: S) -> Updating<Self>
    where
        M: 'static,
        G: FnMut(&M) -> usize + 'static,
        S: FnMut(&mut M, usize) + 'static,
    {
        let initial = model.with(|m| get(m));
        let set = Rc::new(RefCell::new(set));
        let write_model = model.clone();
        let read_model = model.clone();
        let mut prev = self.take_on_change();
        self.with_selected(initial)
            .on_change(move |w, cx, idx| {
                let set = set.clone();
                write_model.update(move |m| (set.borrow_mut())(m, idx));
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, idx);
                }
            })
            .update_with(move |group, _| {
                let target = read_model.with(|m| get(m));
                group.set_selected(Some(target));
            })
    }

    /// Shorthand for [`bind`](Self::bind) when `model` is a `Shared<usize>`.
    pub fn bind_value(self, model: &Shared<usize>) -> Updating<Self> {
        self.bind(model, |v| *v, |m, v| *m = v)
    }

    /// Two-way bind this button group's selected index to a `usize` field
    /// inside `model` using a single mutable projector (`|m| &mut m.field`).
    /// Preserves any previously installed [`on_change`](Self::on_change) handler.
    pub fn bind_field<M, P>(mut self, model: &Shared<M>, project: P) -> Updating<Self>
    where
        M: 'static,
        P: Fn(&mut M) -> &mut usize + 'static,
    {
        let project = Rc::new(project);
        let initial = model.read_through(|m| *project(m));
        let write_model = model.clone();
        let read_model = model.clone();
        let write_proj = project.clone();
        let mut prev = self.take_on_change();
        self.with_selected(initial)
            .on_change(move |w, cx, idx| {
                let proj = write_proj.clone();
                write_model.update(move |m| *proj(m) = idx);
                if let Some(prev) = prev.as_mut() {
                    prev(w, cx, idx);
                }
            })
            .update_with(move |group, _| {
                let target = read_model.read_through(|m| *project(m));
                group.set_selected(Some(target));
            })
    }
}

#[cfg(test)]
mod tests {
    use crate::event::{Event, Key, Modifiers, MouseButton, NamedKey};
    use crate::geometry::{Point, Rect};
    use crate::mock::MockBackend;
    use crate::shared::shared;
    use crate::widget::Widget;
    use crate::widget_ext::WidgetExt;
    use crate::widgets::{
        ButtonGroup, Checkbox, Container, DialogFrame, Dropdown, Form, NumberInput, Slider,
        TextInput,
    };

    fn click_rect(backend: &MockBackend, root: &mut dyn Widget, rect: Rect) {
        let pos = Point::new(rect.x + rect.w / 2, rect.y + rect.h / 2);
        for event in [
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            Event::PointerUp {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        ] {
            backend.dispatch(root, &event);
        }
    }

    #[test]
    fn multi_control_color_bindings_stay_in_sync_without_fighting_focus() {
        #[derive(Clone, Copy, PartialEq, Eq, Debug)]
        struct Rgb {
            r: u8,
            g: u8,
            b: u8,
        }

        impl Rgb {
            fn to_hex(self) -> String {
                format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
            }
            fn parse(s: &str) -> Option<Self> {
                let s = s.trim().strip_prefix('#')?;
                if s.len() != 6 {
                    return None;
                }
                Some(Self {
                    r: u8::from_str_radix(&s[0..2], 16).ok()?,
                    g: u8::from_str_radix(&s[2..4], 16).ok()?,
                    b: u8::from_str_radix(&s[4..6], 16).ok()?,
                })
            }
        }

        let color = shared(Rgb {
            r: 16,
            g: 32,
            b: 48,
        });
        let red_slider = Slider::fit(0, 255)
            .bind(&color, |c| c.r as i32, |c, v| c.r = v as u8)
            .shared();
        let hex = TextInput::fit(9)
            .bind_parsed(&color, |c| c.to_hex(), Rgb::parse, |c, parsed| *c = parsed)
            .shared();

        let form = Form::new()
            .row("&Red:", red_slider.clone())
            .row("&Hex:", hex.clone());

        let backend = MockBackend::new(360, 220);
        let mut root = Container::new(360, 220);
        crate::dialogs::show_dialog(
            "Color",
            DialogFrame::submit(form, crate::clone!(color, move |_| Ok(color.get()))),
        );
        backend.render(&mut root);

        assert_eq!(red_slider.with(|s| s.widget().value()), 16);
        assert_eq!(hex.with(|h| h.widget().text()), "#102030");

        // Programmatic model change updates both controls on next tick.
        color.update(|c| c.r = 255);
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(red_slider.with(|s| s.widget().value()), 255);
        assert_eq!(hex.with(|h| h.widget().text()), "#FF2030");

        // Focus hex, move caret to the end, type a partial invalid hex string,
        // ensure model stays intact and the user's partial text is not clobbered while focused.
        click_rect(&backend, &mut root, hex.bounds());
        backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::End),
                modifiers: Modifiers::default(),
            },
        );
        backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::Backspace),
                modifiers: Modifiers::default(),
            },
        );
        assert_eq!(hex.with(|h| h.widget().text()), "#FF203");
        assert_eq!(
            color.get(),
            Rgb {
                r: 255,
                g: 32,
                b: 48
            }
        );

        // Complete valid hex string updates model and syncs the red slider.
        backend.dispatch(
            &mut root,
            &Event::Char {
                ch: 'A',
                modifiers: Modifiers::default(),
            },
        );
        assert_eq!(
            color.get(),
            Rgb {
                r: 255,
                g: 32,
                b: 58
            }
        );

        // Replace with #00203A via select-all + typing and verify slider syncs to 0.
        hex.update(|h| h.widget_mut().select_all());
        for ch in "#00203A".chars() {
            backend.dispatch(
                &mut root,
                &Event::Char {
                    ch,
                    modifiers: Modifiers::default(),
                },
            );
        }
        assert_eq!(color.get(), Rgb { r: 0, g: 32, b: 58 });
        assert_eq!(red_slider.with(|s| s.widget().value()), 0);
    }

    #[test]
    fn form_bindings_cover_text_checkbox_number_dropdown_and_button_group() {
        #[derive(Clone, Debug, PartialEq)]
        struct Draft {
            title: String,
            private: bool,
            blur: f64,
            anchor: usize,
            kind: usize,
        }

        let draft = shared(Draft {
            title: "Hello".into(),
            private: false,
            blur: 4.0,
            anchor: 1,
            kind: 0,
        });

        let title = TextInput::fit(16)
            .bind(&draft, |d| d.title.clone(), |d, s| d.title = s)
            .shared();
        let private = Checkbox::fit("Private")
            .bind(&draft, |d| d.private, |d, v| d.private = v)
            .shared();
        let blur = NumberInput::fit(4)
            .with_range(0.0, 50.0)
            .bind(&draft, |d| d.blur, |d, v| d.blur = v)
            .shared();
        let anchor = Dropdown::fit()
            .with_items(["Top", "Center", "Bottom"])
            .bind(&draft, |d| d.anchor, |d, i| d.anchor = i)
            .shared();
        let kind = ButtonGroup::fit_horizontal()
            .with_buttons(["Outer", "Inner"])
            .bind(&draft, |d| d.kind, |d, i| d.kind = i)
            .shared();

        let form = Form::new()
            .row("&Title:", title.clone())
            .row_natural("&Blur:", blur.clone())
            .row_natural("&Anchor:", anchor.clone())
            .row_natural("&Kind:", kind.clone())
            .unlabeled(private.clone());

        let result = std::rc::Rc::new(std::cell::RefCell::new(None::<Draft>));
        let slot = result.clone();
        let backend = MockBackend::new(420, 280);
        let mut root = Container::new(420, 280);
        crate::dialogs::show_dialog(
            "Edit",
            DialogFrame::submit(form, crate::clone!(draft, move |_| Ok(draft.get()))),
        )
        .on_accept(move |_, d| *slot.borrow_mut() = Some(d));
        backend.render(&mut root);

        assert_eq!(title.with(|t| t.widget().text()), "Hello");
        assert!(!private.with(|c| c.widget().is_checked()));
        assert_eq!(blur.with(|n| n.widget().value()), 4.0);
        assert_eq!(anchor.with(|d| d.widget().selected_index()), Some(1));
        assert_eq!(kind.with(|g| g.widget().selected()), Some(0));

        // Toggle checkbox and click second ButtonGroup button ("Inner").
        click_rect(&backend, &mut root, private.bounds());
        let g = kind.bounds();
        click_rect(
            &backend,
            &mut root,
            Rect::new(g.x + g.w * 3 / 4, g.y, 4, g.h),
        );

        // Update draft programmatically and verify controls pull it.
        draft.update(|d| {
            d.blur = 12.0;
            d.anchor = 2;
        });
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(blur.with(|n| n.widget().value()), 12.0);
        assert_eq!(anchor.with(|d| d.widget().selected_index()), Some(2));

        assert!(backend.click_dialog_button(&mut root, "OK"));
        assert_eq!(
            *result.borrow(),
            Some(Draft {
                title: "Hello".into(),
                private: true,
                blur: 12.0,
                anchor: 2,
                kind: 1,
            })
        );
    }

    #[test]
    fn bind_preserves_prior_on_change_and_dropdown_skips_sync_while_open() {
        let flag = shared(false);
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen_cb = seen.clone();
        let flag_cb = flag.clone();
        let check = Checkbox::fit("Live")
            .on_toggle(move |_, _, on| seen_cb.borrow_mut().push((on, flag_cb.get())))
            .bind_value(&flag)
            .shared();

        let choice = shared(0_usize);
        let dd = Dropdown::fit()
            .with_items(["Top", "Center", "Bottom"])
            .bind_value(&choice)
            .shared();

        let form = Form::new()
            .row_natural("&Anchor:", dd.clone())
            .unlabeled(check.clone());

        let backend = MockBackend::new(360, 220);
        let mut root = Container::new(360, 220);
        crate::dialogs::show_dialog("Test", DialogFrame::ok_cancel(form));
        backend.render(&mut root);

        click_rect(&backend, &mut root, check.bounds());
        assert_eq!(
            *seen.borrow(),
            [(true, true)],
            "prior on_toggle ran after the bound model updated"
        );

        // Open the dropdown popup, then mutate the model externally: while open,
        // the dropdown must not overwrite its selection.
        click_rect(&backend, &mut root, dd.bounds());
        assert!(dd.with(|d| d.widget().is_open()));
        choice.set(2);
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(
            dd.with(|d| d.widget().selected_index()),
            Some(0),
            "open dropdown kept its current selection"
        );

        // Closing the popup with Escape lets the next update sync from the model.
        backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::Escape),
                modifiers: Modifiers::default(),
            },
        );
        assert!(!dd.with(|d| d.widget().is_open()));
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(dd.with(|d| d.widget().selected_index()), Some(2));
    }
}
