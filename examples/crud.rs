//! crud — 7GUIs task 5.
//!
//! "The task is to build a frame containing the following elements: a textfield
//! `Tprefix`, a pair of textfields `Tname` and `Tsurname`, a listbox `L`,
//! buttons `BC`, `BU` and `BD` and the three labels as seen in the screenshot.
//! `L` presents a view of the data in the database that consists of a list of
//! names. At most one entry can be selected in `L` at a time. By entering a
//! string into `Tprefix` the user can filter the names whose surname start with
//! the entered prefix — this should happen immediately without having to submit
//! the prefix with enter. Clicking `BC` will append the resulting name from
//! concatenating the strings in `Tname` and `Tsurname` to `L`. `BU` and `BD`
//! are enabled iff an entry in `L` is selected. In contrast to `BC`, `BU` will
//! not append the resulting name but instead replace the selected entry with
//! the new name. `BD` will remove the selected entry."
//!
//! This is the example that drives the [`List`] widget as a live database
//! view. The "database" is a plain `Vec<Person>` behind a [`Shared`] handle;
//! the list only ever shows a *filtered projection* of it, so a separate
//! `visible` table maps each on-screen row back to the database index it came
//! from. Every mutation (create / update / delete / filter) recomputes that
//! projection and refills the list.
//!
//! The three action buttons enable themselves reactively. Rather than pushing
//! `set_enabled` into them from every place that could change their state, each
//! button *pulls* its enabled flag from a predicate over the shared state with
//! [`update_with`](WidgetExt::update_with), which runs after an event that
//! changed what it reads, wherever in the tree the event went. The button repaints itself when that
//! flips it, so the buttons always reflect the current selection and field
//! contents, though the list and the fields repaint only themselves. The
//! handlers ask for no repaint either: the list repaints what refilling it
//! changed. Delete is enabled exactly when a row is selected, per the spec;
//! Create and Update additionally require a non-empty name so the database
//! never grows a blank record. Surname filtering is case-insensitive.

use saudade::{
    Align, App, Button, Column, Label, List, ListItem, Rect, Row, Shared, TextInput, Widget,
    WidgetExt, WindowConfig, clone, shared,
};

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    // The database and its current filtered projection live together so the
    // list rebuild and the button predicates share one source of truth.
    let model = shared(Model {
        people: vec![
            Person::new("Hans", "Emil"),
            Person::new("Max", "Mustermann"),
            Person::new("Roman", "Tisch"),
        ],
        filter: String::new(),
        visible: Vec::new(),
    });

    let list = List::new(Rect::sized(230, 174)).shared();
    // Populate the list from the seed data before the first paint. Nothing is
    // selected initially, so Update / Delete start disabled.
    refill(&model, &list, None);

    let name = TextInput::new(Rect::sized(90, 22)).shared();
    let surname = TextInput::new(Rect::sized(90, 22)).shared();

    // Tprefix filters the list live: each keystroke updates the stored prefix
    // and refills, keeping the selected person selected when it still matches.
    let filter =
        TextInput::new(Rect::sized(150, 22)).on_change(clone!(model, list, move |_, _, text| {
            // Note which database row is selected under the *old* filter before
            // we change it, so it survives the rebuild if it still matches.
            let keep = model.with(|m| m.selected_db(list.with(List::selected_index)));
            let text = text.to_string();
            model.update(move |m| m.filter = text);
            refill(&model, &list, keep);
        }));

    // BC — append a fresh person built from the two name fields, then select it
    // (it lands in the view only if it matches the current filter).
    let create = Button::new(Rect::sized(80, 26), "Create")
        .on_click(clone!(model, list, name, surname, move |_, _| {
            let person = read_person(&name, &surname);
            model.update(move |m| m.people.push(person));
            let new_db = model.with(|m| m.people.len() - 1);
            refill(&model, &list, Some(new_db));
        }))
        .update_with(clone!(name, surname, move |b, _| {
            b.set_enabled(has_input(&name, &surname))
        }));

    // BU — replace the selected person in place, keeping it selected if its new
    // surname still matches the filter.
    let update = Button::new(Rect::sized(80, 26), "Update")
        .on_click(clone!(model, list, name, surname, move |_, _| {
            let target = model.with(|m| m.selected_db(list.with(List::selected_index)));
            if let Some(db) = target {
                let person = read_person(&name, &surname);
                model.update(move |m| m.people[db] = person);
                refill(&model, &list, Some(db));
            }
        }))
        .update_with(clone!(list, name, surname, move |b, _| {
            b.set_enabled(has_selection(&list) && has_input(&name, &surname))
        }));

    // BD — remove the selected person and clear the selection (which disables
    // Update / Delete again until the user picks another row).
    let delete = Button::new(Rect::sized(80, 26), "Delete")
        .on_click(clone!(model, list, move |_, _| {
            let target = model.with(|m| m.selected_db(list.with(List::selected_index)));
            if let Some(db) = target {
                model.update(move |m| m.people.remove(db));
                refill(&model, &list, None);
            }
        }))
        .update_with(clone!(list, move |b, _| b.set_enabled(has_selection(&list))));

    // The filter on top; the list with the name fields beside it; the buttons
    // underneath. The window is as big as that.
    let field = |text, input| {
        Row::new()
            .with_spacing(4)
            .with_align(Align::Center)
            .add(Label::new(Rect::sized(60, 16), text))
            .add(input)
    };
    let root = Column::new()
        .with_padding(12)
        .with_spacing(12)
        .add(
            Row::new()
                .with_spacing(2)
                .with_align(Align::Center)
                .add(Label::new(Rect::sized(90, 16), "Filter prefix:"))
                .add(filter),
        )
        .add(
            Row::new()
                .with_spacing(12)
                .with_align(Align::Start)
                .add(list.clone())
                .add(
                    Column::new()
                        .with_spacing(8)
                        .add(field("Name:", name.clone()))
                        .add(field("Surname:", surname.clone())),
                ),
        )
        .add(
            Row::new()
                .with_spacing(8)
                .add(create)
                .add(update)
                .add(delete),
        );
    (WindowConfig::new("CRUD"), root)
}

// ============================================================================
// Model — the database plus its current filtered projection.
// ============================================================================

/// One database record. The list shows it as `"Surname, Name"`.
struct Person {
    name: String,
    surname: String,
}

impl Person {
    fn new(name: impl Into<String>, surname: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            surname: surname.into(),
        }
    }

    fn display(&self) -> String {
        format!("{}, {}", self.surname, self.name)
    }
}

struct Model {
    /// The full database, in insertion order.
    people: Vec<Person>,
    /// The current `Tprefix` value, matched case-insensitively against surnames.
    filter: String,
    /// Database indices currently shown in the list, in display order. Maps
    /// each list row back to the `people` entry it projects.
    visible: Vec<usize>,
}

impl Model {
    /// Rebuild [`Model::visible`] from `people` and the current `filter`.
    fn recompute_visible(&mut self) {
        let prefix = self.filter.to_lowercase();
        self.visible = self
            .people
            .iter()
            .enumerate()
            .filter(|(_, p)| p.surname.to_lowercase().starts_with(&prefix))
            .map(|(i, _)| i)
            .collect();
    }

    /// Translate a list row (display index) into the database index it shows.
    fn selected_db(&self, row: Option<usize>) -> Option<usize> {
        row.and_then(|i| self.visible.get(i).copied())
    }
}

/// Recompute the filtered projection and repopulate `list` from it. The row
/// that ends up selected is whichever one shows database index `keep` — or
/// nothing, if `keep` is `None` or no longer passes the filter.
fn refill(model: &Shared<Model>, list: &Shared<List>, keep: Option<usize>) {
    model.update(Model::recompute_visible);
    let (items, selected) = model.with(|m| {
        let items: Vec<ListItem> = m
            .visible
            .iter()
            .map(|&i| ListItem::new(m.people[i].display()))
            .collect();
        let selected = keep.and_then(|db| m.visible.iter().position(|&i| i == db));
        (items, selected)
    });
    list.update(move |l| {
        l.set_items(items);
        l.set_selected(selected);
    });
}

/// Read the two name fields into a fresh [`Person`], trimming surrounding
/// whitespace so the database never stores stray padding.
fn read_person(name: &Shared<TextInput>, surname: &Shared<TextInput>) -> Person {
    Person::new(
        name.with(TextInput::text).trim(),
        surname.with(TextInput::text).trim(),
    )
}

/// `true` once at least one name field carries non-whitespace text.
fn has_input(name: &Shared<TextInput>, surname: &Shared<TextInput>) -> bool {
    !name.with(|n| n.text().trim().is_empty()) || !surname.with(|s| s.text().trim().is_empty())
}

/// `true` while a list row is selected.
fn has_selection(list: &Shared<List>) -> bool {
    list.with(|l| l.selected_index().is_some())
}

// ============================================================================
// Tests — the CRUD semantics are pure data manipulation over `Model` + `List`,
// so they run headless (a `List` needs no window). These double as executable
// documentation of the 7GUIs rules. Run with `cargo test --example crud`.
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use saudade::Event;

    fn seeded() -> (Shared<Model>, Shared<List>) {
        let model = shared(Model {
            people: vec![
                Person::new("Hans", "Emil"),
                Person::new("Max", "Mustermann"),
                Person::new("Roman", "Tisch"),
            ],
            filter: String::new(),
            visible: Vec::new(),
        });
        let list = List::new(LIST_RECT).shared();
        refill(&model, &list, None);
        (model, list)
    }

    fn labels(list: &Shared<List>) -> Vec<String> {
        list.with(|l| l.items().iter().map(|i| i.label.clone()).collect())
    }

    /// The selected database record, mirroring what a button handler reads.
    fn selected_db(model: &Shared<Model>, list: &Shared<List>) -> Option<usize> {
        model.with(|m| m.selected_db(list.with(List::selected_index)))
    }

    #[test]
    fn initial_view_lists_everyone_unselected() {
        let (_model, list) = seeded();
        assert_eq!(
            labels(&list),
            ["Emil, Hans", "Mustermann, Max", "Tisch, Roman"]
        );
        assert_eq!(list.with(List::selected_index), None);
    }

    #[test]
    fn filter_matches_surname_prefix_case_insensitively() {
        let (model, list) = seeded();
        model.update(|m| m.filter = "m".to_string());
        refill(&model, &list, None);
        assert_eq!(labels(&list), ["Mustermann, Max"]);
    }

    #[test]
    fn create_appends_and_selects_the_new_row() {
        let (model, list) = seeded();
        model.update(|m| m.people.push(Person::new("Ada", "Lovelace")));
        let new_db = model.with(|m| m.people.len() - 1);
        refill(&model, &list, Some(new_db));
        assert_eq!(labels(&list).last().unwrap(), "Lovelace, Ada");
        assert_eq!(selected_db(&model, &list), Some(new_db));
    }

    #[test]
    fn update_replaces_the_selected_entry_in_place() {
        let (model, list) = seeded();
        list.update(|l| l.set_selected(Some(1))); // Mustermann, Max
        let db = selected_db(&model, &list).unwrap();
        model.update(move |m| m.people[db] = Person::new("Maria", "Musterfrau"));
        refill(&model, &list, Some(db));
        assert_eq!(
            labels(&list),
            ["Emil, Hans", "Musterfrau, Maria", "Tisch, Roman"]
        );
        assert_eq!(list.with(List::selected_index), Some(1));
    }

    #[test]
    fn delete_removes_the_selected_entry_and_clears_selection() {
        let (model, list) = seeded();
        list.update(|l| l.set_selected(Some(0))); // Emil, Hans
        let db = selected_db(&model, &list).unwrap();
        model.update(move |m| m.people.remove(db));
        refill(&model, &list, None);
        assert_eq!(labels(&list), ["Mustermann, Max", "Tisch, Roman"]);
        assert_eq!(list.with(List::selected_index), None);
    }

    #[test]
    fn selection_survives_a_filter_it_still_matches() {
        let (model, list) = seeded();
        list.update(|l| l.set_selected(Some(1))); // Mustermann, Max
        let keep = selected_db(&model, &list);
        model.update(|m| m.filter = "Must".to_string());
        refill(&model, &list, keep);
        assert_eq!(labels(&list), ["Mustermann, Max"]);
        assert_eq!(list.with(List::selected_index), Some(0)); // now the only row
    }

    #[test]
    fn selection_is_dropped_when_filtered_out() {
        let (model, list) = seeded();
        list.update(|l| l.set_selected(Some(0))); // Emil, Hans
        let keep = selected_db(&model, &list);
        model.update(|m| m.filter = "T".to_string());
        refill(&model, &list, keep);
        assert_eq!(labels(&list), ["Tisch, Roman"]);
        assert_eq!(list.with(List::selected_index), None);
    }

    #[test]
    fn input_predicates_track_field_contents() {
        let name = TextInput::new(LIST_RECT).shared();
        let surname = TextInput::new(LIST_RECT).shared();
        assert!(!has_input(&name, &surname));
        name.update(|n| n.set_text("   ")); // whitespace-only still counts as empty
        assert!(!has_input(&name, &surname));
        surname.update(|s| s.set_text("Tisch"));
        assert!(has_input(&name, &surname));
        // read_person trims the surrounding whitespace it stored.
        assert_eq!(read_person(&name, &surname).display(), "Tisch, ");
    }

    // The window itself, driven through the mock backend with its damage
    // check on: every event's partial repaint must match a full one. A real
    // font is loaded, as without one no label is drawn, and a disabled button
    // differs from an enabled one only in its label.

    use saudade::mock::MockBackend;
    use saudade::{Damage, Font, Key, Modifiers, MouseButton, NamedKey, Point};

    // Where the layout puts the widgets the tests click and expect repainted.
    const LIST_RECT: Rect = Rect::new(12, 46, 230, 174);
    const NAME_RECT: Rect = Rect::new(318, 46, 90, 22);
    const CREATE_RECT: Rect = Rect::new(12, 232, 80, 26);
    const DELETE_RECT: Rect = Rect::new(188, 232, 80, 26);

    /// The window, and a backend as big as it.
    fn open() -> (MockBackend, impl Widget) {
        let font = include_bytes!("../tests/fonts/DejaVuSans.ttf").to_vec();
        let (config, mut root) = window();
        let backend = MockBackend::new(0, 0)
            .with_sans_font(Font::from_sans_bytes(font).expect("bundled DejaVuSans.ttf"))
            .with_damage_check(true)
            .sized_for(&config, &mut root);
        (backend, root)
    }

    fn click(backend: &MockBackend, root: &mut impl Widget, pos: Point) {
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

    fn inside(rect: Rect) -> Point {
        Point::new(rect.x + rect.w / 2, rect.y + rect.h / 2)
    }

    /// Every rectangle of `damage` lies inside one of `areas`, and each of
    /// `areas` is damaged — and the window isn't repainted whole.
    fn assert_damages(damage: &Damage, areas: &[Rect]) {
        assert!(!damage.is_full(), "only what changed, not {damage:?}");
        for r in damage.rects() {
            assert!(
                areas.iter().any(|a| r.intersection(*a) == Some(*r)),
                "{r:?} outside {areas:?}"
            );
        }
        for a in areas {
            assert!(damage.intersects(*a), "{a:?} not repainted: {damage:?}");
        }
    }

    #[test]
    fn typing_a_name_repaints_the_button_it_enables() {
        let (backend, mut root) = open();
        backend.render(&mut root);
        click(&backend, &mut root, inside(NAME_RECT));
        let typed = backend.dispatch(
            &mut root,
            &Event::Char {
                ch: 'a',
                modifiers: Modifiers::default(),
            },
        );
        assert_damages(&typed.damage, &[NAME_RECT, CREATE_RECT]);
    }

    #[test]
    fn selecting_by_keyboard_repaints_the_buttons_it_enables() {
        let (backend, mut root) = open();
        backend.render(&mut root);
        // Below the last row: the list takes the focus, nothing is selected.
        click(
            &backend,
            &mut root,
            Point::new(LIST_RECT.x + 40, LIST_RECT.bottom() - 10),
        );
        let selected = backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::Down),
                modifiers: Modifiers::default(),
            },
        );
        assert_damages(&selected.damage, &[LIST_RECT, DELETE_RECT]);
    }

    #[test]
    fn deleting_repaints_the_list_and_the_button_it_disables() {
        let (backend, mut root) = open();
        backend.render(&mut root);
        // The first row.
        click(
            &backend,
            &mut root,
            Point::new(LIST_RECT.x + 40, LIST_RECT.y + 10),
        );
        let press = Event::PointerDown {
            pos: inside(DELETE_RECT),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
        };
        backend.dispatch(&mut root, &press);
        let release = backend.dispatch(
            &mut root,
            &Event::PointerUp {
                pos: inside(DELETE_RECT),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        );
        assert_damages(&release.damage, &[LIST_RECT, DELETE_RECT]);
    }
}
