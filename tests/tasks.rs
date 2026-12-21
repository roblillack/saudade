//! Tasks: a flow of dialogs written as one `async` block, each dialog's
//! answer awaited where it is needed.

use saudade::mock::MockBackend;
use saudade::{
    CloseOutcome, Column, DialogFrame, Event, Label, NamedKey, Shared, close_window, dialogs,
    next_frame, shared, spawn,
};

fn press(backend: &MockBackend, root: &mut Column, key: NamedKey) {
    let key = saudade::Key::Named(key);
    let modifiers = saudade::Modifiers::default();
    backend.dispatch(root, &Event::KeyDown { key, modifiers });
    backend.dispatch(root, &Event::KeyUp { key, modifiers });
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Close {
    Save,
    Discard,
}

#[test]
fn a_task_awaits_one_dialog_after_another() {
    let log: Shared<Vec<String>> = shared(Vec::new());
    let backend = MockBackend::new(400, 300);
    let mut root = Column::new();

    spawn(saudade::clone!(log, async move {
        let choice = dialogs::show_choice("Quit", "Save the changes?")
            .with_choice(Close::Save, "&Save")
            .with_choice(Close::Discard, "Do&n't Save")
            .await;
        log.update(move |l| l.push(format!("{choice:?}")));
        let name = dialogs::show_dialog(
            "Name",
            DialogFrame::submit(Label::fit("Name it."), |_| Ok("draft".to_string())),
        )
        .await;
        log.update(move |l| l.push(format!("{name:?}")));
        let outcome = dialogs::show_info("Done", "All saved.").await;
        log.update(move |l| l.push(format!("{outcome:?}")));
        close_window();
    }));
    backend.render(&mut root);
    assert_eq!(
        backend.dialogs()[0].title,
        "Quit",
        "the task asked for the box"
    );

    assert!(backend.click_dialog_button(&mut root, "Don't Save"));
    assert_eq!(log.get(), ["Some(Discard)"]);
    backend.render(&mut root);
    assert_eq!(backend.dialogs()[0].title, "Name");

    assert!(backend.click_dialog_button(&mut root, "OK"));
    assert_eq!(log.get(), ["Some(Discard)", "Some(\"draft\")"]);
    backend.render(&mut root);
    assert_eq!(backend.dialogs()[0].title, "Done");

    press(&backend, &mut root, NamedKey::Enter);
    assert_eq!(
        log.get(),
        [
            "Some(Discard)",
            "Some(\"draft\")",
            &format!("{:?}", CloseOutcome::Dismissed)
        ]
    );
    assert!(backend.dialogs().is_empty());
}

#[test]
fn a_cancelled_dialog_resolves_to_none_and_close_window_closes() {
    let log: Shared<Vec<String>> = shared(Vec::new());
    let backend = MockBackend::new(400, 300);
    let mut root = Column::new();
    spawn(saudade::clone!(log, async move {
        let choice = dialogs::show_choice::<Close>("Quit", "Save the changes?")
            .with_choice(Close::Save, "&Save")
            .await;
        log.update(move |l| l.push(format!("{choice:?}")));
        if choice.is_none() {
            close_window();
        }
    }));
    backend.render(&mut root);
    let outcome = backend.dispatch(
        &mut root,
        &Event::KeyDown {
            key: saudade::Key::Named(NamedKey::Escape),
            modifiers: Default::default(),
        },
    );
    assert_eq!(log.get(), ["None"]);
    assert!(outcome.close_requested, "close_window closes the window");
}

#[test]
fn next_frame_waits_for_the_window_to_be_painted() {
    let steps = shared(0);
    let backend = MockBackend::new(200, 100);
    let mut root = Column::new();
    spawn(saudade::clone!(steps, async move {
        steps.set(1);
        next_frame().await;
        steps.set(2);
    }));
    backend.dispatch(&mut root, &Event::Tick);
    assert_eq!(steps.get(), 1, "the task waits for a frame");
    backend.dispatch(&mut root, &Event::Tick);
    assert_eq!(steps.get(), 1, "an event is no frame");
    backend.render(&mut root);
    backend.dispatch(&mut root, &Event::Tick);
    assert_eq!(steps.get(), 2, "after the frame, it goes on");
}
