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
//! view. The "database" is a plain `Vec<Person>` behind a [`Shared`] handle,
//! and so is the filter prefix. The list is [filled from
//! them](List::with_items_from): it shows the people whose surname starts
//! with the prefix, each keyed by its place in the database, and fills itself
//! anew whenever a handler changes either — keeping the person selected
//! selected by that key, wherever the filter moves their row.
//!
//! The three action buttons enable themselves reactively. Rather than pushing
//! `set_enabled` into them from every place that could change their state, each
//! button *pulls* its enabled flag from a predicate over the shared state with
//! [`update_with`](WidgetExt::update_with), which runs after an event that
//! changed what it reads, wherever in the tree the event went. The button
//! repaints itself when that flips it, so the buttons always reflect the
//! current selection and field contents, though the list and the fields
//! repaint only themselves. The handlers ask for no repaint either: the list
//! repaints what filling it anew changed. Delete is enabled exactly when a row
//! is selected, per the spec; Create and Update additionally require a
//! non-empty name so the database never grows a blank record. Surname
//! filtering is case-insensitive.

use saudade::{
    Align, App, Button, Column, Label, List, Rect, Row, Shared, TextInput, Widget, WidgetExt,
    WindowConfig, clone, shared,
};

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let people = shared(vec![
        Person::new("Hans", "Emil"),
        Person::new("Max", "Mustermann"),
        Person::new("Roman", "Tisch"),
    ]);
    let prefix = shared(String::new());
    // Nothing is selected initially, so Update / Delete start disabled.
    let list = people_list(&people, &prefix).shared();
    let name = TextInput::fit(12).shared();
    let surname = TextInput::fit(12).shared();

    // Tprefix filters the list live, as it is typed.
    let filter = TextInput::fit(20)
        .on_change(clone!(prefix, move |_, _, text| prefix.set(text.to_string())));

    // BC — append a fresh person built from the two name fields, then select it
    // (it lands in the view only if it matches the current filter).
    let create = Button::fit("Create")
        .on_click(clone!(people, list, name, surname, move |_, _| {
            let person = read_person(&name, &surname);
            people.update(move |p| p.push(person));
            let new = people.with(Vec::len) - 1;
            list.update(move |l| l.set_selected_key(Some(new)));
        }))
        .update_with(clone!(name, surname, move |b, _| {
            b.set_enabled(has_input(&name, &surname))
        }));

    // BU — replace the selected person in place; the list keeps them selected
    // if their new surname still matches the filter.
    let update = Button::fit("Update")
        .on_click(clone!(people, list, name, surname, move |_, _| {
            if let Some(i) = list.with(List::selected_key::<usize>) {
                let person = read_person(&name, &surname);
                people.update(move |p| p[i] = person);
            }
        }))
        .update_with(clone!(list, name, surname, move |b, _| {
            b.set_enabled(has_selection(&list) && has_input(&name, &surname))
        }));

    // BD — remove the selected person and clear the selection (which disables
    // Update / Delete again until the user picks another row). The people
    // after them move up a place, and with them the keys of their rows.
    let delete = Button::fit("Delete")
        .on_click(clone!(people, list, move |_, _| {
            if let Some(i) = list.with(List::selected_key::<usize>) {
                list.update(|l| l.set_selected(None));
                people.update(move |p| p.remove(i));
            }
        }))
        .update_with(clone!(list, move |b, _| b.set_enabled(has_selection(&list))));

    // The filter on top; the list with the name fields beside it; the buttons
    // underneath. The window is as big as that. The names' labels are as wide
    // as each other, so the fields line up.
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
                .add(Label::fit("Filter prefix:"))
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
// Model — the database, and the list showing the part the filter lets through.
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

/// The list of the `people` whose surname starts with `prefix`, ignoring
/// case, each keyed by their index in `people`.
fn people_list(people: &Shared<Vec<Person>>, prefix: &Shared<String>) -> List {
    List::new(Rect::sized(230, 174)).with_items_from(clone!(people, prefix, move || {
        let prefix = prefix.with(|p| p.to_lowercase());
        people.with(|people| {
            people
                .iter()
                .enumerate()
                .filter(|(_, p)| p.surname.to_lowercase().starts_with(&prefix))
                .map(|(i, p)| (i, p.display()))
                .collect::<Vec<_>>()
        })
    }))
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
// Tests — the CRUD semantics, over the database and the list showing it,
// driven headless. These double as executable documentation of the 7GUIs
// rules. Run with `cargo test --example crud`.
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;
    use saudade::Event;

    /// The seed database, the filter, and the list showing them, in a window
    /// of their own.
    struct Db {
        people: Shared<Vec<Person>>,
        prefix: Shared<String>,
        list: Shared<List>,
        root: Column,
        backend: MockBackend,
    }

    impl Db {
        fn seeded() -> Self {
            let people = shared(vec![
                Person::new("Hans", "Emil"),
                Person::new("Max", "Mustermann"),
                Person::new("Roman", "Tisch"),
            ]);
            let prefix = shared(String::new());
            let list = people_list(&people, &prefix).shared();
            let mut root = Column::new().add(list.clone());
            let backend = MockBackend::new(230, 174);
            backend.render(&mut root);
            Self {
                people,
                prefix,
                list,
                root,
                backend,
            }
        }

        /// Let the list catch up with the database, as it does after an
        /// event that changed it.
        fn settle(&mut self) {
            self.backend.dispatch(&mut self.root, &Event::PointerLeave);
        }

        fn labels(&self) -> Vec<String> {
            self.list
                .with(|l| l.items().iter().map(|i| i.label.clone()).collect())
        }

        /// The selected database record, as a button handler reads it.
        fn selected(&self) -> Option<usize> {
            self.list.with(List::selected_key::<usize>)
        }

        fn filter(&mut self, prefix: &str) {
            self.prefix.set(prefix.to_string());
            self.settle();
        }
    }

    #[test]
    fn initial_view_lists_everyone_unselected() {
        let db = Db::seeded();
        assert_eq!(
            db.labels(),
            ["Emil, Hans", "Mustermann, Max", "Tisch, Roman"]
        );
        assert_eq!(db.selected(), None);
    }

    #[test]
    fn filter_matches_surname_prefix_case_insensitively() {
        let mut db = Db::seeded();
        db.filter("m");
        assert_eq!(db.labels(), ["Mustermann, Max"]);
    }

    #[test]
    fn create_appends_and_selects_the_new_row() {
        let mut db = Db::seeded();
        db.people.update(|p| p.push(Person::new("Ada", "Lovelace")));
        db.list.update(|l| l.set_selected_key(Some(3_usize)));
        db.settle();
        assert_eq!(db.labels().last().unwrap(), "Lovelace, Ada");
        assert_eq!(db.selected(), Some(3));
    }

    #[test]
    fn update_replaces_the_selected_entry_in_place() {
        let mut db = Db::seeded();
        db.list.update(|l| l.set_selected(Some(1))); // Mustermann, Max
        let i = db.selected().unwrap();
        db.people
            .update(move |p| p[i] = Person::new("Maria", "Musterfrau"));
        db.settle();
        assert_eq!(
            db.labels(),
            ["Emil, Hans", "Musterfrau, Maria", "Tisch, Roman"]
        );
        assert_eq!(db.list.with(List::selected_index), Some(1));
    }

    #[test]
    fn delete_removes_the_selected_entry_and_clears_selection() {
        let mut db = Db::seeded();
        db.list.update(|l| l.set_selected(Some(0))); // Emil, Hans
        let i = db.selected().unwrap();
        db.list.update(|l| l.set_selected(None));
        db.people.update(move |p| p.remove(i));
        db.settle();
        assert_eq!(db.labels(), ["Mustermann, Max", "Tisch, Roman"]);
        assert_eq!(db.selected(), None);
    }

    #[test]
    fn selection_survives_a_filter_it_still_matches() {
        let mut db = Db::seeded();
        db.list.update(|l| l.set_selected(Some(1))); // Mustermann, Max
        db.filter("Must");
        assert_eq!(db.labels(), ["Mustermann, Max"]);
        assert_eq!(db.list.with(List::selected_index), Some(0)); // now the only row
        assert_eq!(db.selected(), Some(1));
    }

    #[test]
    fn selection_is_dropped_when_filtered_out() {
        let mut db = Db::seeded();
        db.list.update(|l| l.set_selected(Some(0))); // Emil, Hans
        db.filter("T");
        assert_eq!(db.labels(), ["Tisch, Roman"]);
        assert_eq!(db.selected(), None);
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
    const LIST_RECT: Rect = Rect::new(12, 48, 230, 174);
    const NAME_RECT: Rect = Rect::new(318, 48, 92, 24);
    const CREATE_RECT: Rect = Rect::new(12, 234, 72, 26);
    const DELETE_RECT: Rect = Rect::new(172, 234, 72, 26);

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
